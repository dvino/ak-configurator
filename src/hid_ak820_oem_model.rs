// SPDX-License-Identifier: GPL-3.0-or-later
// Synthetic transport only. No device handle, file discovery or untrusted package input.
use super::*;
use crate::ak820_image_pack::{APP_END, APP_START};
use std::cell::Cell;

const FIRST: usize = ROM_SIZE.div_ceil(CHUNK) + (MUTABLE_END - MUTABLE_START).div_ceil(CHUNK);

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    #[default]
    None,
    Changed,
    Disconnected,
    Enter,
    Send(usize),
    Receive(usize),
    Reconnect,
    Storage,
    Unlocked,
    Address,
    Readback(usize),
    FinalStatus,
}

struct Model {
    src: Fake,
    fault: Fault,
    probes: Cell<usize>,
    enters: usize,
    sent: Vec<[u8; 65]>,
    receives: usize,
    reconnects: usize,
    reads: usize,
}

fn payload() -> Vec<u8> {
    (APP_START..APP_END).map(|pos| !(pos as u8)).collect()
}

impl Model {
    fn new(fault: Fault) -> Self {
        Self {
            src: Fake {
                calls: 0,
                fail: None,
                changed: false,
            },
            fault,
            probes: Cell::new(0),
            enters: 0,
            sent: Vec::new(),
            receives: 0,
            reconnects: 0,
            reads: 0,
        }
    }

    fn execute(&mut self, copy: InstallCopy, progress: &Progress, approve: bool) -> Outcome {
        let (prompt, rx) = mpsc::channel::<Approval>();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                if let Ok(confirmation) = rx.recv() {
                    assert_eq!(progress.stage.load(Ordering::Acquire), CONFIRM);
                    if approve {
                        confirmation.confirm()
                    }
                }
            });
            let result = perform(
                self,
                &copy,
                progress,
                &prompt,
                || Ok(()),
                |rom| Ok(first_install::Plan::modeled(rom, &payload())),
            );
            drop(prompt);
            result
        })
    }

    fn attempt(&mut self) -> Outcome {
        self.execute(InstallCopy::once(None), &Progress::default(), true)
    }
}

impl ReadReport for Model {
    fn exchange(&mut self, req: &[u8; 64]) -> Result<Vec<u8>> {
        ensure!(self.enters == 0);
        let mut reply = self.src.exchange(req)?;
        if self.src.calls == FIRST + 1 && self.fault == Fault::Changed {
            reply[8] ^= 1;
        }
        Ok(reply)
    }
}

impl Transport for Model {
    fn recheck(&self) -> Result<()> {
        self.probes.set(self.probes.get() + 1);
        ensure!(self.probes.get() != 2 || self.fault != Fault::Disconnected);
        Ok(())
    }
    fn enter(&mut self) -> Result<()> {
        self.enters += 1;
        assert_eq!(self.enters, 1);
        assert_eq!(self.probes.get(), 2);
        assert_eq!(self.src.calls, FIRST + ROM_SIZE.div_ceil(CHUNK));
        ensure!(self.fault != Fault::Enter);
        Ok(())
    }
    fn send(&mut self, packet: &[u8; 65]) -> Result<()> {
        assert_eq!(self.enters, 1);
        self.sent.push(*packet);
        ensure!(self.fault != Fault::Send(self.sent.len()));
        Ok(())
    }
    fn receive(&mut self) -> Result<[u8; 65]> {
        self.receives += 1;
        let mut reply = *self.sent.last().unwrap();
        assert_eq!(reply[1] as usize, self.receives);
        reply[5..9].fill(0xfa);
        if self.receives == 1 {
            reply[9..13].copy_from_slice(&[0, 0x11, 0x22, 0x33]);
        }
        if self.fault == Fault::Receive(self.receives) {
            reply[6] ^= 0x40;
        }
        Ok(reply)
    }
    fn delay(&self, period: Duration) {
        assert_eq!(
            period,
            match self.sent.len() {
                1 | 3 => Duration::from_millis(100),
                2 => Duration::from_secs(7),
                803 => Duration::from_secs(1),
                4..=802 => Duration::from_millis(10),
                _ => unreachable!(),
            }
        );
    }
    fn reconnect(&mut self) -> Result<()> {
        self.reconnects += 1;
        assert_eq!(self.sent.len(), 804);
        ensure!(self.fault != Fault::Reconnect);
        Ok(())
    }
    fn raw(&mut self, request: &[u8]) -> Result<[u8; 32]> {
        assert_eq!(self.reconnects, 1);
        self.reads += 1;
        let mut out = [0u8; 32];
        if request == [0xfd, 1] {
            out[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]);
            if self.fault == Fault::Storage || self.fault == Fault::FinalStatus && self.reads > 1 {
                out[4] = 1;
            }
            if self.fault == Fault::Unlocked {
                out[17] = 1;
            }
        } else {
            assert_eq!(request[..2], [0xfd, 0]);
            let address = usize::from(u16::from_be_bytes([request[2], request[3]]));
            assert_eq!(address, (self.reads - 2) * CHUNK);
            let len = usize::from(request[4]);
            assert_eq!(len, (ROM_SIZE - address).min(CHUNK));
            out[..5].copy_from_slice(request);
            if self.fault == Fault::Address {
                out[2] ^= 1;
            }
            for (i, pos) in (address..address + len).enumerate() {
                let b = pos as u8;
                let b = if (APP_START..APP_END).contains(&pos) {
                    !b
                } else {
                    b
                };
                out[5 + i] = b ^ u8::from(self.fault == Fault::Readback(pos));
            }
        }
        Ok(out)
    }
}

#[test]
fn first_install_with_or_without_copy_has_identical_verified_write_window() {
    for saved in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let file = root.join("chosen.bin");
        let p = Progress::default();
        let mut io = Model::new(Fault::None);
        io.execute(InstallCopy::once(saved.then(|| file.clone())), &p, true)
            .unwrap();
        assert_eq!(p.stage.load(Ordering::Acquire), 100);
        assert!(!p.cancel());
        assert_eq!(io.sent.len(), 804);
        assert_eq!(io.sent[0], loader::command_report(Command::Identity, 0));
        assert_eq!(io.sent[1], loader::command_report(Command::Erase, 0));
        assert_eq!(io.sent[2], loader::command_report(Command::Begin, 0));
        let body = payload();
        for (report, bytes) in io.sent[3..802].iter().zip(body.chunks_exact(64)) {
            assert_eq!(report[0], 0);
            assert_eq!(&report[1..], bytes);
        }
        assert_eq!(
            io.sent[802],
            loader::command_report(Command::Checksum, loader::checksum(&body))
        );
        assert_eq!(io.sent[803], loader::command_report(Command::Restart, 0));
        assert_eq!(
            (io.receives, io.reconnects, io.reads),
            (4, 1, 2 + ROM_SIZE.div_ceil(CHUNK))
        );
        if saved {
            assert_eq!(
                std::fs::read(file).unwrap(),
                (0..ROM_SIZE).map(|pos| pos as u8).collect::<Vec<_>>()
            );
        } else {
            assert!(!file.exists());
        }
    }
}

#[test]
fn first_install_only_issues_approval_for_a_bound_verified_plan() {
    let mut io = Model::new(Fault::None);
    let p = Progress::default();
    let (tx, rx) = mpsc::channel();
    assert_eq!(
        perform(
            &mut io,
            &InstallCopy::once(None),
            &p,
            &tx,
            || Ok(()),
            |_| Err(Failure::Package)
        ),
        Err(Failure::Package)
    );
    assert!(rx.try_recv().is_err());
    assert_eq!(io.enters, 0);
    let mut io = Model::new(Fault::None);
    let p = Progress::default();
    assert!(p.cancel());
    assert_eq!(
        io.execute(InstallCopy::once(None), &p, true),
        Err(Failure::Cancelled)
    );
    assert_eq!(io.src.calls, 0);
    assert_eq!(io.enters, 0);
    let mut io = Model::new(Fault::None);
    assert_eq!(
        io.execute(InstallCopy::once(None), &Progress::default(), false),
        Err(Failure::Cancelled)
    );
    assert_eq!(io.src.calls, FIRST);
    assert_eq!(io.enters, 0);
    let mut io = Model::new(Fault::None);
    assert_eq!(
        io.execute(
            InstallCopy::once(Some("relative".into())),
            &Progress::default(),
            true
        ),
        Err(Failure::Copy)
    );
    assert_eq!(io.enters, 0);
    for fault in [Fault::Disconnected, Fault::Changed] {
        let mut io = Model::new(fault);
        assert_eq!(io.attempt(), Err(Failure::Changed));
        assert_eq!(io.enters, 0);
    }
    for fail in [1, FIRST, FIRST + 1, FIRST + ROM_SIZE.div_ceil(CHUNK)] {
        let mut io = Model::new(Fault::None);
        io.src.fail = Some(fail);
        assert_eq!(io.attempt(), Err(Failure::Capture));
        assert_eq!(io.src.calls, fail);
        assert_eq!(io.enters, 0);
    }
}

#[test]
fn first_install_never_retries_or_restarts_after_a_failed_exchange() {
    for fault in [
        Fault::Enter,
        Fault::Send(1),
        Fault::Receive(1),
        Fault::Send(2),
        Fault::Receive(2),
        Fault::Send(3),
        Fault::Receive(3),
        Fault::Send(4),
        Fault::Send(425),
        Fault::Send(802),
        Fault::Send(803),
        Fault::Receive(4),
        Fault::Send(804),
        Fault::Reconnect,
        Fault::Storage,
        Fault::Unlocked,
        Fault::Address,
        Fault::FinalStatus,
        Fault::Readback(0),
        Fault::Readback(0x27c4),
        Fault::Readback(0x27ff),
        Fault::Readback(APP_START),
        Fault::Readback(APP_END - 1),
        Fault::Readback(APP_END),
        Fault::Readback(0xffff),
    ] {
        let mut io = Model::new(fault);
        let expected = match fault {
            Fault::Enter | Fault::Send(1) | Fault::Receive(1) => Failure::Loader,
            _ => Failure::Unverified,
        };
        assert_eq!(io.attempt(), Err(expected), "{fault:?}");
        let last = match fault {
            Fault::Enter => 0,
            Fault::Send(i) => i,
            Fault::Receive(4) => 803,
            Fault::Receive(i) => i,
            _ => 804,
        };
        assert_eq!(io.enters, 1);
        assert_eq!(io.sent.len(), last, "{fault:?}");
        assert_eq!(
            io.reconnects,
            usize::from(last == 804 && !matches!(fault, Fault::Send(_)))
        );
        let reads = match fault {
            Fault::Storage | Fault::Unlocked => 1,
            Fault::Address => 2,
            Fault::FinalStatus | Fault::Readback(_) => 2 + ROM_SIZE.div_ceil(CHUNK),
            _ => 0,
        };
        assert_eq!(io.reads, reads, "{fault:?}");
    }
}
