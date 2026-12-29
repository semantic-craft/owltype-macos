//! Time sources for tests. Only latency measurements and real I/O use the
//! monotonic clock. Logical time advances solely when the fixture requests it.
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct ManualClock(Arc<Mutex<Instant>>);

impl Default for ManualClock {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Instant::now())))
    }
}

impl ManualClock {
    pub fn now(&self) -> Instant {
        *self.0.lock().unwrap()
    }

    pub fn advance(&self, by: Duration) {
        *self.0.lock().unwrap() += by;
    }
}

pub struct Stopwatch<C> {
    clock: C,
    start: Instant,
}

impl<C: Fn() -> Instant> Stopwatch<C> {
    pub fn start(clock: C) -> Self {
        Self {
            start: clock(),
            clock,
        }
    }

    pub fn elapsed(&self) -> Duration {
        (self.clock)().duration_since(self.start)
    }

    pub fn remaining(&self, budget: Duration) -> Duration {
        budget.saturating_sub(self.elapsed())
    }

    pub fn deadline(&self, budget: Duration) -> Instant {
        self.start + budget
    }
}

pub fn benchmark() -> Stopwatch<impl Fn() -> Instant> {
    Stopwatch::start(Instant::now)
}

/// Bound the whole operation, including teardown. Propagate a worker panic
/// without joining a worker which may still be blocked on a regression.
pub fn within<T: Send + 'static>(
    timeout: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)));
    });
    rx.recv_timeout(timeout)
        .expect("worker did not finish in time")
        .unwrap_or_else(|payload| std::panic::resume_unwind(payload))
}

#[test]
fn one_budget_spans_multiple_operations() {
    let clock = ManualClock::default();
    let timer = Stopwatch::start(|| clock.now());
    let budget = Duration::from_millis(10);
    clock.advance(Duration::from_millis(3));
    assert_eq!(timer.remaining(budget), Duration::from_millis(7));
    clock.advance(Duration::from_millis(9));
    assert_eq!(timer.elapsed(), Duration::from_millis(12));
    assert_eq!(timer.remaining(budget), Duration::ZERO);
}
