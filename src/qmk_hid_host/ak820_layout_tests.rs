// SPDX-License-Identifier: GPL-3.0-or-later
//! Native detector with synthetic desktop services. Only the test wrapper
//! creates the bus and the private IBus address command.
use super::*;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use zbus::blocking::connection::Builder;
use zbus::blocking::{Connection, Proxy};

struct KdeSource(Arc<AtomicU32>);

#[zbus::interface(name = "org.kde.KeyboardLayouts")]
impl KdeSource {
    #[zbus(name = "getLayout")]
    fn layout(&self) -> u32 {
        self.0.load(Ordering::Acquire)
    }

    #[zbus(name = "getLayoutsList")]
    fn layouts(&self) -> Vec<(String, String, String)> {
        ["de", "ru", "us"]
            .into_iter()
            .map(|name| (name.into(), String::new(), String::new()))
            .collect()
    }
}

struct IbusSource(Arc<AtomicU32>);

#[zbus::interface(name = "org.freedesktop.IBus")]
impl IbusSource {
    fn get_global_engine(&self) -> zbus::zvariant::OwnedValue {
        let language = match self.0.load(Ordering::Acquire) {
            1 => "ru",
            2 => "us",
            _ => "de",
        };
        zbus::zvariant::StructureBuilder::new()
            .add_field("IBusEngineDesc")
            .add_field("")
            .add_field(format!("xkb:{language}::"))
            .add_field("Synthetic engine")
            .add_field("")
            .add_field(language)
            .add_field("GPL")
            .add_field("Test")
            .add_field("")
            .add_field(language)
            .build()
            .unwrap()
            .try_into()
            .unwrap()
    }
}

fn claim(bus: &Connection, service: &str) {
    let proxy = Proxy::new(
        bus,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .unwrap();
    // DO_NOT_QUEUE. Never displace a prior owner.
    let reply: u32 = proxy.call("RequestName", &(service, 4u32)).unwrap();
    assert_eq!(reply, 1);
}

#[test]
#[ignore = "requires scripts/test_ak820_layout_dbus.py and an isolated session bus"]
fn private_wayland_layout_sources() {
    let socket = std::env::var("AK820_PRIVATE_LAYOUT_BUS").unwrap();
    assert!(socket.starts_with("/tmp/ak820-layout-") && socket.ends_with("/bus"));
    let session = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap();
    assert_eq!(
        session.split(',').next(),
        Some(format!("unix:path={socket}").as_str())
    );
    assert!(wayland_layout_session());
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap();
    let index = Arc::new(AtomicU32::new(0));
    let connection = match desktop.as_str() {
        "KDE" | "sway" | "Hyprland" => {
            let bus = Builder::session()
                .unwrap()
                .serve_at(KDE_LAYOUT_PATH, KdeSource(index.clone()))
                .unwrap()
                .build()
                .unwrap();
            claim(&bus, KDE_LAYOUT_DESTINATION);
            Some(bus)
        }
        "GNOME" => {
            let bus = Builder::session()
                .unwrap()
                .serve_at(IBUS_PATH, IbusSource(index.clone()))
                .unwrap()
                .build()
                .unwrap();
            claim(&bus, IBUS_DESTINATION);
            Some(bus)
        }
        "Other" => None,
        unknown => panic!("Unknown test desktop {unknown}"),
    };
    let stale_kde = matches!(desktop.as_str(), "sway" | "Hyprland");
    if stale_kde {
        assert!(KdeLayoutTracker::new().is_some());
        assert!(!kde_layout_available());
        assert!(!platform_layout_check().ok);
    }
    let mut detector = Ak820LayoutDetector::new();
    for (group, language) in [
        (0, None),
        (1, Some("ru")),
        (2, Some("en")),
        (1, Some("ru")),
        (0, None),
    ] {
        index.store(group, Ordering::Release);
        let expected = if connection.is_some() && !stale_kde {
            language
        } else {
            None
        };
        assert_eq!(detector.current(), expected, "{desktop} group {group}");
    }
    drop(connection);
    assert_eq!(detector.current(), None);
}
