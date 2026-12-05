//! In-process link simulator (task 3.3): two lane cores joined by simulated paths with a rate,
//! a one-way delay, a send buffer (ssh's and TCP's) and loss, on a virtual clock.
//!
//! A lost segment is delivered one round trip late, and everything behind it waits for it, as
//! when TCP retransmits under ssh.

use std::collections::VecDeque;
use std::time::Duration;

use acola_proto::fuzz::Rng;

use crate::Result;
use crate::codec::Encoder;
use crate::lane::{Config, Event, Inbound, Outbound};

/// TCP segment size of the simulated path.
const SEGMENT: usize = 1448;

/// One direction of the simulated link.
#[derive(Debug, Clone, Copy)]
pub struct PathConfig {
    /// Bottleneck rate, bytes per second.
    pub rate: f64,
    /// One-way delay.
    pub delay: Duration,
    /// Bytes the sender's buffers hold before a write blocks.
    pub buffer: usize,
    /// Share of segments lost.
    pub loss: f64,
}

impl PathConfig {
    /// A WAN link like the one measured (D8): `rate` bytes/s, `rtt` round trip, 2 MiB buffered.
    pub fn wan(rate: f64, rtt: Duration) -> PathConfig {
        PathConfig {
            rate,
            delay: rtt / 2,
            buffer: 2 << 20,
            loss: 0.0,
        }
    }
}

struct Path {
    cfg: PathConfig,
    /// Written bytes not sent yet, and how many of the first chunk have gone.
    queue: VecDeque<Vec<u8>>,
    head: usize,
    queued: usize,
    budget: f64,
    flight: VecDeque<(Duration, Vec<u8>)>,
    rng: Rng,
}

impl Path {
    fn new(cfg: PathConfig, seed: u64) -> Path {
        Path {
            cfg,
            queue: VecDeque::new(),
            head: 0,
            queued: 0,
            budget: 0.0,
            flight: VecDeque::new(),
            rng: Rng(seed),
        }
    }

    fn room(&self) -> bool {
        self.queued < self.cfg.buffer
    }

    fn write(&mut self, data: &[u8]) {
        if !data.is_empty() {
            self.queued += data.len();
            self.queue.push_back(data.to_vec());
        }
    }

    /// Takes up to `n` bytes off the front of the queue.
    fn take(&mut self, n: usize) -> Vec<u8> {
        let mut seg = Vec::with_capacity(n);
        while seg.len() < n {
            let front = &self.queue[0];
            let k = (n - seg.len()).min(front.len() - self.head);
            seg.extend_from_slice(&front[self.head..self.head + k]);
            self.head += k;
            if self.head == front.len() {
                self.queue.pop_front();
                self.head = 0;
            }
        }
        self.queued -= n;
        seg
    }

    fn lost(&mut self) -> bool {
        (self.rng.next_u64() >> 11) as f64 / (1u64 << 53) as f64 <= self.cfg.loss
    }

    fn transmit(&mut self, now: Duration, dt: Duration) {
        self.budget = (self.budget + self.cfg.rate * dt.as_secs_f64())
            .min(self.cfg.rate * dt.as_secs_f64() + SEGMENT as f64);
        if self.queued == 0 {
            self.budget = self.budget.min(SEGMENT as f64);
        }
        while self.queued > 0 {
            let n = SEGMENT.min(self.queued);
            if self.budget < n as f64 {
                break;
            }
            self.budget -= n as f64;
            let seg = self.take(n);
            let mut at = now + self.cfg.delay;
            if self.cfg.loss > 0.0 && self.lost() {
                at += 2 * self.cfg.delay;
            }
            // In order: a segment never overtakes a late one.
            if let Some(&(last, _)) = self.flight.back() {
                at = at.max(last);
            }
            self.flight.push_back((at, seg));
        }
    }

    fn arrived(&mut self, now: Duration) -> Option<Vec<u8>> {
        if self.flight.front().is_some_and(|f| f.0 <= now) {
            return self.flight.pop_front().map(|f| f.1);
        }
        None
    }
}

/// The session above a lane: receives frames and queues jobs.
pub trait App {
    fn frame(&mut self, now: Duration, ty: u8, body: &[u8], out: &mut Outbound) -> Result<()>;
    /// Called every step before the lane writes.
    fn tick(&mut self, _now: Duration, _out: &mut Outbound) {}
}

/// One end: its lane core and its session.
pub struct Side<A> {
    pub out: Outbound,
    enc: Encoder,
    inb: Inbound,
    pub app: A,
}

impl<A: App> Side<A> {
    fn new(cfg: Config, app: A) -> Result<Side<A>> {
        Ok(Side {
            out: Outbound::new(cfg),
            enc: Encoder::new(cfg.codec)?,
            inb: Inbound::new(cfg.codec.measure)?,
            app,
        })
    }

    fn deliver(&mut self, now: Duration, data: &[u8]) -> Result<()> {
        let Side { out, inb, app, .. } = self;
        let fed = inb.feed(data, |e| match e {
            Event::Frame { ty, body } => app.frame(now, ty, body, out),
            Event::Control(c) => {
                out.on_control(now, c);
                Ok(())
            }
        })?;
        out.received(now, fed);
        Ok(())
    }
}

/// The local side and the remote side, joined by `up` (local → remote) and `down`.
pub struct Sim<L, R> {
    pub now: Duration,
    pub step: Duration,
    pub local: Side<L>,
    pub remote: Side<R>,
    up: Path,
    down: Path,
    buf: Vec<u8>,
}

impl<L: App, R: App> Sim<L, R> {
    pub fn new(
        codec: crate::codec::Config,
        local: L,
        remote: R,
        up: PathConfig,
        down: PathConfig,
    ) -> Result<Self> {
        let cfg = |local| Config::new(local, codec);
        Ok(Sim {
            now: Duration::ZERO,
            step: Duration::from_micros(100),
            local: Side::new(cfg(true), local)?,
            remote: Side::new(cfg(false), remote)?,
            up: Path::new(up, 0x9e37_79b9),
            down: Path::new(down, 0x7f4a_7c15),
            buf: Vec::new(),
        })
    }

    fn write<A: App>(
        now: Duration,
        side: &mut Side<A>,
        path: &mut Path,
        buf: &mut Vec<u8>,
    ) -> Result<()> {
        side.app.tick(now, &mut side.out);
        if path.room() {
            buf.clear();
            side.out.poll(&mut side.enc, now, buf)?;
            path.write(buf);
        }
        Ok(())
    }

    /// Runs the simulation until `end`.
    pub fn run_until(&mut self, end: Duration) -> Result<()> {
        while self.now < end {
            let now = self.now;
            Self::write(now, &mut self.local, &mut self.up, &mut self.buf)?;
            Self::write(now, &mut self.remote, &mut self.down, &mut self.buf)?;
            self.up.transmit(now, self.step);
            self.down.transmit(now, self.step);
            while let Some(d) = self.up.arrived(now) {
                self.remote.deliver(now, &d)?;
            }
            while let Some(d) = self.down.arrived(now) {
                self.local.deliver(now, &d)?;
            }
            self.now += self.step;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec;
    use crate::sched::{DataOut, Job, WDataOut};
    use acola_proto::{
        Attr, AttrReply, Class, GetAttr, Kind, LocalMsg, Message, NodeRef, RemoteMsg,
    };

    const MS: Duration = Duration::from_millis(1);
    const CHUNK: usize = 1 << 20;

    fn attr() -> Attr<'static> {
        Attr {
            kind: Kind::File,
            mode: 0o644,
            size: 1,
            mtime: 0,
            ctime: 0,
            nlink: 1,
            birth: None,
            target: &[],
        }
    }

    /// The local side: answers GETATTR at once, and keeps bulk data queued when `push`.
    struct Local {
        push: bool,
        content: Vec<u8>,
        raw: bool,
        node: u64,
        wdata: u64,
    }

    impl App for Local {
        fn frame(&mut self, _: Duration, ty: u8, body: &[u8], out: &mut Outbound) -> Result<()> {
            match RemoteMsg::decode(ty, body)? {
                RemoteMsg::GetAttr(g) => out.send(Job::message(&LocalMsg::Attr(AttrReply {
                    req: g.req,
                    node: g.node,
                    attr: attr(),
                }))),
                RemoteMsg::WData(w) => self.wdata += w.bytes.len() as u64,
                m => panic!("{m:?}"),
            }
            Ok(())
        }

        fn tick(&mut self, _: Duration, out: &mut Outbound) {
            while self.push && out.queued(Class::C4) < 4 * CHUNK {
                self.node += 1;
                out.send(Job::data(DataOut {
                    req: None,
                    node: NodeRef(self.node),
                    version: 1,
                    offset: 0,
                    eof: true,
                    raw: self.raw,
                    bytes: self.content.clone(),
                }));
            }
        }
    }

    /// The remote side: a GETATTR every `every` from `from`, recording round trips, and result
    /// data kept queued when `upload`.
    struct Remote {
        every: Duration,
        from: Duration,
        next: Duration,
        req: u64,
        sent: Vec<Duration>,
        rtts: Vec<Duration>,
        data: u64,
        data_from: u64,
        upload: bool,
        content: u64,
        checked: Vec<u8>,
    }

    impl Remote {
        fn new(every: Duration, from: Duration) -> Remote {
            Remote {
                every,
                from,
                next: from,
                req: 0,
                sent: vec![],
                rtts: vec![],
                data: 0,
                data_from: 0,
                upload: false,
                content: 0,
                checked: vec![],
            }
        }
    }

    impl App for Remote {
        fn frame(&mut self, now: Duration, ty: u8, body: &[u8], _: &mut Outbound) -> Result<()> {
            match LocalMsg::decode(ty, body)? {
                LocalMsg::Attr(a) => self.rtts.push(now - self.sent[a.req as usize]),
                LocalMsg::Data(d) => {
                    self.data += d.bytes.len() as u64;
                    if now < self.from {
                        self.data_from = self.data;
                    }
                    if !self.checked.is_empty() {
                        let at = d.offset as usize;
                        assert_eq!(d.bytes, &self.checked[at..at + d.bytes.len()]);
                    }
                }
                m => panic!("{m:?}"),
            }
            Ok(())
        }

        fn tick(&mut self, now: Duration, out: &mut Outbound) {
            if now >= self.next {
                self.next += self.every;
                out.send(Job::message(&RemoteMsg::GetAttr(GetAttr {
                    req: self.req,
                    node: NodeRef(1),
                })));
                self.sent.push(now);
                self.req += 1;
            }
            while self.upload && out.queued(Class::U4) < 4 * CHUNK {
                self.content += 1;
                out.send(Job::wdata(WDataOut {
                    content: self.content,
                    offset: 0,
                    bytes: vec![0; CHUNK],
                }));
            }
        }
    }

    fn local(push: bool) -> Local {
        Local {
            push,
            content: vec![0; CHUNK],
            raw: true,
            node: 0,
            wdata: 0,
        }
    }

    fn fixed() -> codec::Config {
        codec::Config {
            measure: false,
            ..Default::default()
        }
    }

    /// Demand latency bound: RTT + 2 bulk frames (D5's cut takes min(4 ms, RTT / 4) of link
    /// time), plus the simulator's step.
    fn bound(rtt: Duration, step: Duration) -> Duration {
        rtt + 2 * (4 * MS).min(rtt / 4) + 3 * step
    }

    fn max(v: &[Duration]) -> Duration {
        v.iter().copied().max().unwrap()
    }

    /// Task 3.3: with saturating pushes to the remote, a demand round trip stays within RTT + 2
    /// bulk frames, and the pushes get at least 90% of the link.
    #[test]
    fn saturating_push_keeps_demand_latency_and_rate() {
        let rtt = 121 * MS;
        let rate = 6e6;
        let path = PathConfig::wan(rate, rtt);
        let warm = Duration::from_secs(3);
        let end = Duration::from_secs(30);
        let mut sim = Sim::new(
            fixed(),
            local(true),
            Remote::new(100 * MS, warm),
            path,
            path,
        )
        .unwrap();
        sim.run_until(end).unwrap();
        let r = &sim.remote.app;
        assert!(r.rtts.len() > 250);
        let worst = max(&r.rtts);
        assert!(
            worst <= bound(rtt, sim.step),
            "worst demand round trip {worst:?}"
        );
        let got = (r.data - r.data_from) as f64 / (end - warm).as_secs_f64();
        assert!(got >= 0.9 * rate, "push rate {got:.0} B/s");
        assert!(got <= rate * 1.01);
    }

    /// The other direction: result data fills the link from the remote.
    #[test]
    fn saturating_upload_keeps_demand_latency_and_rate() {
        let rtt = 121 * MS;
        let rate = 6e6;
        let path = PathConfig::wan(rate, rtt);
        let warm = Duration::from_secs(3);
        let end = Duration::from_secs(20);
        let mut remote = Remote::new(100 * MS, warm);
        remote.upload = true;
        let mut sim = Sim::new(fixed(), local(false), remote, path, path).unwrap();
        sim.run_until(warm).unwrap();
        let before = sim.local.app.wdata;
        sim.run_until(end).unwrap();
        let worst = max(&sim.remote.app.rtts);
        assert!(
            worst <= bound(rtt, sim.step),
            "worst demand round trip {worst:?}"
        );
        let got = (sim.local.app.wdata - before) as f64 / (end - warm).as_secs_f64();
        assert!(got >= 0.9 * rate, "upload rate {got:.0} B/s");
    }

    /// A 1 GbE LAN: the same bounds at 125 MB/s and a 1 ms round trip.
    #[test]
    fn lan_keeps_demand_latency_and_rate() {
        let rtt = MS;
        let rate = 125e6;
        let path = PathConfig::wan(rate, rtt);
        let warm = Duration::from_millis(500);
        let end = Duration::from_millis(2500);
        let mut sim =
            Sim::new(fixed(), local(true), Remote::new(10 * MS, warm), path, path).unwrap();
        sim.step = Duration::from_micros(10);
        sim.run_until(end).unwrap();
        let r = &sim.remote.app;
        let worst = max(&r.rtts);
        assert!(
            worst <= bound(rtt, sim.step),
            "worst demand round trip {worst:?}"
        );
        let got = (r.data - r.data_from) as f64 / (end - warm).as_secs_f64();
        assert!(got >= 0.9 * rate, "push rate {got:.0} B/s");
    }

    /// With 1% of segments lost, every byte still arrives in order and the link keeps going.
    #[test]
    fn loss_delays_but_loses_nothing() {
        let rtt = 121 * MS;
        let path = PathConfig {
            loss: 0.01,
            ..PathConfig::wan(6e6, rtt)
        };
        let mut l = local(true);
        l.raw = false;
        l.content = (0..CHUNK).map(|i| (i * 7 / 13) as u8).collect();
        let mut remote = Remote::new(200 * MS, Duration::from_secs(1));
        remote.checked = l.content.clone();
        let mut sim = Sim::new(codec::Config::default(), l, remote, path, path).unwrap();
        sim.run_until(Duration::from_secs(10)).unwrap();
        let r = &sim.remote.app;
        assert!(r.data > 20 << 20, "{} bytes", r.data);
        assert!(r.rtts.len() >= 40);
    }

    /// Task 3.2: compressible pushes are compressed on a slow link, and go raw once the link
    /// outpaces the codec (but for the periodic probe).
    #[test]
    fn frames_go_raw_once_the_link_outpaces_the_codec() {
        let content: Vec<u8> = b"#include <stdio.h>\nint main(void) { return 0; }\n"
            .iter()
            .copied()
            .cycle()
            .take(CHUNK)
            .collect();
        // Frames compressed and raw, and bytes delivered, between `warm` and `end` seconds.
        let run = |rate: f64, rtt: Duration, step: Duration, warm: f64, end: f64| {
            let mut l = local(true);
            l.raw = false;
            l.content = content.clone();
            let mut remote = Remote::new(Duration::from_secs(1000), Duration::ZERO);
            remote.checked = content.clone();
            let path = PathConfig::wan(rate, rtt);
            let mut sim = Sim::new(fixed(), l, remote, path, path).unwrap();
            sim.step = step;
            sim.run_until(Duration::from_secs_f64(warm)).unwrap();
            let (s0, d0) = (sim.local.out.stats().clone(), sim.remote.app.data);
            sim.run_until(Duration::from_secs_f64(end)).unwrap();
            let s = sim.local.out.stats();
            (
                s.zstd + s.lz4 - s0.zstd - s0.lz4,
                s.raw - s0.raw,
                sim.remote.app.data - d0,
            )
        };
        let (compressed, raw, delivered) =
            run(6e6, 121 * MS, 100 * Duration::from_micros(1), 1.0, 4.0);
        assert!(
            compressed > 10 * raw,
            "slow link: {compressed} compressed, {raw} raw"
        );
        assert!(
            delivered as f64 > 3.0 * 3.0 * 6e6,
            "compression delivers more than the link rate"
        );
        let (compressed, raw, _) = run(
            4e9,
            Duration::from_micros(200),
            Duration::from_micros(10),
            0.01,
            0.05,
        );
        assert!(
            raw > 30 * compressed,
            "fast link: {compressed} compressed, {raw} raw"
        );
    }
}
