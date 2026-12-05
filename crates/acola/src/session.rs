//! `acola HOST CMD`: the client's side of a session (design.md D2, D13, D21). It sends HELLO, the
//! listings down to the working directory and RUN, serves the tree, applies the build's results,
//! writes its output, forwards signals, and ends after EXIT with the build's status.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, LineWriter, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use acola_link::io::{Handle, Link};
use acola_link::lane::Config;
use acola_link::{Error, Job, Result, codec};
use acola_local::{Applier, Failure, Op, Pool, Request, Transport, TreeEntry};
use acola_local::{Tree, push_path, root_attr};
use acola_proto::hello::OFFER;
use acola_proto::{
    Bye, Class, EnvVar, HelloHead, LocalHello, LocalMsg, Message, RemoteMsg, Run, SigNum, Signal,
    Stream,
};

/// The scheduler key that keeps pushed listings in order.
const PUSH_KEY: u64 = u64::MAX;

/// What to run where.
pub struct Params {
    pub tree: Arc<Tree>,
    pub entry: TreeEntry,
    /// The working directory, relative to the tree root.
    pub cwd: PathBuf,
    pub argv: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    /// The umask the build runs under.
    pub umask: u32,
    /// `--trace-out`: a line per message.
    pub trace: Option<File>,
    /// `-R`: the agent serves the tree read-only, so a result from it is a protocol error.
    pub read_only: bool,
}

/// How the build ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Exit {
        code: Option<i32>,
        signal: Option<u32>,
    },
    /// The connection ended first.
    Lost(String),
}

#[derive(Debug)]
pub struct Outcome {
    pub end: End,
    /// The agent's counters (EXIT).
    pub stats: Vec<(String, u64)>,
    /// Results that could not be applied.
    pub failures: Vec<Failure>,
    /// Per class: messages sent and their bytes on the wire, messages received and their body
    /// bytes. Only classes with traffic.
    pub classes: Vec<ClassCount>,
    /// Smoothed round-trip time and delivery rate in bytes per second, as the link measured them.
    pub rtt: Option<Duration>,
    pub rate: Option<f64>,
    /// The session ended without waiting for the agent: the caller stops ssh.
    pub gave_up: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassCount {
    pub class: Class,
    pub sent: u64,
    pub sent_bytes: u64,
    pub received: u64,
    pub received_bytes: u64,
}

/// Messages and bytes per class, counted as they pass.
#[derive(Default)]
struct Counts {
    sent: [AtomicU64; Class::ALL.len()],
    received: [AtomicU64; Class::ALL.len()],
    received_bytes: [AtomicU64; Class::ALL.len()],
}

impl Outcome {
    /// acola's exit status (D13, D21): 255 for a lost connection, 70 when results failed to
    /// apply, else the build's status, 128 + N for signal N; 255 for a status outside 0–255
    /// or none.
    pub fn code(&self) -> u8 {
        match self.end {
            End::Lost(_) => 255,
            _ if !self.failures.is_empty() => 70,
            End::Exit {
                code: Some(c),
                signal: _,
            } => u8::try_from(c).unwrap_or(255),
            End::Exit {
                code: None,
                signal: Some(s),
            } => (128 + s.min(127)) as u8,
            End::Exit { .. } => 255,
        }
    }
}

/// `--trace-out` (D15): each message's time in seconds, direction, type, name and body length.
struct Trace {
    start: Instant,
    /// Line by line, so a session that hangs or is killed leaves its trace.
    file: Mutex<LineWriter<File>>,
}

impl Trace {
    fn note<'a>(&self, dir: &str, msg: &impl Message<'a>) {
        let t = self.start.elapsed().as_secs_f64();
        let (ty, name, len) = (msg.ty(), msg.name(), msg.body_len());
        let mut f = self.file.lock().unwrap();
        let _ = writeln!(f, "{t:.6} {dir} 0x{ty:02x} {name} {len}");
    }
}

/// The link as the tree server's and applier's transport.
#[derive(Clone)]
struct Out {
    h: Handle,
    trace: Option<Arc<Trace>>,
    counts: Arc<Counts>,
}

impl Out {
    fn send(&self, msg: &LocalMsg<'_>) {
        if let Some(t) = &self.trace {
            t.note(">", msg);
        }
        self.counts.sent[msg.priority() as usize].fetch_add(1, Ordering::Relaxed);
        self.h.send(match msg {
            // Pushed listings keep their order: a directory's after its parent's (D2).
            LocalMsg::Dir(d) if d.req.is_none() => Job::ordered(msg, PUSH_KEY),
            _ => Job::message(msg),
        });
    }
}

impl Transport for Out {
    fn send(&self, msg: &LocalMsg<'_>) -> io::Result<()> {
        Out::send(self, msg);
        Ok(())
    }
}

struct State {
    applier: Applier,
    stdout: Box<dyn Write + Send>,
    stderr: Box<dyn Write + Send>,
    exit: Option<(End, Vec<(String, u64)>)>,
    /// Why the agent's frames were refused: the session ends as lost, even after EXIT.
    refused: Option<String>,
}

struct Shared {
    state: Mutex<State>,
    cv: Condvar,
    read_only: bool,
}

/// Runs a session over `reader` and `writer` (the agent's stdout and stdin). `signal` is polled
/// for a signal to forward.
pub fn run(
    p: Params,
    reader: impl Read + Send + 'static,
    writer: impl Write + Send + 'static,
    stdout: Box<dyn Write + Send>,
    stderr: Box<dyn Write + Send>,
    signal: impl Fn() -> Option<SigNum>,
) -> Result<Outcome> {
    let shared = Arc::new(Shared {
        state: Mutex::new(State {
            applier: Applier::new(p.tree.clone()),
            stdout,
            stderr,
            exit: None,
            refused: None,
        }),
        cv: Condvar::new(),
        read_only: p.read_only,
    });
    let trace = p.trace.map(|f| {
        Arc::new(Trace {
            start: Instant::now(),
            file: Mutex::new(LineWriter::new(f)),
        })
    });
    let pool: Arc<Mutex<Option<Pool>>> = Arc::default();
    let counts = Arc::new(Counts::default());
    let (s, pl, tr, c) = (shared.clone(), pool.clone(), trace.clone(), counts.clone());
    let link = Link::start(
        Config::new(true, codec::Config::default()),
        reader,
        writer,
        move |h, ty, body| {
            let out = Out {
                h: h.clone(),
                trace: tr.clone(),
                counts: c.clone(),
            };
            frame(&out, &s, &pl, ty, body)
        },
    )?;
    let h = link.handle();
    let out = Out {
        h: h.clone(),
        trace: trace.clone(),
        counts: counts.clone(),
    };
    *pool.lock().unwrap() = Some(Pool::new(
        p.tree.clone(),
        Arc::new(out.clone()),
        Pool::default_threads(),
    )?);

    let mut session_token = [0u8; 32];
    acola_local::platform::random_bytes(&mut session_token)?;
    out.send(&LocalMsg::Hello(LocalHello {
        head: HelloHead::ours(OFFER),
        session_token,
        tree_id: p.entry.id,
        cache_key: p.entry.key,
        root: p.tree.root(),
        root_attr: root_attr(&p.tree)?,
        journal: None,
        decodes: acola_proto::hello::decodes::<RemoteMsg>(),
    }));
    let cwd = push_path(&p.tree, &out, &p.cwd)?;
    let argv: Vec<&[u8]> = p.argv.iter().map(|a| a.as_bytes()).collect();
    let env = p
        .env
        .iter()
        .map(|(k, v)| EnvVar {
            name: k.as_bytes(),
            value: v.as_bytes(),
        })
        .collect();
    out.send(&LocalMsg::Run(Run {
        argv,
        cwd,
        env,
        umask: Some(p.umask),
    }));

    // Until EXIT or the end of the link, forwarding signals. A second signal ends the session
    // here, for a link that no longer answers.
    let mut g = shared.state.lock().unwrap();
    let mut forwarded = false;
    let mut gave_up = false;
    while g.exit.is_none() && !h.stopped() {
        if let Some(sig) = signal() {
            if forwarded {
                gave_up = true;
                break;
            }
            out.send(&LocalMsg::Signal(Signal { signal: sig }));
            forwarded = true;
        }
        g = shared
            .cv
            .wait_timeout(g, Duration::from_millis(20))
            .unwrap()
            .0;
    }
    let (end, stats) = g.exit.take().unwrap_or_else(|| {
        let why = match gave_up {
            true => "interrupted twice".into(),
            false => link
                .error()
                .unwrap_or_else(|| "the connection ended".into()),
        };
        (End::Lost(why), Vec::new())
    });
    let failures = g.applier.finish().to_vec();
    let _ = g.stdout.flush();
    let _ = g.stderr.flush();
    drop(g);
    // Answers still queued (readahead the build never used) are of no use now: the pool stops
    // and they go.
    let pool = pool.lock().unwrap().take();
    drop(pool);
    for &c in &Class::ALL[1..] {
        h.discard(c);
    }
    if !matches!(end, End::Lost(_)) {
        let _ = shared.state.lock().unwrap().applier.report().send(&out);
        out.send(&LocalMsg::Bye(Bye {}));
    }
    h.close();
    // Ends when the agent closes its side after BYE, or the connection goes; a signal now gives
    // up waiting. A link given up on ends when the caller stops ssh.
    while !gave_up && !link.finished() {
        gave_up = signal().is_some();
        std::thread::sleep(Duration::from_millis(20));
    }
    if !gave_up {
        let _ = link.join();
    }
    // A refusal ends the session as lost, also when it came after EXIT.
    let end = match shared.state.lock().unwrap().refused.take() {
        Some(why) => End::Lost(why),
        None => end,
    };
    let (wire, rtt, rate) = h.with(|o| (o.stats().wire, o.pacer().rtt(), o.pacer().rate()));
    let n = |a: &AtomicU64| a.load(Ordering::Relaxed);
    let classes = Class::ALL
        .iter()
        .map(|&c| ClassCount {
            class: c,
            sent: n(&counts.sent[c as usize]),
            sent_bytes: wire[c as usize],
            received: n(&counts.received[c as usize]),
            received_bytes: n(&counts.received_bytes[c as usize]),
        })
        .filter(|c| c.sent + c.received > 0)
        .collect();
    if let Some(t) = trace {
        let _ = t.file.lock().unwrap().flush();
    }
    Ok(Outcome {
        end,
        stats,
        failures,
        classes,
        rtt,
        rate,
        gave_up,
    })
}

fn frame(out: &Out, s: &Shared, pool: &Mutex<Option<Pool>>, ty: u8, body: &[u8]) -> Result<()> {
    let msg = RemoteMsg::decode(ty, body)?;
    if let Some(t) = &out.trace {
        t.note("<", &msg);
    }
    let class = msg.priority() as usize;
    out.counts.received[class].fetch_add(1, Ordering::Relaxed);
    out.counts.received_bytes[class].fetch_add(body.len() as u64, Ordering::Relaxed);
    if let Some(r) = Request::from_msg(&msg) {
        if let Some(p) = pool.lock().unwrap().as_ref() {
            p.submit(r);
        }
        return Ok(());
    }
    let op = Op::from_msg(&msg);
    // A read-only session has no results: whatever the agent sends, nothing is applied. The
    // error ends the lane, and the session as lost.
    if s.read_only && (op.is_some() || matches!(msg, RemoteMsg::WData(_))) {
        let why = format!(
            "the agent sent a result ({}) in a read-only session",
            msg.name()
        );
        s.state.lock().unwrap().refused.get_or_insert(why.clone());
        return Err(Error::Peer(why));
    }
    let mut g = s.state.lock().unwrap();
    if let Some(op) = op {
        g.applier.journal(op);
        if g.applier.has_news() {
            g.applier.report().send(out)?;
        }
        return Ok(());
    }
    match msg {
        RemoteMsg::Hello(hello) => {
            acola_proto::hello::settle::<LocalMsg>(&hello.head, hello.decodes)?;
        }
        RemoteMsg::Io(io) => {
            let w = match io.stream {
                Stream::Stdout => &mut g.stdout,
                Stream::Stderr => &mut g.stderr,
            };
            // Output nobody reads (a closed pipe) is dropped; the build goes on.
            let _ = w.write_all(io.bytes);
            let _ = w.flush();
        }
        RemoteMsg::WData(w) => g.applier.data(w.content, w.offset, w.bytes),
        RemoteMsg::Exit(e) => {
            let stats = e
                .stats
                .iter()
                .map(|s| (String::from_utf8_lossy(s.name).into_owned(), s.value))
                .collect();
            g.exit = Some((
                End::Exit {
                    code: e.code,
                    signal: e.signal,
                },
                stats,
            ));
            s.cv.notify_all();
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use acola_proto::{
        CloseWrite, Exit, Io, NewNode, NodeRef, Read as ReadReq, RemoteHello, WData,
    };
    use std::path::Path;
    use std::sync::mpsc;

    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);

    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A fake agent: everything the client sends, owned, and a handle to answer with.
    fn agent(
        reader: io::PipeReader,
        writer: io::PipeWriter,
    ) -> (Handle, mpsc::Receiver<(u8, Vec<u8>)>, Link) {
        let (tx, rx) = mpsc::channel();
        let link = Link::start(
            Config::new(false, codec::Config::default()),
            reader,
            writer,
            move |_, ty, body| {
                let _ = tx.send((ty, body.to_vec()));
                Ok(())
            },
        )
        .unwrap();
        (link.handle(), rx, link)
    }

    fn next(rx: &mpsc::Receiver<(u8, Vec<u8>)>, name: &str) -> Vec<u8> {
        loop {
            let (ty, body) = rx.recv_timeout(Duration::from_secs(10)).unwrap();
            if LocalMsg::decode(ty, &body).unwrap().name() == name {
                return body;
            }
        }
    }

    fn decode<'a>(name: &str, body: &'a [u8]) -> LocalMsg<'a> {
        let ty = LocalMsg::MESSAGES
            .iter()
            .find(|m| m.name == name)
            .unwrap()
            .code;
        LocalMsg::decode(ty, body).unwrap()
    }

    /// A client session against a fake agent, past the handshake: HELLO answered, the
    /// listings down to `sub` and RUN received.
    struct Harness {
        h: Handle,
        rx: mpsc::Receiver<(u8, Vec<u8>)>,
        link: Link,
        client: std::thread::JoinHandle<Outcome>,
        root: NodeRef,
        /// The pushed listings: each directory and its entries' nodes.
        dirs: Vec<(NodeRef, Vec<NodeRef>)>,
        run_body: Vec<u8>,
    }

    impl Harness {
        fn send(&self, m: RemoteMsg<'_>) {
            self.h.send(Job::message(&m));
        }

        /// As the agent does: EXIT once everything before it has left.
        /// The wait ends early when the lane stops, as it does when the client refuses a frame.
        fn exit(&self, code: Option<i32>, stats: Vec<acola_proto::Stat<'_>>) {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !self.h.stopped()
                && [Class::U1, Class::U3, Class::U4]
                    .iter()
                    .any(|&c| self.h.queued(c) > 0)
            {
                assert!(
                    Instant::now() < deadline,
                    "the agent's queues did not drain"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            self.send(RemoteMsg::Exit(Exit {
                code,
                signal: None,
                stats,
                cache: None,
            }));
        }

        /// Closes the agent's side and waits for the client.
        fn end(self) -> Outcome {
            self.h.close();
            let outcome = self.client.join().unwrap();
            let _ = self.link.join();
            outcome
        }
    }

    /// The parameters for a session in `tree` that runs `make` in `sub`.
    fn params(tree: &Path, read_only: bool) -> Params {
        let reg = tempfile::tempdir().unwrap();
        let entry = acola_local::Registry::at(reg.path())
            .identify(tree, 1)
            .unwrap();
        Params {
            tree: Arc::new(Tree::open(tree).unwrap()),
            entry,
            cwd: "sub".into(),
            argv: vec!["make".into()],
            env: vec![("LANG".into(), "C".into())],
            umask: 0o027,
            trace: None,
            read_only,
        }
    }

    fn start(
        params: Params,
        stdout: Box<dyn Write + Send>,
        stderr: Box<dyn Write + Send>,
        signal: impl Fn() -> Option<SigNum> + Send + 'static,
    ) -> Harness {
        let (from_agent, to_client) = io::pipe().unwrap();
        let (from_client, to_agent) = io::pipe().unwrap();
        let (h, rx, link) = agent(from_client, to_client);
        let client = std::thread::spawn(move || {
            run(params, from_agent, to_agent, stdout, stderr, signal).unwrap()
        });

        // RUN may overtake HELLO (both C0); what comes first is kept.
        let recv = || rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let mut early = std::collections::VecDeque::new();
        let body = loop {
            let (ty, body) = recv();
            if LocalMsg::decode(ty, &body).unwrap().name() == "HELLO" {
                break body;
            }
            early.push_back((ty, body));
        };
        let LocalMsg::Hello(hello) = decode("HELLO", &body) else {
            unreachable!()
        };
        h.send(Job::message(&RemoteMsg::Hello(RemoteHello {
            head: HelloHead::ours(OFFER),
            system: b"linux",
            arch: b"x86_64",
            cpu: 0,
            cache: None,
            staging_free: 1 << 30,
            lane_token: None,
            decodes: acola_proto::hello::decodes::<LocalMsg>(),
        })));
        // The listings down to the working directory, and RUN naming it.
        let (mut dirs, mut run_body) = (Vec::new(), None);
        while run_body.is_none() || dirs.len() < 2 {
            let (ty, body) = early.pop_front().unwrap_or_else(recv);
            match LocalMsg::decode(ty, &body).unwrap() {
                LocalMsg::Dir(d) => {
                    dirs.push((d.dir, d.entries.iter().map(|e| e.node).collect::<Vec<_>>()))
                }
                LocalMsg::Run(_) => run_body = Some(body),
                m => panic!("{m:?} before RUN"),
            }
        }
        Harness {
            root: hello.root,
            h,
            rx,
            link,
            client,
            dirs,
            run_body: run_body.unwrap(),
        }
    }

    #[test]
    fn a_build_runs_reads_writes_and_exits() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir(t.path().join("sub")).unwrap();
        std::fs::write(t.path().join("sub/f"), "source").unwrap();
        let (stdout, stderr) = (Sink::default(), Sink::default());
        let a = start(
            params(t.path(), false),
            Box::new(stdout.clone()),
            Box::new(stderr.clone()),
            || None,
        );
        let (rx, dirs) = (&a.rx, &a.dirs);
        let send = |m: RemoteMsg<'_>| a.send(m);
        assert_eq!(dirs[0].0, a.root);
        let sub = dirs[0].1[0];
        let LocalMsg::Run(r) = decode("RUN", &a.run_body) else {
            unreachable!()
        };
        assert_eq!(
            (r.cwd, r.argv[0], r.env[0].name, r.umask),
            (sub, &b"make"[..], &b"LANG"[..], Some(0o027))
        );

        // A read of sub/f, output, and a new file sub/new.
        let f = dirs[1].1[0];
        send(RemoteMsg::Read(ReadReq {
            req: 9,
            node: f,
            version: 0,
            offset: 0,
            length: 1 << 20,
            whole: true,
        }));
        let data = next(rx, "DATA");
        let LocalMsg::Data(d) = decode("DATA", &data) else {
            unreachable!()
        };
        assert_eq!((d.req, d.bytes), (Some(9), &b"source"[..]));
        send(RemoteMsg::Io(Io {
            stream: Stream::Stdout,
            bytes: b"out\n",
        }));
        send(RemoteMsg::Io(Io {
            stream: Stream::Stderr,
            bytes: b"err\n",
        }));
        let obj = NodeRef(NodeRef::REMOTE | 1);
        send(RemoteMsg::Create(NewNode {
            seq: 1,
            parent: sub,
            name: b"new",
            object: obj,
            mode: 0o644,
        }));
        send(RemoteMsg::CloseWrite(CloseWrite {
            seq: 2,
            object: obj,
            content: 7,
            size: 5,
            hash: None,
        }));
        send(RemoteMsg::WData(WData {
            content: 7,
            offset: 0,
            bytes: b"hello",
        }));
        a.exit(
            Some(3),
            vec![acola_proto::Stat {
                name: b"uploads",
                value: 1,
            }],
        );
        next(rx, "BYE");
        let outcome = a.end();
        assert_eq!(outcome.code(), 3);
        assert_eq!(outcome.stats, [("uploads".to_string(), 1)]);
        assert_eq!(*stdout.0.lock().unwrap(), b"out\n");
        assert_eq!(*stderr.0.lock().unwrap(), b"err\n");
        assert_eq!(std::fs::read(t.path().join("sub/new")).unwrap(), b"hello");
    }

    #[test]
    fn a_read_only_session_refuses_results() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir(t.path().join("sub")).unwrap();
        let a = start(
            params(t.path(), true),
            Box::new(Sink::default()),
            Box::new(Sink::default()),
            || None,
        );
        let sub = a.dirs[0].1[0];
        let obj = NodeRef(NodeRef::REMOTE | 1);
        a.send(RemoteMsg::Create(NewNode {
            seq: 1,
            parent: sub,
            name: b"new",
            object: obj,
            mode: 0o644,
        }));
        a.send(RemoteMsg::CloseWrite(CloseWrite {
            seq: 2,
            object: obj,
            content: 7,
            size: 5,
            hash: None,
        }));
        a.send(RemoteMsg::WData(WData {
            content: 7,
            offset: 0,
            bytes: b"hello",
        }));
        a.exit(Some(0), vec![]);
        let outcome = a.end();
        let End::Lost(why) = &outcome.end else {
            panic!("{:?}", outcome.end)
        };
        assert!(why.contains("read-only"), "{why}");
        assert_eq!(outcome.code(), 255);
        // Nothing applied, not even a temporary file.
        let names = |d: &Path| -> Vec<_> {
            std::fs::read_dir(d)
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect()
        };
        assert_eq!(names(t.path()), ["sub"]);
        assert!(names(&t.path().join("sub")).is_empty());
    }

    #[test]
    fn exit_codes() {
        let o = |end, failures: Vec<Failure>| Outcome {
            end,
            stats: Vec::new(),
            failures,
            classes: Vec::new(),
            rtt: None,
            rate: None,
            gave_up: false,
        };
        let exit = |code, signal| End::Exit { code, signal };
        assert_eq!(o(exit(Some(2), None), vec![]).code(), 2);
        assert_eq!(o(exit(None, Some(9)), vec![]).code(), 137);
        assert_eq!(o(End::Lost("x".into()), vec![]).code(), 255);
        let f = Failure {
            seq: 1,
            errno: 5,
            detail: "x".into(),
        };
        assert_eq!(o(exit(Some(0), None), vec![f.clone()]).code(), 70);
        assert_eq!(o(exit(Some(0), None), vec![]).code(), 0);
        assert_eq!(o(exit(Some(1), None), vec![]).code(), 1);
        assert_eq!(o(exit(Some(255), None), vec![]).code(), 255);
        // Out of range: not truncated (256 would read as success).
        assert_eq!(o(exit(Some(256), None), vec![]).code(), 255);
        assert_eq!(o(exit(Some(-1), None), vec![]).code(), 255);
        assert_eq!(o(exit(None, None), vec![]).code(), 255);
        assert_eq!(o(exit(None, Some(1)), vec![]).code(), 129);
        assert_eq!(o(exit(None, Some(127)), vec![]).code(), 255);
        assert_eq!(o(exit(None, Some(200)), vec![]).code(), 255);
        assert_eq!(o(End::Lost("x".into()), vec![f.clone()]).code(), 255);
        assert_eq!(o(exit(None, Some(9)), vec![f]).code(), 70);
    }
}
