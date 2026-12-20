use chrono::{DateTime, Utc};

/// Source of the current time. Production uses [`SystemClock`]; tests use a
/// fake clock they can move forward.
pub trait Clock: Send + Sync + 'static {
    fn now(&self) -> DateTime<Utc>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}
