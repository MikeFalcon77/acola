//! A queue bounded by the cost of what it holds: a producer waits while it is full, so a slow
//! consumer slows the producer down instead of letting memory grow.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

pub(crate) struct Bounded<T> {
    inner: Mutex<Inner<T>>,
    cv: Condvar,
    cap: usize,
}

struct Inner<T> {
    items: VecDeque<(T, usize)>,
    /// The sum of the queued items' costs.
    used: usize,
    closed: bool,
}

impl<T> Bounded<T> {
    pub(crate) fn new(cap: usize) -> Bounded<T> {
        Bounded {
            inner: Mutex::new(Inner {
                items: VecDeque::new(),
                used: 0,
                closed: false,
            }),
            cv: Condvar::new(),
            cap,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner<T>> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues `item`, first waiting while it would take the queue past its cap; an item costing
    /// more than the cap goes into an empty queue. False, with the item dropped, once the queue
    /// is closed.
    pub(crate) fn push(&self, item: T, cost: usize) -> bool {
        let mut g = self.lock();
        while !g.closed && g.used > 0 && g.used + cost > self.cap {
            g = self.cv.wait(g).unwrap_or_else(PoisonError::into_inner);
        }
        if g.closed {
            return false;
        }
        g.used += cost;
        g.items.push_back((item, cost));
        self.cv.notify_all();
        true
    }

    /// The next item, waiting for one; `None` once the queue is closed and empty.
    pub(crate) fn pop(&self) -> Option<T> {
        let mut g = self.lock();
        loop {
            if let Some((item, cost)) = g.items.pop_front() {
                g.used -= cost;
                self.cv.notify_all();
                return Some(item);
            }
            if g.closed {
                return None;
            }
            g = self.cv.wait(g).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Refuses new items; what is queued still comes out.
    pub(crate) fn close(&self) {
        self.lock().closed = true;
        self.cv.notify_all();
    }

    /// Closes the queue and drops what it holds.
    pub(crate) fn abandon(&self) {
        let mut g = self.lock();
        g.closed = true;
        g.items.clear();
        g.used = 0;
        self.cv.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::Bounded;
    use std::sync::Arc;
    use std::sync::mpsc;
    use std::time::Duration;

    /// Pushes `item` on another thread; the receiver gets push's result when it returns.
    fn push_later(q: &Arc<Bounded<u32>>, item: u32, cost: usize) -> mpsc::Receiver<bool> {
        let (tx, rx) = mpsc::channel();
        let q = q.clone();
        std::thread::spawn(move || tx.send(q.push(item, cost)).unwrap());
        rx
    }

    const BLOCKED: Duration = Duration::from_millis(100);
    const SOON: Duration = Duration::from_secs(10);

    #[test]
    fn push_waits_while_full() {
        let q = Arc::new(Bounded::new(10));
        assert!(q.push(1, 6));
        assert!(q.push(2, 4));
        let pushed = push_later(&q, 3, 1);
        assert!(
            pushed.recv_timeout(BLOCKED).is_err(),
            "pushed into a full queue"
        );
        assert_eq!(q.pop(), Some(1));
        assert!(pushed.recv_timeout(SOON).unwrap());
        assert_eq!((q.pop(), q.pop()), (Some(2), Some(3)));
    }

    #[test]
    fn an_item_over_the_cap_goes_into_an_empty_queue() {
        let q = Arc::new(Bounded::new(10));
        assert!(q.push(1, 50));
        let pushed = push_later(&q, 2, 1);
        assert!(pushed.recv_timeout(BLOCKED).is_err());
        assert_eq!(q.pop(), Some(1));
        assert!(pushed.recv_timeout(SOON).unwrap());
    }

    #[test]
    fn close_wakes_pushers_and_still_drains() {
        let q = Arc::new(Bounded::new(10));
        assert!(q.push(1, 10));
        let pushed = push_later(&q, 2, 1);
        assert!(pushed.recv_timeout(BLOCKED).is_err());
        q.close();
        assert!(!pushed.recv_timeout(SOON).unwrap());
        assert!(!q.push(3, 0));
        assert_eq!((q.pop(), q.pop()), (Some(1), None));
    }

    #[test]
    fn abandon_drops_what_is_queued() {
        let q = Arc::new(Bounded::new(10));
        assert!(q.push(1, 10));
        let pushed = push_later(&q, 2, 1);
        assert!(pushed.recv_timeout(BLOCKED).is_err());
        q.abandon();
        assert!(!pushed.recv_timeout(SOON).unwrap());
        assert_eq!(q.pop(), None);
    }

    #[test]
    fn pop_waits_for_an_item_or_the_close() {
        let q = Arc::new(Bounded::<u32>::new(10));
        let (tx, rx) = mpsc::channel();
        let q2 = q.clone();
        std::thread::spawn(move || {
            tx.send(q2.pop()).unwrap();
            tx.send(q2.pop()).unwrap();
        });
        assert!(rx.recv_timeout(BLOCKED).is_err());
        assert!(q.push(7, 1));
        assert_eq!(rx.recv_timeout(SOON).unwrap(), Some(7));
        q.close();
        assert_eq!(rx.recv_timeout(SOON).unwrap(), None);
    }
}
