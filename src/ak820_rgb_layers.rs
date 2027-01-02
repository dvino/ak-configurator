//! Shared resolution of Fn colors for the local preview and a qualified
//! Direct stream. The worker receives only roles, never the editable layout.

use crate::ak820_rgb::{slot_for_matrix, LED_COUNT, RGB_MAX_BRIGHTNESS};
use crate::ak820_rgb_scheduler::Frame;
use crate::keyboard::{KeyBinding, KeyboardLayout};

/// Resolve one position from the highest active layer down. KC_NO is
/// an explicit assignment, while KC_TRNS inherits from the next layer.
pub(crate) fn action_at(layout: &KeyboardLayout, mask: u8, key: usize) -> Option<(usize, u16)> {
    (0..6)
        .rev()
        .filter(|layer| mask & (1 << layer) != 0)
        .find_map(|layer| match *layout.layers.get(layer)?.get(key)? {
            KeyBinding::Vial(1) => None,
            KeyBinding::Vial(code) => Some((layer, code)),
            _ => None,
        })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Inherit,
    Block,
    Media,
    Lighting,
    Other,
}

impl From<u16> for Role {
    fn from(code: u16) -> Self {
        match code {
            0 => Self::Block,
            1 => Self::Inherit,
            0x00a5..=0x00c2 => Self::Media,
            0x7820..=0x7834 => Self::Lighting,
            _ => Self::Other,
        }
    }
}

/// A bounded copy of the current non-base bindings for one frame. It can
/// cross the HID worker boundary without sharing a mutable project or GUI.
pub(crate) struct LayerHints {
    roles: [[Role; LED_COUNT]; 5],
    brightness: u8,
}

impl LayerHints {
    pub(crate) fn from_layout(layout: &KeyboardLayout, brightness: u8) -> Option<Self> {
        if (
            layout.rows,
            layout.cols,
            layout.keys.len(),
            layout.layers.len(),
        ) != (16, 8, 83, 6)
            || layout.layers.iter().any(|layer| layer.len() != 83)
        {
            return None;
        }
        let mut roles = [[Role::Inherit; LED_COUNT]; 5];
        let mut seen = [0u8; 16];
        for (index, key) in layout.keys.iter().enumerate() {
            if key.row >= 16 || key.col >= 8 {
                return None;
            }
            let row = &mut seen[usize::from(key.row)];
            let bit = 1 << key.col;
            if *row & bit != 0 {
                return None;
            }
            *row |= bit;
            // The encoder press has a keymap entry but no LED.
            let slot = slot_for_matrix(key.row, key.col);
            for (layer, bindings) in layout.layers.iter().enumerate() {
                let KeyBinding::Vial(code) = bindings[index] else {
                    return None;
                };
                if let (Some(slot), Some(upper)) = (slot, layer.checked_sub(1)) {
                    roles[upper][slot] = Role::from(code);
                }
            }
        }
        if seen != crate::ak820::MATRIX_MASK {
            return None;
        }
        Some(Self {
            roles,
            brightness: brightness.min(RGB_MAX_BRIGHTNESS),
        })
    }

    /// The firmware reports the OR of runtime and default states. Bit zero
    /// may be absent. Any explicit upper-layer assignment wins over the base.
    pub(crate) fn overlay(&self, mask: u8, mut frame: Frame) -> Option<Frame> {
        if mask & !0x3f != 0 || crate::ak820_rgb::validate_frame(&frame).is_err() {
            return None;
        }
        if mask & 0x3e == 0 {
            return Some(frame);
        }
        let cap = self.brightness;
        for (slot, rgb) in frame.iter_mut().enumerate() {
            let role = (0..5)
                .rev()
                .filter(|&layer| mask & (2 << layer) != 0)
                .map(|layer| self.roles[layer][slot])
                .find(|&role| role != Role::Inherit)
                .unwrap_or(Role::Inherit);
            *rgb = match role {
                Role::Inherit => rgb.map(|channel| (channel / 8).min(cap)),
                Role::Block => [0; 3],
                Role::Media => [0, cap, cap],
                Role::Lighting => [cap, 0, cap],
                Role::Other => [cap; 3],
            };
        }
        Some(frame)
    }
}

pub(crate) fn overlay(
    layout: &KeyboardLayout,
    mask: u8,
    frame: Frame,
    brightness: u8,
) -> Option<Frame> {
    LayerHints::from_layout(layout, brightness)?.overlay(mask, frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> KeyboardLayout {
        let json = serde_json::from_slice(include_bytes!("../assets/ak820/layout.json")).unwrap();
        let mut layout = KeyboardLayout::from_vial_json(&json).unwrap();
        layout.layers = vec![vec![KeyBinding::Vial(1); layout.keys.len()]; 6];
        layout
    }

    fn key_for_slot(layout: &KeyboardLayout, slot: usize) -> usize {
        layout
            .keys
            .iter()
            .position(|key| slot_for_matrix(key.row, key.col) == Some(slot))
            .unwrap()
    }

    #[test]
    fn factory_layout_exposes_eleven_media_and_nine_rgb_controls() {
        let mut l = layout();
        for (key_index, key) in l.keys.iter().enumerate() {
            let slot = 8 * usize::from(key.row) + usize::from(key.col);
            for (layer, factory) in crate::ak820_current::default_layers().iter().enumerate() {
                l.layers[layer][key_index] = KeyBinding::Vial(factory[slot]);
            }
        }
        let result = overlay(&l, 3, [[40; 3]; LED_COUNT], 100).unwrap();
        assert_eq!(result.iter().filter(|&&c| c == [0, 100, 100]).count(), 11);
        assert_eq!(result.iter().filter(|&&c| c == [100, 0, 100]).count(), 9);
        assert_eq!(result.iter().filter(|&&c| c == [5; 3]).count(), 62);
    }

    #[test]
    fn transparent_overlap_blocked_and_edited_keys() {
        let mut l = layout();
        let a = key_for_slot(&l, 0);
        let b = key_for_slot(&l, 1);
        let c = key_for_slot(&l, 2);
        l.layers[1][a] = KeyBinding::Vial(0x00a5);
        l.layers[2][a] = KeyBinding::Vial(1);
        l.layers[2][b] = KeyBinding::Vial(0);
        l.layers[1][b] = KeyBinding::Vial(0x7820);
        l.layers[2][c] = KeyBinding::Vial(0x7834);
        assert_eq!(action_at(&l, 0b111, a), Some((1, 0x00a5)));
        assert_eq!(action_at(&l, 0b111, b), Some((2, 0)));
        assert_eq!(action_at(&l, 0b111, c), Some((2, 0x7834)));
        assert_eq!(action_at(&l, 0b111, 83), None);
        let result = overlay(&l, 0b110, [[80, 40, 16]; LED_COUNT], 100).unwrap();
        assert_eq!(result[0], [0, 100, 100]);
        assert_eq!(result[1], [0, 0, 0]);
        assert_eq!(result[2], [100, 0, 100]);
        assert_eq!(result[3], [10, 5, 2]);
        l.layers[2][a] = KeyBinding::Vial(4);
        assert_eq!(
            overlay(&l, 0b110, [[0; 3]; LED_COUNT], 255).unwrap()[0],
            [160; 3]
        );
        assert_eq!(
            overlay(&l, 0b110, [[80; 3]; LED_COUNT], 0).unwrap(),
            [[0; 3]; LED_COUNT]
        );
    }

    #[test]
    fn all_masks_match_the_highest_nontransparent_assignment_including_remaps() {
        let mut l = layout();
        let k = key_for_slot(&l, 7);
        let mut codes = [4, 0xa5, 1, 0, 0x7820, 0x04];
        for pass in 0..2 {
            if pass == 1 {
                codes[5] = 1;
            }
            for (bindings, code) in l.layers.iter_mut().zip(codes) {
                bindings[k] = KeyBinding::Vial(code);
            }
            let hints = LayerHints::from_layout(&l, 75).unwrap();
            for mask in 0..64 {
                let expected = match action_at(&l, mask & !1, k) {
                    _ if mask < 2 => [40, 16, 8],
                    None => [5, 2, 1],
                    Some((_, 0)) => [0; 3],
                    Some((_, 0xa5)) => [0, 75, 75],
                    Some((_, 0x7820)) => [75, 0, 75],
                    Some(_) => [75; 3],
                };
                assert_eq!(
                    hints.overlay(mask, [[40, 16, 8]; LED_COUNT]).unwrap()[7],
                    expected
                );
            }
        }
    }

    #[test]
    fn rejects_bad_input_and_preserves_base_only_frame() {
        let mut l = layout();
        let frame = [[160, 10, 5]; LED_COUNT];
        assert_eq!(overlay(&l, 0, frame, 0), Some(frame));
        assert_eq!(overlay(&l, 1, frame, 0), Some(frame));
        assert!(overlay(&l, 0x40, frame, 160).is_none());
        assert!(overlay(&l, 2, [[161; 3]; LED_COUNT], 160).is_none());
        l.layers[1].pop();
        assert!(overlay(&l, 2, frame, 160).is_none());
        let mut l = layout();
        l.keys[0].row = 16;
        assert!(overlay(&l, 2, frame, 160).is_none());
        let mut l = layout();
        l.keys[0] = l.keys[1].clone();
        assert!(overlay(&l, 2, frame, 160).is_none());
    }
}
