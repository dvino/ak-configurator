//! A bounded read transaction runs on the sole MCP owner thread. Check it
//! immediately before each transport call, including multi-page Vial reads.
use std::cell::RefCell;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

thread_local! {
    static READ: RefCell<Option<(Arc<AtomicBool>, Instant)>> = const { RefCell::new(None) };
}
pub(super) struct ReadScope(Option<(Arc<AtomicBool>, Instant)>);
impl ReadScope {
    pub(super) fn new(cancel: Arc<AtomicBool>, timeout: Duration) -> Self {
        Self(READ.with(|limit| limit.replace(Some((cancel, Instant::now() + timeout)))))
    }
}
impl Drop for ReadScope {
    fn drop(&mut self) {
        READ.with(|limit| limit.replace(self.0.take()));
    }
}
pub(crate) fn check() -> anyhow::Result<()> {
    READ.with(|limit| {
        if let Some((cancel, deadline)) = limit.borrow().as_ref() {
            anyhow::ensure!(!cancel.load(Ordering::Acquire), "Operation cancelled");
            anyhow::ensure!(Instant::now() < *deadline, "Operation deadline exceeded");
        }
        Ok(())
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_and_expiry_do_not_leak_into_later_reads() {
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let _scope = ReadScope::new(Arc::clone(&cancel), Duration::from_secs(1));
            assert!(check().is_ok());
            cancel.store(true, Ordering::Release);
            assert!(check().is_err());
        }
        cancel.store(false, Ordering::Release);
        {
            let _scope = ReadScope::new(cancel, Duration::ZERO);
            assert!(check().is_err());
        }
        assert!(check().is_ok());
    }
}

// A trace is local to the worker thread. Data bytes are classified and then
// discarded, including for commands that can contain private macro material.
thread_local! {
    static ACTIVITY: RefCell<Option<(crate::hid::ReadOnlyHidSession,u64)>> = const {RefCell::new(None)};
}
pub(super) struct ControlTrace(Option<(crate::hid::ReadOnlyHidSession, u64)>);
impl ControlTrace {
    pub(super) fn new(recorder: crate::hid::ReadOnlyHidSession) -> Self {
        Self(ACTIVITY.with(|c| c.replace(Some((recorder, 0)))))
    }
}
impl Drop for ControlTrace {
    fn drop(&mut self) {
        ACTIVITY.with(|c| c.replace(self.0.take()));
    }
}
pub(crate) fn tracing() -> bool {
    ACTIVITY.with(|c| c.borrow().is_some())
}
pub(crate) fn record(data: &[u8], elapsed: Duration, ok: bool, write: bool) {
    ACTIVITY.with(|c| {
        if let Some((trace, attempts)) = c.borrow_mut().as_mut() {
            if write {
                *attempts += 1;
            }
            trace.trace_control_packet(data, elapsed, ok);
        }
    })
}
pub(super) fn attempts() -> u64 {
    ACTIVITY.with(|c| c.borrow().as_ref().map_or(0, |t| t.1))
}
