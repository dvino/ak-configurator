//! Layout decisions use egui points after both OS scaling and in-app zoom.
//! Recompute per frame so moving a window between displays preserves state.
use egui::{Context, Vec2};

#[derive(Debug, Clone, Copy)]
pub(crate) struct ResponsiveViewport {
    size: Vec2,
}

impl ResponsiveViewport {
    pub(crate) fn new(size: Vec2) -> Self {
        Self { size }
    }

    pub(crate) fn from_ctx(ctx: &Context) -> Self {
        Self::new(ctx.content_rect().size())
    }

    pub(crate) fn compact(self) -> bool {
        self.size.x < 976.0 || self.size.y < 620.0
    }

    pub(crate) fn narrow(self) -> bool {
        self.size.x < 720.0
    }

    pub(crate) fn short(self) -> bool {
        self.size.y < 460.0
    }

    pub(crate) fn tiny(self) -> bool {
        self.size.x < 520.0 || self.size.y < 330.0
    }

    pub(crate) fn inset(self) -> f32 {
        if self.tiny() {
            6.0
        } else if self.narrow() || self.short() {
            10.0
        } else if self.compact() {
            16.0
        } else {
            20.0
        }
    }

    pub(crate) fn footer_height(self) -> f32 {
        if self.short() {
            30.0
        } else if self.compact() {
            36.0
        } else {
            58.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_density_tracks_available_logical_points() {
        for (size, compact, narrow, short, tiny) in [
            ((1200., 700.), false, false, false, false),
            ((976., 620.), false, false, false, false),
            ((800., 500.), true, false, false, false),
            ((720., 460.), true, false, false, false),
            ((640., 800.), true, true, false, false),
            ((1024., 400.), true, false, true, false),
            ((533., 333.), true, true, true, false),
            ((400., 250.), true, true, true, true),
        ] {
            let view = ResponsiveViewport::new(size.into());
            assert_eq!(view.compact(), compact);
            assert_eq!(view.narrow(), narrow);
            assert_eq!(view.short(), short);
            assert_eq!(view.tiny(), tiny);
            assert!(view.footer_height() + 2. * view.inset() <= size.1 * 0.25);
        }
    }
}
