// SPDX-License-Identifier: GPL-3.0-or-later
//! Device-free integration test for both sides of the installation channel.
//! Receives an independently checked package in memory. No real device,
//! external process, network access, OS handle or loader is involved.
use super::*;
use crate::ak820_image_pack::{APP_END, APP_START};
use crate::ak820_update::{HoldProgress, Inputs, Offer};
use std::cell::{Cell, RefCell};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    BadAddress,
    StaleSource,
    BadLock,
    InstantUnlock,
    EarlyUnlock,
    LockLost,
    BadStatus,
    UnlockedAfterRestart,
    EarlyBlock,
    WrongBlock,
    DropBlock,
    BadChecksum,
    Readback,
    ProtectedArea,
}

pub(super) struct InstallConnection {
    rom: Vec<u8>,
    seal: Option<(Offer, PreparedInstallation)>,
    fault: Fault,
    backed_up: bool,
    hold_started: bool,
    confirmed: bool,
    waiting: bool,
    start: std::time::Instant,
    phase: usize,
    sent: usize,
    remaining: usize,
    erased: bool,
    reconnected: bool,
    commands: Vec<u8>,
    raw_calls: Vec<Vec<u8>>,
    fail_raw_at: Option<usize>,
}

impl InstallConnection {
    fn new(rom: &[u8], seal: Option<(Offer, PreparedInstallation)>, fault: Fault) -> Self {
        Self {
            rom: rom.to_vec(),
            seal,
            fault,
            backed_up: false,
            hold_started: false,
            confirmed: false,
            waiting: false,
            start: std::time::Instant::now(),
            phase: 0,
            sent: 0,
            remaining: 0,
            erased: false,
            reconnected: false,
            commands: Vec::new(),
            raw_calls: Vec::new(),
            fail_raw_at: None,
        }
    }

    pub(super) fn now(&self) -> std::time::Instant {
        let ms = if !self.confirmed {
            0
        } else if self.fault == Fault::EarlyUnlock {
            2999
        } else {
            3000
        };
        self.start + std::time::Duration::from_millis(ms)
    }

    pub(super) fn raw(&mut self, p: &[u8]) -> Result<[u8; 32]> {
        self.raw_calls.push(p.to_vec());
        ensure!(self.fail_raw_at != Some(self.raw_calls.len()), "Injected transaction failure");
        ensure!(
            self.phase == 0 || self.reconnected,
            "Application not present"
        );
        let mut reply = padded_request(p);
        match p {
            &[0xfd, 0, hi, lo, n] => {
                let start = usize::from(u16::from_be_bytes([hi, lo]));
                let n = usize::from(n);
                ensure!(n > 0 && n <= 24 && start + n <= 65536, "Invalid read");
                reply[5..5 + n].copy_from_slice(&self.rom[start..start + n]);
                if self.fault == Fault::BadAddress {
                    reply[3] ^= 1;
                }
                if self.confirmed
                    && !self.reconnected
                    && start == 0
                    && self.fault == Fault::StaleSource
                {
                    reply[5] ^= 1;
                }
            }
            [0xfd, 1] => {
                reply[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]);
                reply[17] = u8::from(if self.reconnected {
                    self.fault == Fault::UnlockedAfterRestart
                } else {
                    self.confirmed && self.fault != Fault::LockLost
                });
                if self.fault == Fault::BadStatus {
                    reply[11] = 2;
                }
            }
            [0xfe, 8] => {
                ensure!(self.backed_up, "Missing safety copy");
                self.hold_started = false;
                self.confirmed = false;
            }
            [0xfe, 5] => {
                reply.fill(0xff);
                reply[..6].copy_from_slice(&[
                    u8::from(self.fault == Fault::BadLock),
                    0,
                    0,
                    0,
                    0,
                    5,
                ]);
            }
            [0xfe, 6] => {
                ensure!(
                    self.backed_up && !self.hold_started,
                    "Repeated confirmation"
                );
                self.hold_started = true;
            }
            [0xfe, 7] => {
                ensure!(self.hold_started && !self.confirmed, "Unexpected poll");
                reply = [0; 32];
                if !self.waiting && self.fault != Fault::InstantUnlock {
                    self.waiting = true;
                    reply[..3].copy_from_slice(&[0, 1, 30]);
                } else {
                    self.confirmed = true;
                    reply[0] = 1;
                }
            }
            [0x0b] => ensure!(self.confirmed && self.backed_up, "Early handoff"),
            _ => bail!("Unexpected application request"),
        }
        Ok(reply)
    }

    pub(super) fn bind(
        &mut self,
        bytes: &[u8],
        id: &str,
        confirmation: &str,
    ) -> Result<(Offer, PreparedInstallation)> {
        let (offer, plan) = self.seal.take().context("No independent binding")?;
        ensure!(
            offer.id() == id && plan.confirmation() == confirmation && plan.source_matches(bytes),
            "Binding differs"
        );
        Ok((offer, plan))
    }
    pub(super) fn enter_loader(&mut self) -> Result<()> {
        ensure!(self.confirmed && self.phase == 0, "Invalid handoff");
        self.phase = 1;
        Ok(())
    }
    pub(super) fn send(&mut self, report: &[u8; 65]) -> Result<()> {
        ensure!(report[0] == 0 && !self.reconnected, "Unexpected report");
        if self.remaining > 0 {
            ensure!(self.erased, "Missing erase");
            if self.fault == Fault::DropBlock && self.sent == 12 {
                bail!("Disconnected")
            }
            let start = APP_START + self.sent * 64;
            self.rom[start..start + 64].copy_from_slice(&report[1..]);
            self.remaining -= 1;
            self.sent += 1;
            return Ok(());
        }
        let cmd = report[1];
        ensure!(
            self.phase == usize::from(cmd) && report[2..5] == [0xaa, 0x55, 0],
            "Out of order"
        );
        self.commands.push(cmd);
        match cmd {
            1 => {}
            2 => {
                ensure!(!self.erased, "Duplicate erase");
                self.erased = true;
            }
            3 => {
                ensure!(
                    report[5..13] == [0, 0x28, 0, 0, 0x1f, 3, 0, 0],
                    "Wrong application range"
                );
                self.remaining = 799;
            }
            4 => {
                let sum: u32 = self.rom[APP_START..APP_END]
                    .iter()
                    .map(|b| u32::from(*b))
                    .sum();
                ensure!(
                    self.sent == 799 && report[9..13] == sum.to_le_bytes(),
                    "Bad transfer sum"
                );
            }
            5 => {}
            _ => bail!("Unexpected command"),
        }
        self.phase += 1;
        Ok(())
    }
    pub(super) fn delay(&self, _: std::time::Duration) {}
    pub(super) fn receive(&mut self) -> Result<[u8; 65]> {
        let cmd = *self.commands.last().context("No command")?;
        ensure!(cmd != 5, "Unexpected restart reply");
        let mut reply = [0; 65];
        reply[..9].copy_from_slice(&[0, cmd, 0xaa, 0x55, 0, 0xfa, 0xfa, 0xfa, 0xfa]);
        if cmd == 1 {
            reply[9..13].copy_from_slice(&[0, 0x11, 0x22, 0x33]);
        }
        Ok(reply)
    }
    pub(super) fn reconnect(&mut self) -> Result<()> {
        ensure!(self.phase == 6 && !self.reconnected, "Unexpected reconnect");
        self.reconnected = true;
        match self.fault {
            Fault::Readback => self.rom[0xc740] ^= 1,
            Fault::ProtectedArea => self.rom[0xfffe] ^= 1,
            _ => {}
        }
        Ok(())
    }
}

struct Channel(RefCell<InstallUsb>, Cell<bool>);
impl InstallChannel for Channel {
    fn install_io(&self, command: &WireCommand) -> BackupResult<[u8; 32]> {
        assert!(!self.1.get(), "Command after a terminal fault");
        let mut decoded: WireCommand =
            serde_json::from_slice(&serde_json::to_vec(command).unwrap()).unwrap();
        let mut usb = self.0.borrow_mut();
        match (&mut decoded, usb.io.fault) {
            (WireCommand::Loader { command: 1, .. }, Fault::EarlyBlock) => {
                decoded = WireCommand::Block { bytes: vec![0; 64] }
            }
            (
                WireCommand::Loader {
                    command: 4,
                    checksum,
                },
                Fault::BadChecksum,
            ) => *checksum ^= 1,
            (WireCommand::Block { bytes }, Fault::WrongBlock) => bytes[0] ^= 1,
            _ => {}
        }
        let result = usb.command(decoded).map_err(|e| e.to_string());
        self.1.set(result.is_err());
        #[cfg(feature = "mcp")]
        crate::mcp::boundary::record_install(command, result.is_ok());
        result
    }
}

pub(crate) fn exercise_install_wire(
    rom: &[u8],
    offer: &Offer,
    plan: &PreparedInstallation,
    sealed: PreparedInstallation,
    inputs: &Inputs,
    faults: bool,
) {
    let run = |fault: Fault, seal: PreparedInstallation| {
        let endpoint = InstallConnection::new(rom, Some((offer.clone(), seal)), fault);
        let wire = Channel(RefCell::new(InstallUsb::new(endpoint)), Cell::new(false));
        let progress = AtomicU32::new(0);
        let cancel = AtomicBool::new(false);
        let hold = HoldProgress::default();
        let mut parent = ParentTransport {
            hid: &wire,
            offer,
            cancel: &cancel,
            erased: false,
            hold: &hold,
        };
        let result = engine::execute(
            &mut parent,
            plan,
            &offer.source,
            offer,
            &cancel,
            &progress,
            |saved| {
                let mut session = wire.0.borrow_mut();
                assert!(
                    session.sealed.is_some() && !session.io.hold_started && !session.io.backed_up
                );
                assert!(saved == rom);
                session.io.backed_up = true;
                Ok(())
            },
        );
        let mut usb = wire.0.into_inner();
        let io = &usb.io;
        use engine::InstallFirmwareOutcome as Outcome;
        match fault {
            Fault::None => {
                assert!(result.error.is_none(), "wire test did not reach readback");
                assert_eq!(result.firmware, Outcome::Verified);
                assert_eq!(progress.load(Ordering::Acquire), 100);
                assert_eq!(usb.phase, Phase::Complete);
                assert!(io.reconnected && io.erased && io.confirmed);
                assert_eq!(io.commands, [1, 2, 3, 4, 5]);
                assert_eq!(io.sent, 799);
                assert!(plan.verify_readback(&io.rom).is_ok());
            }
            Fault::BadAddress
            | Fault::StaleSource
            | Fault::BadLock
            | Fault::EarlyBlock
            | Fault::InstantUnlock
            | Fault::EarlyUnlock
            | Fault::LockLost
            | Fault::BadStatus => {
                if matches!(fault, Fault::InstantUnlock | Fault::EarlyUnlock) {
                    assert!(io.confirmed && io.hold_started);
                    assert_eq!(io.raw_calls.last().map(Vec::as_slice), Some(&[0xfe, 7][..]));
                }
                assert_eq!(result.firmware, Outcome::NotAttempted);
                assert!(!io.erased && io.commands.is_empty() && result.error.is_some());
            }
            Fault::WrongBlock | Fault::DropBlock | Fault::BadChecksum => {
                assert_eq!(result.firmware, Outcome::Unknown);
                assert!(result.error.is_some() && io.erased && !io.reconnected);
                assert_eq!(io.commands, [1, 2, 3]);
                assert_eq!(
                    io.sent,
                    match fault {
                        Fault::WrongBlock => 0,
                        Fault::DropBlock => 12,
                        _ => 799,
                    }
                );
            }
            Fault::Readback | Fault::ProtectedArea | Fault::UnlockedAfterRestart => {
                assert_eq!(result.firmware, Outcome::Unknown);
                assert!(result.error.is_some() && io.erased && io.reconnected);
                assert_eq!(io.commands, [1, 2, 3, 4, 5]);
                assert_eq!(io.sent, 799);
            }
        }
        // The channel is retired on the first failure. A successful session
        // also cannot be used for a second erase or new source read.
        if matches!(usb.phase, Phase::Failed | Phase::Complete) {
            assert!(usb
                .command(WireCommand::Read {
                    address: 0,
                    count: 24
                })
                .is_err());
            assert!(usb
                .command(WireCommand::Loader {
                    command: 2,
                    checksum: 0
                })
                .is_err());
        }
    };
    // Exercise cancellation on the actual helper state and its original model
    // connection. Every failed exchange must retire that connection immediately.
    for confirmed in [false, true] {
        for fail_at in [None, Some(1), Some(2), Some(3)] {
            let endpoint = InstallConnection::new(rom, None, Fault::None);
            let mut usb = InstallUsb::new(endpoint);
            usb.sealed = Some((offer.clone(),
                PreparedInstallation::prepare(rom.to_vec(), inputs, offer).unwrap()));
            usb.hold = if confirmed { Hold::Confirmed } else { Hold::Waiting };
            usb.io.backed_up = true;
            usb.io.hold_started = !confirmed;
            usb.io.confirmed = confirmed;
            usb.io.fail_raw_at = fail_at;
            let result = usb.command(WireCommand::CancelHold);
            assert_eq!(result.is_err(), fail_at.is_some());
            let expected: &[&[u8]] = &[&[0xfe, 5], &[0xfe, 8], &[0xfe, 5]];
            let count = fail_at.unwrap_or(3);
            assert_eq!(usb.io.raw_calls.iter().map(Vec::as_slice).collect::<Vec<_>>(), expected[..count]);
            let prior = usb.io.raw_calls.len();
            assert!(usb.command(WireCommand::CancelHold).is_err());
            assert_eq!(usb.io.raw_calls.len(), prior);
        }
    }
    // A different, unprepared owner cannot issue cancellation traffic.
    let mut other = InstallUsb::new(InstallConnection::new(rom, None, Fault::None));
    assert!(other.command(WireCommand::CancelHold).is_err());
    assert!(other.io.raw_calls.is_empty());
    run(Fault::None, sealed);
    if faults {
        for fault in [
            Fault::BadAddress,
            Fault::StaleSource,
            Fault::BadLock,
            Fault::EarlyUnlock,
            Fault::InstantUnlock,
            Fault::LockLost,
            Fault::BadStatus,
            Fault::UnlockedAfterRestart,
            Fault::EarlyBlock,
            Fault::WrongBlock,
            Fault::DropBlock,
            Fault::BadChecksum,
            Fault::Readback,
            Fault::ProtectedArea,
        ] {
            run(
                fault,
                PreparedInstallation::prepare(rom.to_vec(), inputs, offer).unwrap(),
            );
        }
    }
}

#[test]
fn helper_rejects_reordered_input_before_any_device_command() {
    for command in [
        WireCommand::Bind {
            id: String::new(),
            confirmation: String::new(),
        },
        WireCommand::Read {
            address: 1,
            count: 24,
        },
        WireCommand::Read {
            address: 0,
            count: 0,
        },
        WireCommand::Read {
            address: 0,
            count: 25,
        },
        WireCommand::Lock,
        WireCommand::StartHold,
        WireCommand::PollHold,
        WireCommand::CancelHold,
        WireCommand::Transition,
        WireCommand::Loader {
            command: 1,
            checksum: 0,
        },
        WireCommand::Loader {
            command: 2,
            checksum: 0,
        },
        WireCommand::Block { bytes: vec![0; 64] },
        WireCommand::Reconnect,
    ] {
        let mut usb = InstallUsb::new(InstallConnection::new(&[], None, Fault::None));
        assert!(usb.command(command).is_err());
        assert_eq!(usb.phase, Phase::Failed);
        assert!(usb
            .command(WireCommand::Read {
                address: 0,
                count: 1
            })
            .is_err());
        assert!(!usb.io.erased && !usb.io.hold_started && usb.io.commands.is_empty());
    }
}
