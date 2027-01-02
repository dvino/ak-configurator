//! Local-only visualization of the edited AK820 keymap's active layers.

use crate::ak820_rgb::{slot_for_matrix, LED_COUNT, RGB_MAX_BRIGHTNESS};
use crate::ak820_rgb_scheduler::Frame;
use crate::keyboard::{KeyBinding, KeyboardLayout};

/// Resolve one position from the highest active layer down. KC_NO is
/// an explicit assignment, while KC_TRNS inherits from the next layer.
pub(super) fn action_at(layout: &KeyboardLayout, mask: u8, key: usize) -> Option<(usize, u16)> {
    (0..6)
        .rev()
        .filter(|layer| mask & (1 << layer) != 0)
        .find_map(|layer| match *layout.layers.get(layer)?.get(key)? {
            KeyBinding::Vial(1) => None,
            KeyBinding::Vial(code) => Some((layer, code)),
            _ => None,
        })
}

/// The mask is the effective OR of active and default layer states.
/// Missing or malformed AK820 layout data cannot produce a partial preview.
pub(super) fn overlay(
    layout: &KeyboardLayout,
    mask: u8,
    mut frame: Frame,
    brightness: u8,
) -> Option<Frame> {
    if mask & !0x3f != 0
        || (
            layout.rows,
            layout.cols,
            layout.keys.len(),
            layout.layers.len(),
        ) != (16, 8, 83, 6)
        || layout.layers.iter().any(|layer| layer.len() != 83)
        || frame.iter().flatten().any(|&v| v > RGB_MAX_BRIGHTNESS)
    {
        return None;
    }

    let mut seen = [false; 128];
    let mut slots = [None; LED_COUNT];
    for (index, key) in layout.keys.iter().enumerate() {
        if key.row >= 16
            || key.col >= 8
            || crate::ak820::MATRIX_MASK[key.row as usize] & (1 << key.col) == 0
        {
            return None;
        }
        let matrix = usize::from(key.row) * 8 + usize::from(key.col);
        if std::mem::replace(&mut seen[matrix], true) {
            return None;
        }
        if let Some(slot) = slot_for_matrix(key.row, key.col) {
            slots[slot] = Some(index);
        }
    }
    if slots.iter().any(Option::is_none) {
        return None;
    }
    // Reject non-Vial data instead of silently converting an unrelated binding.
    if layout
        .layers
        .iter()
        .flatten()
        .any(|b| !matches!(b, KeyBinding::Vial(_)))
    {
        return None;
    }
    if mask & 0x3e == 0 {
        return Some(frame);
    }
    let cap = brightness.min(RGB_MAX_BRIGHTNESS);
    for (slot, key_index) in slots.into_iter().enumerate() {
        let key_index = key_index?;
        let action = action_at(layout, mask & !1, key_index).map(|(_, code)| code);
        frame[slot] = match action {
            None => frame[slot].map(|channel| (channel / 8).min(cap)),
            Some(0) => [0; 3],
            Some(0x00a5..=0x00c2) => [0, cap, cap],
            Some(0x7820..=0x7834) => [cap, 0, cap],
            Some(_) => [cap; 3],
        };
    }
    Some(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> KeyboardLayout {
        let json =
            serde_json::from_slice(include_bytes!("../../assets/ak820/layout.json")).unwrap();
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
