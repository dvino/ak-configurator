// SPDX-License-Identifier: GPL-3.0-or-later
//! Factory transport. Periodic discovery only inspects an existing inventory.
//! All commands run on the native worker with one live handle and port lease.
use crate::ak820_install_executor::{self as engine, HANDOFF};
use crate::ak820_loader::{self as loader, Command};
use crate::ak820_update::{first_install, InstallCopy};
use anyhow::{ensure, Result};
use std::ffi::CString;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

const APP: (u16, u16) = (0x320f, 0x505b);
const LOADER: (u16, u16) = (0x0c45, 0x7687);
const ROM_SIZE: usize = 65536;
const MUTABLE_START: usize = 0xa000;
const MUTABLE_END: usize = 0xd380;
const CHUNK: usize = 24;
pub(crate) const CONFIRM: u32 = 10;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Selection {
    path: CString,
    port: PathBuf,
    instance: String,
    serial: Option<String>,
}

#[derive(Default, Clone, PartialEq, Eq)]
pub(crate) enum Presence {
    #[default]
    Absent,
    Incomplete,
    Loader,
    Available(Selection),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    Connection,
    Cancelled,
    Capture,
    Unsupported,
    Package,
    Copy,
    Changed,
    Confirmation,
    Loader,
    Unverified,
}

type Outcome = std::result::Result<(), Failure>;

#[derive(Default)]
pub(crate) struct Progress {
    pub(crate) stage: AtomicU32,
    cancel: AtomicBool,
}

impl Progress {
    pub(crate) fn cancel(&self) -> bool {
        engine::request_cancel(&self.stage, &self.cancel)
    }
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
            || engine::cancelling(self.stage.load(Ordering::Acquire))
    }
    fn before(&self, next: u32) -> Outcome {
        self.stage
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |v| {
                (v < HANDOFF && next >= v && next <= HANDOFF).then_some(next)
            })
            .map(|_| ())
            .map_err(|_| Failure::Cancelled)
    }
    fn stopped(&self, error: Failure) -> Failure {
        if self.cancelled() {
            Failure::Cancelled
        } else {
            error
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Shape {
    vid: u16,
    pid: u16,
    interface: i32,
    page: u16,
    usage: u16,
}

// HID collections on one composite endpoint can share a path. Distinguish
// them by interface, usage page and usage; duplicates are ambiguous.
fn classify(shapes: &[Shape]) -> Result<Option<usize>> {
    if shapes.is_empty() {
        return Ok(None);
    }
    let mut control = None;
    for (n, shape) in shapes.iter().enumerate() {
        ensure!((shape.vid, shape.pid) == APP, "Unexpected target identity");
        ensure!(!shapes[..n].contains(shape), "Duplicate collection");
        let tuple = (shape.interface, shape.page, shape.usage);
        ensure!(
            matches!(
                tuple,
                (0, 1, 6) | (1, 0xff1c, 0x92) | (1, 1, 6) | (1, 1, 0x80) | (1, 12, 1) | (1, 1, 2)
            ),
            "Unsupported factory collection"
        );
        if tuple == (1, 0xff1c, 0x92) {
            control = Some(n);
        }
    }
    ensure!(control.is_some(), "Factory control missing");
    Ok(control)
}

#[cfg(not(test))]
fn listing(api: &hidapi::HidApi) -> Presence {
    use hidapi::BusType;
    let entries: Vec<_> = api
        .device_list()
        .filter(|d| matches!((d.vendor_id(), d.product_id()), APP | LOADER))
        .collect();
    if entries.is_empty() {
        return Presence::Absent;
    }
    let shapes: Vec<_> = entries
        .iter()
        .map(|d| Shape {
            vid: d.vendor_id(),
            pid: d.product_id(),
            interface: d.interface_number(),
            page: d.usage_page(),
            usage: d.usage(),
        })
        .collect();
    if entries
        .iter()
        .any(|d| !matches!(d.bus_type(), BusType::Usb))
    {
        return Presence::Incomplete;
    }
    let loader = shapes.iter().any(|s| (s.vid, s.pid) == LOADER);
    if loader && shapes.iter().all(|s| (s.vid, s.pid) == LOADER) {
        return Presence::Loader;
    }
    if !loader
        && shapes
            .iter()
            .any(|s| (s.interface, s.page, s.usage) == (1, 0xff60, 0x61))
        && !shapes.iter().any(|s| s.page == 0xff1c)
    {
        return Presence::Absent;
    }
    let Ok(Some(index)) = classify(&shapes) else {
        return Presence::Incomplete;
    };
    let d = entries[index];
    let Ok(port) = super::usb_port(d.path()) else {
        return Presence::Incomplete;
    };
    if entries
        .iter()
        .any(|other| super::usb_port(other.path()).as_ref().ok() != Some(&port))
    {
        return Presence::Incomplete;
    }
    let Ok(path) = d.path().to_str() else {
        return Presence::Incomplete;
    };
    let instance = crate::device::device_instance_token(path);
    if path.is_empty() || instance.is_empty() {
        return Presence::Incomplete;
    }
    Presence::Available(Selection {
        path: d.path().to_owned(),
        port,
        instance,
        serial: d.serial_number().map(str::to_owned),
    })
}

/// Existing full scan, with no second enumeration and no open/report request.
pub(crate) fn inspect(api: &hidapi::HidApi) -> Presence {
    #[cfg(test)]
    {
        let _ = api;
        Presence::Absent
    }
    #[cfg(not(test))]
    {
        if crate::isolated_runtime() {
            Presence::Absent
        } else {
            listing(api)
        }
    }
}

#[cfg(not(test))]
struct Native {
    selected: Selection,
    original: Option<hidapi::HidDevice>,
    next: super::InstallConnection,
    // Last field so all handles are dropped before the cooperative lease.
    _lease: crate::hid_ownership::DeviceLease,
}

#[cfg(not(test))]
impl Native {
    fn open(selected: Selection) -> Result<Self> {
        ensure!(!crate::isolated_runtime(), "Isolated run");
        let lease = crate::hid_ownership::DeviceLease::for_factory_port(&selected.port)?;
        let api = hidapi::HidApi::new()?;
        ensure!(
            listing(&api) == Presence::Available(selected.clone()),
            "Factory device changed"
        );
        // The selected path is opened once, even for multiple shared usages.
        let dev = api.open_path(&selected.path)?;
        let next = super::InstallConnection {
            port: selected.port.clone(),
            binding: [0; 32],
            application: None,
            loader: None,
        };
        let native = Self {
            selected,
            original: Some(dev),
            next,
            _lease: lease,
        };
        native.recheck()?;
        Ok(native)
    }
    fn device(&self) -> Result<&hidapi::HidDevice> {
        self.original
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Factory handle released"))
    }
}
fn request(address: usize, count: usize) -> Result<[u8; 64]> {
    ensure!(
        count > 0 && count <= CHUNK && address < ROM_SIZE && address + count <= ROM_SIZE,
        "Invalid ROM read bounds"
    );
    let mut packet = [0u8; 64];
    packet[0] = 4;
    packet[3] = 7;
    packet[4] = count as u8;
    packet[5..7].copy_from_slice(&(address as u16).wrapping_sub(0x7077).to_le_bytes());
    let checksum: u16 = packet[3..].iter().map(|&x| u16::from(x)).sum();
    packet[1..3].copy_from_slice(&checksum.to_le_bytes());
    Ok(packet)
}
fn validate_reply<'a>(request: &[u8; 64], reply: &'a [u8]) -> Result<&'a [u8]> {
    ensure!(
        reply.len() == 64 && reply[0] == 4 && reply[3..7] == request[3..7],
        "Invalid OEM reply"
    );
    ensure!(reply[7] == 0, "OEM ROM read rejected");
    Ok(&reply[8..8 + usize::from(request[4])])
}

// A single request gets one write and one bounded read. No draining or retries:
// an unexpected/stale reply invalidates this entire capture.
trait ReadReport {
    fn exchange(&mut self, packet: &[u8; 64]) -> Result<Vec<u8>>;
}
#[cfg(not(test))]
impl ReadReport for Native {
    fn exchange(&mut self, packet: &[u8; 64]) -> Result<Vec<u8>> {
        ensure!(
            self.device()?
                .write(packet)
                .map_err(|_| anyhow::anyhow!("OEM write failed"))?
                == 64,
            "Short OEM write"
        );
        let mut reply = [0u8; 65];
        let n = self
            .device()?
            .read_timeout(&mut reply, 2000)
            .map_err(|_| anyhow::anyhow!("OEM read failed"))?;
        ensure!(n == 64, "Incomplete OEM read");
        Ok(reply[..n].to_vec())
    }
}
fn read_range(
    io: &mut impl ReadReport,
    start: usize,
    end: usize,
    cancel: &impl Fn() -> bool,
    progress: &mut impl FnMut(usize, usize),
) -> Result<Vec<u8>> {
    ensure!(start <= end && end <= ROM_SIZE, "Invalid ROM read range");
    let mut bytes = Vec::with_capacity(end - start);
    while start + bytes.len() < end {
        ensure!(!cancel(), "OEM capture cancelled");
        let addr = start + bytes.len();
        let req = request(addr, CHUNK.min(end - addr))?;
        let reply = io.exchange(&req)?;
        bytes.extend_from_slice(validate_reply(&req, &reply)?);
        progress(bytes.len(), end - start);
    }
    ensure!(!cancel(), "OEM capture cancelled");
    Ok(bytes)
}
fn capture(
    io: &mut impl ReadReport,
    cancel: &impl Fn() -> bool,
    progress: &mut impl FnMut(usize, usize),
) -> Result<Vec<u8>> {
    let total = ROM_SIZE + MUTABLE_END - MUTABLE_START;
    let rom = read_range(io, 0, ROM_SIZE, cancel, &mut |done, _| {
        progress(done, total)
    })?;
    let second = read_range(io, MUTABLE_START, MUTABLE_END, cancel, &mut |done, _| {
        progress(ROM_SIZE + done, total)
    })?;
    ensure!(
        second == rom[MUTABLE_START..MUTABLE_END],
        "OEM mutable region changed during capture"
    );
    Ok(rom)
}

trait Transport: ReadReport {
    fn recheck(&self) -> Result<()>;
    fn enter(&mut self) -> Result<()>;
    fn send(&mut self, packet: &[u8; 65]) -> Result<()>;
    fn receive(&mut self) -> Result<[u8; 65]>;
    fn delay(&self, period: Duration);
    fn reconnect(&mut self) -> Result<()>;
    fn raw(&mut self, request: &[u8]) -> Result<[u8; 32]>;
}

#[cfg(not(test))]
impl Transport for Native {
    fn recheck(&self) -> Result<()> {
        let api = hidapi::HidApi::new()?;
        ensure!(
            listing(&api) == Presence::Available(self.selected.clone()),
            "Factory selection changed"
        );
        Ok(())
    }
    fn enter(&mut self) -> Result<()> {
        let mut packet = [0u8; 64];
        packet[..4].copy_from_slice(&[4, 0xee, 0xee, 0]);
        ensure!(
            self.device()?.write(&packet)? == packet.len(),
            "Incomplete transition"
        );
        self.original.take();
        self.next.enter_loader()
    }
    fn send(&mut self, packet: &[u8; 65]) -> Result<()> {
        self.next.send(packet)
    }
    fn receive(&mut self) -> Result<[u8; 65]> {
        self.next.receive()
    }
    fn delay(&self, period: Duration) {
        self.next.delay(period)
    }
    fn reconnect(&mut self) -> Result<()> {
        self.next.reconnect()
    }
    fn raw(&mut self, request: &[u8]) -> Result<[u8; 32]> {
        self.next.raw(request)
    }
}

fn command(io: &mut impl Transport, cmd: Command, checksum: u32) -> Result<()> {
    io.send(&loader::command_report(cmd, checksum))?;
    if cmd != Command::Restart {
        io.delay(loader::response_delay(cmd));
        loader::validate_reply(&io.receive()?, cmd).map_err(anyhow::Error::msg)?;
    }
    Ok(())
}

fn readback(io: &mut impl Transport, progress: &Progress) -> Result<Vec<u8>> {
    let ready = |io: &mut _| -> Result<()> {
        let status = Transport::raw(io, &[0xfd, 1])?;
        super::storage_ready(&status)?;
        ensure!(status[17] == 0, "Restarted keyboard is unlocked");
        Ok(())
    };
    ready(io)?;
    let mut bytes = Vec::with_capacity(ROM_SIZE);
    while bytes.len() < ROM_SIZE {
        let at = bytes.len();
        let count = (ROM_SIZE - at).min(CHUNK);
        let request = [0xfd, 0, (at >> 8) as u8, at as u8, count as u8];
        let reply = io.raw(&request)?;
        ensure!(reply[..5] == request, "Unexpected readback address");
        bytes.extend_from_slice(&reply[5..5 + count]);
        progress.stage.store(
            90 + ((bytes.len() * 9) / ROM_SIZE) as u32,
            Ordering::Release,
        );
    }
    ready(io)?;
    Ok(bytes)
}

fn transfer(io: &mut impl Transport, plan: &first_install::Plan, progress: &Progress) -> Outcome {
    // All checks and packetization must be ready before crossing this boundary.
    let packets = loader::PayloadReports::new(plan.payload()).map_err(|_| Failure::Package)?;
    let checksum = loader::checksum(plan.payload());
    progress.before(HANDOFF)?;
    io.enter().map_err(|_| Failure::Loader)?;
    command(io, Command::Identity, 0).map_err(|_| Failure::Loader)?;
    progress.stage.store(21, Ordering::Release);
    // Treat any error starting with erase as an unknown firmware state.
    let write = || -> Result<()> {
        command(io, Command::Erase, 0)?;
        command(io, Command::Begin, 0)?;
        for (index, packet) in packets.enumerate() {
            io.send(&packet)?;
            io.delay(Duration::from_millis(10));
            progress.stage.store(
                25 + ((index + 1) * 60 / loader::BLOCK_COUNT) as u32,
                Ordering::Release,
            );
        }
        command(io, Command::Checksum, checksum)?;
        command(io, Command::Restart, 0)?;
        progress.stage.store(90, Ordering::Release);
        io.reconnect()?;
        plan.verify_readback(&readback(io, progress)?)
            .map_err(anyhow::Error::msg)
    };
    write().map_err(|_| Failure::Unverified)?;
    progress.stage.store(100, Ordering::Release);
    Ok(())
}

/// Constructed only after a complete copy decision, verified image and fresh
/// selection. A previous prompt cannot supply this attempt's confirmation.
pub(crate) struct Approval(mpsc::Sender<()>);

impl Approval {
    #[cfg(test)]
    pub(crate) fn simulated() -> (Self, mpsc::Receiver<()>) {
        let (tx, rx) = mpsc::channel();
        (Self(tx), rx)
    }
    pub(crate) fn confirm(self) {
        let _ = self.0.send(());
    }
}

fn wait_for_confirmation(prompt: &mpsc::Sender<Approval>, progress: &Progress) -> Outcome {
    let (tx, rx) = mpsc::channel();
    prompt.send(Approval(tx)).map_err(|_| Failure::Cancelled)?;
    // The sender is private to the native confirmation control and this plan.
    // A disconnected or expired dialog cannot hand off the device.
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        if progress.cancelled() {
            return Err(Failure::Cancelled);
        }
        if Instant::now() >= deadline {
            return Err(Failure::Confirmation);
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(()) if Instant::now() < deadline => return progress.before(11),
            Ok(()) => return Err(Failure::Confirmation),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Failure::Cancelled),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

fn perform(
    io: &mut impl Transport,
    copy: &InstallCopy,
    progress: &Progress,
    confirm: &mpsc::Sender<Approval>,
    check: impl Fn() -> Outcome,
    prepare: impl FnOnce(Vec<u8>) -> std::result::Result<first_install::Plan, Failure>,
) -> Outcome {
    let cancelled = || progress.cancelled();
    progress.before(1)?;
    let source = capture(io, &cancelled, &mut |n, total| {
        let _ = progress.before(1 + (n * 5 / total) as u32);
    })
    .map_err(|_| progress.stopped(Failure::Capture))?;
    progress.before(7)?;
    let plan = prepare(source)?;
    progress.before(8)?;
    copy.save(&progress.cancel, || Ok(plan.original().to_vec()))
        .map_err(|_| progress.stopped(Failure::Copy))?;
    check()?;
    io.recheck().map_err(|_| Failure::Changed)?;
    progress.before(CONFIRM)?;
    wait_for_confirmation(confirm, progress)?;
    // The user may have spent time in a file/confirmation dialog. Compare
    // the whole image again on the same live handle before changing modes.
    let latest = read_range(io, 0, ROM_SIZE, &cancelled, &mut |n, total| {
        let _ = progress.before(11 + (n * 8 / total) as u32);
    })
    .map_err(|_| progress.stopped(Failure::Capture))?;
    if latest != plan.original() {
        return Err(Failure::Changed);
    }
    check()?;
    io.recheck().map_err(|_| Failure::Changed)?;
    transfer(io, &plan, progress)
}

/// Sole native entry point. No package argument or raw loader API.
pub(crate) fn run(
    selection: Selection,
    copy: InstallCopy,
    progress: &Progress,
    confirm: mpsc::Sender<Approval>,
) -> Outcome {
    #[cfg(test)]
    {
        let _ = (selection, copy, progress, confirm);
        Err(Failure::Connection)
    }
    #[cfg(not(test))]
    {
        if crate::isolated_runtime() {
            return Err(Failure::Connection);
        }
        #[cfg(target_os = "macos")]
        if crate::hid::macos_hid_scan_disabled_for_rosetta() {
            return Err(Failure::Connection);
        }
        let check = || first_install::recheck().map_err(|_| Failure::Package);
        check()?;
        #[cfg(target_os = "macos")]
        let _hid_lock = crate::hid::macos_hid_operation_lock();
        let mut io = Native::open(selection).map_err(|_| Failure::Connection)?;
        perform(&mut io, &copy, progress, &confirm, check, |source| {
            crate::ak820_image_pack::validate_factory_hardware(&source)
                .map_err(|_| Failure::Unsupported)?;
            first_install::Plan::prepare(source).map_err(|_| Failure::Package)
        })
    }
}
#[cfg(test)]
impl Selection {
    pub(crate) fn simulated() -> Self {
        Self {
            path: CString::new("mock").unwrap(),
            port: PathBuf::from("mock"),
            instance: "simulated".into(),
            serial: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn shape(interface: i32, page: u16, usage: u16) -> Shape {
        Shape {
            vid: APP.0,
            pid: APP.1,
            interface,
            page,
            usage,
        }
    }
    #[test]
    fn strict_classification() {
        let c = shape(1, 0xff1c, 0x92);
        assert_eq!(classify(&[]).unwrap(), None);
        assert_eq!(
            classify(&[shape(0, 1, 6), c, shape(1, 12, 1)]).unwrap(),
            Some(1)
        );
        assert!(classify(&[c, c]).is_err());
        assert!(classify(&[c, shape(1, 0xff60, 0x61)]).is_err());
        assert!(classify(&[c, shape(-1, 0, 0)]).is_err());
        assert!(classify(&[
            c,
            Shape {
                vid: LOADER.0,
                pid: LOADER.1,
                ..shape(1, 12, 1)
            }
        ])
        .is_err());
        assert!(classify(&[shape(1, 0xff60, 0x61)]).is_err());
    }
    #[test]
    fn packet_and_invalid_replies() {
        let req = request(0, 24).unwrap();
        assert_eq!(&req[3..7], &[7, 24, 0x89, 0x8f]);
        assert!(request(65535, 2).is_err());
        assert!(request(0, 0).is_err());
        let mut reply = req;
        reply[7] = 0;
        assert_eq!(validate_reply(&req, &reply).unwrap().len(), 24);
        assert!(validate_reply(&req, &reply[..63]).is_err());
        reply[5] ^= 1;
        assert!(validate_reply(&req, &reply).is_err());
        reply[5] ^= 1;
        reply[7] = 1;
        assert!(validate_reply(&req, &reply).is_err());
    }
    struct Fake {
        calls: usize,
        fail: Option<usize>,
        changed: bool,
    }
    impl ReadReport for Fake {
        fn exchange(&mut self, req: &[u8; 64]) -> Result<Vec<u8>> {
            self.calls += 1;
            if self.fail == Some(self.calls) {
                anyhow::bail!("synthetic failure");
            }
            let addr = u16::from_le_bytes([req[5], req[6]]).wrapping_add(0x7077) as usize;
            let mut out = *req;
            out[7] = 0;
            for i in 0..usize::from(req[4]) {
                out[8 + i] = (addr + i) as u8;
            }
            if self.changed && self.calls > ROM_SIZE.div_ceil(CHUNK) {
                out[8] ^= 1;
            }
            Ok(out.to_vec())
        }
    }
    #[test]
    fn capture_and_fail_stop() {
        let mut f = Fake {
            calls: 0,
            fail: None,
            changed: false,
        };
        let mut last = (0, 0);
        let rom = capture(&mut f, &|| false, &mut |d, t| last = (d, t)).unwrap();
        assert_eq!(rom.len(), ROM_SIZE);
        assert_eq!(last.0, last.1);
        let mut f = Fake {
            calls: 0,
            fail: None,
            changed: true,
        };
        assert!(capture(&mut f, &|| false, &mut |_, _| {}).is_err());
        let mut f = Fake {
            calls: 0,
            fail: Some(2),
            changed: false,
        };
        assert!(capture(&mut f, &|| false, &mut |_, _| {}).is_err());
        assert_eq!(f.calls, 2);
        let mut f = Fake {
            calls: 0,
            fail: None,
            changed: false,
        };
        assert!(capture(&mut f, &|| true, &mut |_, _| {}).is_err());
        assert_eq!(f.calls, 0);
    }
    mod model {
        include!("hid_ak820_oem_model.rs");
    }
}
