// build.rs does the only PNG decode and Lanczos resize. Borrow the finished
// pixels until a window or tray API requires an owned buffer.
#[derive(Clone, Copy)]
pub(crate) struct Icon {
    pub(crate) size: u32,
    pub(crate) rgba: &'static [u8],
}

macro_rules! icon {
    ($size:literal) => {
        Icon {
            size: $size,
            rgba: include_bytes!(concat!(env!("OUT_DIR"), "/icon-", $size, ".rgba")),
        }
    };
}

pub(crate) const SMALL: Icon = icon!(32);
pub(crate) const WINDOW: Icon = icon!(64);
#[cfg(any(test, target_os = "linux"))]
pub(crate) const TRAY: [Icon; 3] = [icon!(22), SMALL, icon!(48)];

impl Icon {
    pub(crate) fn egui(self) -> egui::IconData {
        egui::IconData {
            rgba: self.rgba.to_vec(),
            width: self.size,
            height: self.size,
        }
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    pub(crate) fn tray(self) -> Option<tray_icon::Icon> {
        tray_icon::Icon::from_rgba(self.rgba.to_vec(), self.size, self.size).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precomputed_icons_match_the_original_png_at_every_requested_size() {
        let source = image::load_from_memory_with_format(
            include_bytes!("../assets/ak-configurator-icon.png"),
            image::ImageFormat::Png,
        )
        .unwrap()
        .into_rgba8();
        assert_eq!(TRAY.map(|icon| icon.size), [22, 32, 48]);
        assert_eq!(WINDOW.size, 64);
        for Icon { size, rgba } in TRAY.into_iter().chain([WINDOW]) {
            let reference =
                image::imageops::resize(&source, size, size, image::imageops::FilterType::Lanczos3);
            assert_eq!(rgba.len(), (size * size * 4) as usize);
            assert!(rgba == reference.as_raw(), "pixel mismatch at {size}px");
        }
    }
}
