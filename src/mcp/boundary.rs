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
#[cfg(test)]
pub(super) fn expire_request_for_test() {
    READ.with(|limit| limit.borrow_mut().as_mut().expect("active request").1 = Instant::now());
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

// A fresh FE06 acknowledgement starts a wait that suppresses input. Check
// the request deadline before and after each status exchange. Once admitted,
// finish only that exchange, even when cancellation arrives in flight.
pub(crate) fn request_expired() -> bool {
    READ.with(|limit| {
        limit
            .borrow()
            .as_ref()
            .is_some_and(|(_, deadline)| Instant::now() >= *deadline)
    })
}

#[derive(Clone, Copy)]
enum Packet {
    Normal,
    Poll,
    Confirm,
    Lock(Instant),
    Verify(Instant),
    Done,
}

thread_local! {
    static HOLD: std::cell::Cell<Packet> = const { std::cell::Cell::new(Packet::Normal) };
}

fn exchange<T>(first: Packet, run: impl FnOnce() -> T) -> T {
    struct End;
    impl Drop for End {
        fn drop(&mut self) {
            HOLD.set(Packet::Normal);
        }
    }
    assert!(matches!(HOLD.get(), Packet::Normal));
    HOLD.set(first);
    let _end = End;
    run()
}

pub(crate) fn hold_status<T>(poll: impl FnOnce() -> T) -> T {
    exchange(Packet::Poll, poll)
}

// An expired request still needs to end its acknowledged wait. The short
// closing window admits FE08 and then FE05 exactly once. It never renews
// the original request, extends a transport timeout or permits a retry.
pub(crate) fn end_hold<T>(stop: impl FnOnce() -> T) -> T {
    exchange(Packet::Lock(Instant::now() + Duration::from_secs(5)), stop)
}

pub(crate) fn check_packet(data: &[u8]) -> anyhow::Result<()> {
    check_packet_at(data, Instant::now())
}

fn check_packet_at(data: &[u8], now: Instant) -> anyhow::Result<()> {
    use Packet::*;
    let next = match (HOLD.get(), data) {
        (Normal, _) => return check(),
        (Poll, [0xfe, 7]) => Confirm,
        (Poll | Confirm, [0xfe, 5]) => Done,
        (Lock(limit), [0xfe, 8]) if now < limit => Verify(limit),
        (Verify(limit), [0xfe, 5]) if now < limit => Done,
        _ => {
            HOLD.set(Done);
            anyhow::bail!("Invalid or expired physical confirmation exchange");
        }
    };
    HOLD.set(next);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closing_a_hold_can_only_lock_then_verify_once_within_its_own_deadline() {
        let cancel = Arc::new(AtomicBool::new(true));
        let _scope = ReadScope::new(cancel, Duration::ZERO);
        assert!(request_expired());
        assert!(check_packet(&[254, 8]).is_err());
        end_hold(|| {
            assert!(check_packet(&[254, 8]).is_ok());
            assert!(check_packet(&[254, 5]).is_ok());
            assert!(check_packet(&[254, 5]).is_err());
        });
        for p in [
            &[254, 5][..],
            &[254, 6],
            &[254, 7],
            &[254, 8, 0],
            &[253, 1],
            &[11],
            &[7, 65],
        ] {
            end_hold(|| {
                assert!(check_packet(p).is_err());
                assert!(check_packet(&[254, 8]).is_err());
            });
        }
        for verify in [false, true] {
            let time = Instant::now();
            let limit = time + Duration::from_secs(5);
            exchange(Packet::Lock(limit), || {
                if verify {
                    check_packet_at(&[254, 8], time).unwrap();
                }
                let op = if verify { 5 } else { 8 };
                assert!(check_packet_at(&[254, op], limit).is_err());
                assert!(check_packet_at(&[254, op], time).is_err());
            });
        }
        assert!(check_packet(&[254, 8]).is_err());
        assert!(check().is_err());
    }

    #[test]
    fn only_a_single_status_exchange_can_finish_when_cancelled() {
        let cancel = Arc::new(AtomicBool::new(false));
        let _scope = ReadScope::new(cancel.clone(), Duration::from_secs(2));
        hold_status(|| {
            check_packet(&[254, 7]).unwrap();
            cancel.store(true, Ordering::Release);
            check_packet(&[254, 5]).unwrap();
            assert!(check_packet(&[254, 7]).is_err());
        });
        assert!(check_packet(&[254, 7]).is_err());
        for p in [&[254, 6][..], &[254, 8], &[253, 1], &[11], &[7, 65]] {
            hold_status(|| assert!(check_packet(p).is_err()));
        }
    }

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
