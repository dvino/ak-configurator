// SPDX-License-Identifier: GPL-3.0-or-later
//! Installation IO remains in the existing helper and its cooperative lease.
use super::*;
use crate::ak820_install_executor::{self as engine, InstallationResult, PreparedInstallation};
#[cfg(not(test))]
use crate::ak820_loader as loader;
use crate::ak820_loader::Command;
use crate::ak820_settings_backup::BackupResult;
use std::sync::atomic::AtomicU32;

impl HidDevice {
    pub(crate) fn ak820_execute_install(
        &self,
        plan: &PreparedInstallation,
        admission: &crate::ak820_release::ReleaseAdmission,
        cancel: &AtomicBool,
        progress: &AtomicU32,
        hold: &crate::ak820_update::HoldProgress,
        save_safety: impl FnOnce(&[u8]) -> BackupResult<()>,
    ) -> Result<InstallationResult> {
        ensure!(
            self.read_only.is_none() && !crate::isolated_runtime(),
            "Updates require the active keyboard in control mode"
        );
        let mut state = self
            .ak820
            .as_ref()
            .context("Not AK820")?
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ensure!(
            state.loaded && state.failure.is_none(),
            "Read and verify the keyboard before updating"
        );
        let source = state.image.context("No verified keyboard")?;
        plan.validate(source, admission)
            .map_err(anyhow::Error::msg)?;
        capture_check_cancel(cancel)?;
        // Retire this exact owner for every terminal outcome. Only the helper
        // holding the existing lease may enter the loader.
        state.loaded = false;
        state.failure = Some("Reconnect and verify the keyboard after the update".into());
        Ok(engine::execute(
            &mut ParentTransport {
                hid: self,
                cancel,
                erased: false,
                hold,
            },
            plan,
            source,
            admission,
            cancel,
            progress,
            save_safety,
        ))
    }
    fn install_io(&self, command: &WireCommand) -> BackupResult<[u8; 32]> {
        #[cfg(test)]
        {
            let _ = command;
            Err("Physical installation is disabled in test builds".into())
        }
        #[cfg(not(test))]
        match &self.backend {
            super::super::HidBackend::Proxy(proxy) => {
                proxy.install_command(command).map_err(|e| format!("{e:#}"))
            }
            _ => Err("Installation requires the exclusive native HID helper".into()),
        }
    }
}

struct ParentTransport<'a> {
    hid: &'a HidDevice,
    cancel: &'a AtomicBool,
    erased: bool,
    hold: &'a crate::ak820_update::HoldProgress,
}
impl engine::InstallTransport for ParentTransport<'_> {
    fn read_rom(&mut self) -> BackupResult<Vec<u8>> {
        let mut out = Vec::with_capacity(65536);
        while out.len() < 65536 {
            if !self.erased && self.cancel.load(Ordering::Acquire) {
                return Err("Installation cancelled before erase".into());
            }
            let count = (65536 - out.len()).min(24);
            let reply = self.hid.install_io(&WireCommand::Read {
                address: out.len() as u16,
                count: count as u8,
            })?;
            out.extend_from_slice(&reply[..count]);
        }
        Ok(out)
    }
    fn fresh_hold(&mut self, cancel: &AtomicBool) -> BackupResult<crate::ak820_update::HoldExit> {
        use crate::ak820_update::{wait_for_hold, HoldExit};
        if cancel.load(Ordering::Acquire) {
            return Ok(HoldExit::Cancelled);
        }
        self.hid.install_io(&WireCommand::Lock)?;
        if cancel.load(Ordering::Acquire) {
            return Ok(HoldExit::Cancelled);
        }
        self.hid.install_io(&WireCommand::StartHold)?;
        wait_for_hold(
            cancel,
            || {
                let status = self.hid.install_io(&WireCommand::PollHold)?;
                self.hold.record(&status)?;
                Ok(status[0] == 1)
            },
            || self.hid.install_io(&WireCommand::CancelHold).map(|_| ()),
        )
    }
    fn transition(&mut self) -> BackupResult<()> {
        self.hid.install_io(&WireCommand::Transition).map(|_| ())
    }
    fn loader_command(&mut self, command: Command, checksum: u32) -> BackupResult<()> {
        if command == Command::Erase {
            self.erased = true;
        }
        self.hid
            .install_io(&WireCommand::Loader {
                command: command as u8,
                checksum,
            })
            .map(|_| ())
    }
    fn loader_block(&mut self, report: &[u8; 65]) -> BackupResult<()> {
        self.hid
            .install_io(&WireCommand::Block {
                bytes: report[1..].to_vec(),
            })
            .map(|_| ())
    }
    fn reconnect(&mut self) -> BackupResult<()> {
        self.hid.install_io(&WireCommand::Reconnect).map(|_| ())
    }
}
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) enum WireCommand {
    Read { address: u16, count: u8 },
    Lock,
    StartHold,
    PollHold,
    CancelHold,
    Transition,
    Loader { command: u8, checksum: u32 },
    Block { bytes: Vec<u8> },
    Reconnect,
}
/// Scope a successful hold to one attempt on the current handle. The
/// keyboard checks the physical combination and measures the hold itself.
#[derive(Debug, PartialEq, Eq)]
enum Hold {
    New,
    Locked,
    Waiting,
    Confirmed,
    Ended,
}
impl Hold {
    fn end(&mut self) -> Result<()> {
        ensure!(
            matches!(self, Self::Waiting | Self::Confirmed),
            "No active physical hold"
        );
        *self = Self::Ended;
        Ok(())
    }

    fn require(&self, op: u8) -> Result<()> {
        ensure!(
            matches!(
                (self, op),
                (Self::New, 8) | (Self::Locked, 6) | (Self::Waiting, 7)
            ),
            "Out-of-order physical confirmation"
        );
        Ok(())
    }
    fn advance(&mut self, op: u8, unlocked: bool) {
        *self = match op {
            8 => Self::Locked,
            6 => Self::Waiting,
            7 if unlocked => Self::Confirmed,
            _ => Self::Waiting,
        };
    }
}
#[cfg(test)]
#[test]
fn no_reused_unlock_or_skipped_lock() {
    let mut hold = Hold::New;
    assert!(hold.require(6).is_err());
    assert!(hold.require(7).is_err());
    for (op, ready) in [(8, false), (6, false), (7, false), (7, true)] {
        hold.require(op).unwrap();
        hold.advance(op, ready);
        assert_eq!(hold == Hold::Confirmed, ready);
    }
    for op in [8, 6, 7] {
        assert!(hold.require(op).is_err());
    }
}
#[cfg(test)]
#[test]
fn only_an_acknowledged_hold_can_end_and_never_grants_a_transition_afterwards() {
    for mut h in [Hold::New, Hold::Locked] {
        assert!(h.end().is_err());
    }
    for mut h in [Hold::Waiting, Hold::Confirmed] {
        h.end().unwrap();
        assert_eq!(h, Hold::Ended);
        assert!(h.end().is_err());
        for op in [8, 6, 7] {
            assert!(h.require(op).is_err());
        }
    }
}

#[cfg(test)]
#[test]
fn cancelling_a_hold_requires_both_replies_and_never_retries() {
    for fail_at in 0..=7 {
        let mut sent = Vec::new();
        let result = verify_lock_exchange(|p| {
            assert_eq!(p[0], 0xfe);
            sent.push(p[1]);
            if p[1] == 8 {
                ensure!(fail_at != 1, "transport error");
                let mut reply = padded_request(p);
                if fail_at == 2 {
                    reply[31] = 1;
                }
                return Ok(reply);
            }
            ensure!(fail_at != 3, "missing status");
            let mut status = [0xff; 32];
            status[..6].copy_from_slice(&[0, 0, 0, 0, 0, 5]);
            match fail_at {
                4 => status[0] = 1,
                5 => status[1] = 1,
                6 => status[5] = 4,
                7 => status[31] = 0,
                _ => {}
            }
            Ok(status)
        });
        assert_eq!(result.is_ok(), fail_at == 0);
        if matches!(fail_at, 1 | 2) {
            assert_eq!(sent, [8]);
        } else {
            assert_eq!(sent, [8, 5]);
        }
    }
}

/// Helper-only state. An error ends the helper; no failed command is replayed.
#[cfg(not(test))]
pub(crate) struct InstallUsb {
    port: std::path::PathBuf,
    binding: [u8; 32],
    application: Option<hidapi::HidDevice>,
    loader: Option<hidapi::HidDevice>,
    hold: Hold,
    phase: u8,
    blocks: usize,
}
#[cfg(not(test))]
impl InstallUsb {
    pub(crate) fn open(device: &crate::device::Device) -> Result<Self> {
        ensure!(
            !crate::isolated_runtime(),
            "Installation is disabled in isolated application modes"
        );
        ensure!(device.is_ak820(), "Not an AK820 USB device");
        crate::ak820_release::ReleaseAdmission::update(ImageContract::Beta6)
            .map_err(anyhow::Error::msg)?;
        let api = hidapi::HidApi::new()?;
        let mut matches = api
            .device_list()
            .filter(|i| i.path().to_string_lossy() == device.path);
        let info = matches.next().context("Selected application disappeared")?;
        ensure!(matches.next().is_none(), "Ambiguous selected application");
        ensure!(
            matches!(info.bus_type(), hidapi::BusType::Usb),
            "Installation requires USB"
        );
        ensure!(
            info.usage_page() == 0xff60 && info.usage() == 0x61,
            "Unsupported application endpoint"
        );
        let port = usb_port(info.path())?;
        ensure!(
            !api.device_list()
                .any(|i| i.vendor_id() == 0x0c45 && i.product_id() == 0x7687),
            "An OEM loader is already present; no transition allowed"
        );
        let mut binding = [0; 32];
        if let Some(serial) = info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            use sha2::Digest;
            binding.copy_from_slice(&sha2::Sha256::digest(
                format!("ak820-owner-1|{}|{}", serial, port.display()).as_bytes(),
            ));
        }
        Ok(Self {
            binding,
            port,
            application: Some(info.open_device(&api)?),
            loader: None,
            hold: Hold::New,
            phase: 0,
            blocks: 0,
        })
    }
    fn raw(&self, request: &[u8]) -> Result<[u8; 32]> {
        let dev = self
            .application
            .as_ref()
            .context("Application is unavailable")?;
        let mut packet = [0u8; 33];
        packet[1..1 + request.len()].copy_from_slice(request);
        ensure!(dev.write(&packet)? == 33, "Short application write");
        let mut reply = [0; 32];
        ensure!(
            dev.read_timeout(&mut reply, 2500)? == 32,
            "Incomplete application reply"
        );
        Ok(reply)
    }
    fn find(&self, loader: bool) -> Result<hidapi::HidDevice> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(25);
        loop {
            let api = hidapi::HidApi::new()?;
            let mut found = None;
            for info in api.device_list() {
                let eligible = if loader {
                    info.vendor_id() == 0x0c45
                        && info.product_id() == 0x7687
                        && info.interface_number() == 1
                        && info.usage_page() == 12
                        && info.usage() == 1
                } else {
                    info.vendor_id() == 0x320f
                        && info.product_id() == 0x505b
                        && (info.usage_page() == 0xff60 && info.usage() == 0x61)
                };
                if eligible {
                    ensure!(
                        matches!(info.bus_type(), hidapi::BusType::Usb),
                        "Non-USB installation endpoint"
                    );
                    ensure!(
                        usb_port(info.path())? == self.port,
                        "An installation endpoint appeared on a different USB port"
                    );
                    if !loader && self.binding != [0; 32] {
                        use sha2::Digest;
                        let serial = info
                            .serial_number()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .context("Application serial disappeared after installation")?;
                        let rebound = sha2::Sha256::digest(
                            format!("ak820-owner-1|{}|{}", serial, self.port.display()).as_bytes(),
                        );
                        ensure!(
                            rebound.as_slice() == self.binding,
                            "Application serial differs after installation"
                        );
                    }
                    ensure!(found.is_none(), "Ambiguous installation endpoint");
                    found = Some(info.open_device(&api)?);
                }
            }
            if let Some(found) = found {
                return Ok(found);
            }
            ensure!(
                std::time::Instant::now() < deadline,
                "USB transition timed out; no retry or recovery"
            );
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    pub(crate) fn command(&mut self, command: WireCommand) -> Result<[u8; 32]> {
        ensure!(self.hold != Hold::Ended, "Physical confirmation ended");
        let mut out = [0; 32];
        match command {
            WireCommand::Read { address, count } => {
                ensure!(
                    (1..=24).contains(&count) && address as usize + count as usize <= 65536,
                    "Invalid ROM read"
                );
                ensure!(self.phase == 0 || self.phase == 6, "ROM read during flash");
                {
                    let p = [0xfd, 0, (address >> 8) as u8, address as u8, count];
                    let reply = self.raw(&p)?;
                    ensure!(reply[..5] == p, "ROM address differs");
                    out[..count as usize].copy_from_slice(&reply[5..5 + count as usize]);
                }
            }
            WireCommand::Lock | WireCommand::StartHold | WireCommand::PollHold => {
                ensure!(
                    self.phase == 0,
                    "Physical hold requires project application"
                );
                let op = match command {
                    WireCommand::Lock => 8,
                    WireCommand::StartHold => 6,
                    _ => 7,
                };
                self.hold.require(op)?;
                if op == 8 {
                    verify_lock_exchange(|p| self.raw(p))?;
                } else {
                    let reply = self.raw(&[0xfe, op])?;
                    validate_unlock_reply(op, &reply)?;
                    if op == 7 {
                        out = reply;
                    }
                }
                self.hold.advance(op, out[0] == 1);
            }
            WireCommand::CancelHold => {
                ensure!(self.phase == 0, "Physical confirmation already ended");
                self.hold.end()?;
                verify_lock_exchange(|p| self.raw(p))?;
            }
            WireCommand::Transition => {
                ensure!(self.phase == 0, "Transition already attempted");
                ensure!(self.hold == Hold::Confirmed, "Fresh physical hold required");
                self.phase = 1;
                {
                    let reply = self.raw(&[0x0b])?;
                    let mut expected = [0; 32];
                    expected[0] = 0x0b;
                    ensure!(reply == expected, "Project loader transition rejected");
                }
                self.application.take();
                let dev = self.find(true)?;
                self.loader = Some(dev);
            }
            WireCommand::Loader { command, checksum } => {
                let cmd = match command {
                    1 => Command::Identity,
                    2 => Command::Erase,
                    3 => Command::Begin,
                    4 => Command::Checksum,
                    5 => Command::Restart,
                    _ => bail!("Unknown loader command"),
                };
                let required = match cmd {
                    Command::Identity => 1,
                    Command::Erase => 2,
                    Command::Begin => 3,
                    Command::Checksum => 4,
                    Command::Restart => 5,
                };
                ensure!(self.phase == required, "Invalid loader command order");
                if cmd == Command::Checksum {
                    ensure!(self.blocks == 799, "Incomplete application payload");
                }
                self.phase += 1;
                let dev = self.loader.as_ref().context("No loader")?;
                // hidapi 2.6.6 checks the returned byte count internally and
                // returns IncompleteSendError on a short feature transfer.
                dev.send_feature_report(&loader::command_report(cmd, checksum))?;
                if cmd != Command::Restart {
                    std::thread::sleep(loader::response_delay(cmd));
                    let mut reply = [0; 65];
                    ensure!(
                        dev.get_feature_report(&mut reply)? == 65,
                        "Incomplete loader reply"
                    );
                    loader::validate_reply(&reply, cmd).map_err(anyhow::Error::msg)?;
                }
            }
            WireCommand::Block { bytes } => {
                ensure!(
                    self.phase == 4 && self.blocks < 799 && bytes.len() == 64,
                    "Invalid loader data block"
                );
                self.blocks += 1;
                let mut report = [0; 65];
                report[1..].copy_from_slice(&bytes);
                self.loader
                    .as_ref()
                    .context("No loader")?
                    .send_feature_report(&report)?;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            WireCommand::Reconnect => {
                ensure!(
                    self.phase == 6,
                    "Reconnect before successful flash sequence"
                );
                self.loader.take();
                let dev = self.find(false)?;
                self.application = Some(dev);
            }
        }
        Ok(out)
    }
}
#[cfg(target_os = "linux")]
pub(crate) fn usb_port(path: &std::ffi::CStr) -> Result<std::path::PathBuf> {
    let name = std::path::Path::new(path.to_str()?)
        .file_name()
        .context("Invalid hidraw path")?;
    let hid = std::fs::canonicalize(
        std::path::Path::new("/sys/class/hidraw")
            .join(name)
            .join("device"),
    )?;
    for ancestor in hid.ancestors() {
        if ancestor.join("idVendor").exists() && ancestor.join("idProduct").exists() {
            // Physical port path survives the application/loader VID/PID change.
            return Ok(ancestor.to_path_buf());
        }
    }
    bail!("Physical USB port unavailable")
}
#[cfg(all(test, target_os = "linux"))]
mod linux_port_tests {
    use super::usb_port;

    #[test]
    fn malformed_usb_paths_fail_before_sysfs_lookup() {
        for bytes in [b"\0".as_slice(), b"/\0".as_slice()] {
            let path = std::ffi::CStr::from_bytes_with_nul(bytes).unwrap();
            assert_eq!(
                usb_port(path).unwrap_err().to_string(),
                "Invalid hidraw path"
            );
        }
        let invalid_utf8 = c"\xff";
        assert!(usb_port(invalid_utf8)
            .unwrap_err()
            .root_cause()
            .is::<std::str::Utf8Error>());
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
pub(crate) fn usb_port(_path: &std::ffi::CStr) -> Result<std::path::PathBuf> {
    bail!(
        "This platform has no reviewed stable application/loader USB-location binding; installation is blocked"
    )
}

#[cfg(all(target_os = "windows", not(test)))]
pub(crate) fn usb_port(path: &std::ffi::CStr) -> Result<std::path::PathBuf> {
    use windows_sys::Win32::Devices::{DeviceAndDriverInstallation::*, Properties::*};
    let interface: Vec<u16> = path.to_str()?.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let mut kind = 0;
        let mut id = [0u16; 1024];
        let mut size = std::mem::size_of_val(&id) as u32;
        ensure!(
            CM_Get_Device_Interface_PropertyW(
                interface.as_ptr(),
                &DEVPKEY_Device_InstanceId,
                &mut kind,
                id.as_mut_ptr().cast(),
                &mut size,
                0
            ) == CR_SUCCESS
                && kind == DEVPROP_TYPE_STRING,
            "USB instance identity unavailable"
        );
        let mut node = 0;
        ensure!(
            CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) == CR_SUCCESS,
            "USB devnode unavailable"
        );
        for _ in 0..64 {
            let mut id = [0u16; 1024];
            ensure!(
                CM_Get_Device_IDW(node, id.as_mut_ptr(), id.len() as u32, 0) == CR_SUCCESS,
                "USB ancestry ID unavailable"
            );
            let text = String::from_utf16(
                &id[..id
                    .iter()
                    .position(|x| *x == 0)
                    .context("USB ancestry ID incomplete")?],
            )?
            .to_ascii_uppercase();
            ensure!(
                !text.starts_with("BTH") && !text.starts_with("BLUETOOTH"),
                "Bluetooth ancestry is forbidden"
            );
            if text.starts_with("USB\\VID_") && !text.contains("&MI_") {
                let mut paths = [0u16; 4096];
                let mut size = std::mem::size_of_val(&paths) as u32;
                let mut kind = 0;
                ensure!(
                    CM_Get_DevNode_PropertyW(
                        node,
                        &DEVPKEY_Device_LocationPaths,
                        &mut kind,
                        paths.as_mut_ptr().cast(),
                        &mut size,
                        0
                    ) == CR_SUCCESS
                        && kind == DEVPROP_TYPE_STRING_LIST,
                    "Physical USB location paths unavailable"
                );
                let end = paths
                    .iter()
                    .position(|x| *x == 0)
                    .context("USB location path incomplete")?;
                let path = String::from_utf16(&paths[..end])?.to_ascii_uppercase();
                ensure!(
                    !path.is_empty() && path.contains("USB("),
                    "Invalid physical USB location path"
                );
                return Ok(std::path::PathBuf::from(path));
            }
            let mut parent = 0;
            ensure!(
                CM_Get_Parent(&mut parent, node, 0) == CR_SUCCESS,
                "Physical USB ancestor unavailable"
            );
            node = parent;
        }
    }
    bail!("Physical USB ancestry exceeds bound")
}
#[cfg(target_os = "macos")]
pub(crate) fn usb_port(path: &std::ffi::CStr) -> Result<std::path::PathBuf> {
    use std::ffi::{c_char, c_void};
    type CF = *const c_void;
    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IORegistryEntryIDMatching(id: u64) -> CF;
        fn IOServiceGetMatchingService(port: u32, matching: CF) -> u32;
        fn IORegistryEntryCreateCFProperty(entry: u32, key: CF, allocator: CF, options: u32) -> CF;
        fn IOObjectRelease(object: u32) -> i32;
        fn IOObjectConformsTo(object: u32, name: *const c_char) -> u32;
        fn IORegistryEntryGetParentEntry(entry: u32, plane: *const c_char, parent: *mut u32)
            -> i32;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithCString(a: CF, s: *const c_char, encoding: u32) -> CF;
        fn CFNumberGetValue(v: CF, kind: i32, out: *mut i64) -> u8;
        fn CFNumberGetTypeID() -> usize;
        fn CFGetTypeID(v: CF) -> usize;
        fn CFRelease(v: CF);
    }
    struct Entry(u32);
    impl Drop for Entry {
        fn drop(&mut self) {
            unsafe {
                IOObjectRelease(self.0);
            }
        }
    }
    let id = path
        .to_str()?
        .strip_prefix("DevSrvsID:")
        .context("Unsupported macOS HID path")?
        .parse::<u64>()?;
    unsafe {
        let matching = IORegistryEntryIDMatching(id);
        ensure!(!matching.is_null(), "USB registry matching unavailable");
        let mut entry = Entry(IOServiceGetMatchingService(0, matching));
        ensure!(entry.0 != 0, "USB registry entry disappeared");
        for _ in 0..64 {
            ensure!(
                IOObjectConformsTo(entry.0, b"IOBluetoothDevice\0".as_ptr().cast()) == 0,
                "Bluetooth ancestry is forbidden"
            );
            if IOObjectConformsTo(entry.0, b"IOUSBHostDevice\0".as_ptr().cast()) != 0
                || IOObjectConformsTo(entry.0, b"IOUSBDevice\0".as_ptr().cast()) != 0
            {
                let key = CFStringCreateWithCString(
                    std::ptr::null(),
                    b"locationID\0".as_ptr().cast(),
                    0x08000100,
                );
                ensure!(!key.is_null(), "USB location key unavailable");
                let value = IORegistryEntryCreateCFProperty(entry.0, key, std::ptr::null(), 0);
                CFRelease(key);
                ensure!(!value.is_null(), "Physical USB location unavailable");
                let mut location = 0i64;
                let valid = CFGetTypeID(value) == CFNumberGetTypeID()
                    && CFNumberGetValue(value, 4, &mut location) != 0;
                CFRelease(value);
                ensure!(
                    valid && location > 0 && location <= u32::MAX as i64,
                    "Malformed physical USB location"
                );
                return Ok(std::path::PathBuf::from(format!(
                    "macos-usb-location:{location:08x}"
                )));
            }
            let mut parent = 0;
            ensure!(
                IORegistryEntryGetParentEntry(entry.0, b"IOService\0".as_ptr().cast(), &mut parent)
                    == 0
                    && parent != 0,
                "Physical USB ancestor unavailable"
            );
            entry = Entry(parent);
        }
    }
    bail!("Physical USB ancestry exceeds bound")
}
