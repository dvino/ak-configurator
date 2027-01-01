//! Offline candidate action contract. This module grants no device permissions.
//! It describes source models, not a released or identified firmware image.

/// Physical key usages only. Zero is handled separately as an empty slot.
pub(crate) fn combo_member(code: u16) -> bool {
    matches!(code, 4..=0xc2 | 0xcd..=0xdf)
}

pub(crate) fn override_output(code: u16) -> bool {
    let lo = code & 255;
    code == 0
        || (code < 0x2000
            && (matches!(lo, 4..=0xa4)
                || (lo == 0 && code >> 8 != 16)
                || (matches!(lo, 0xe0..=0xe7) && code >> 8 != 16)))
}

pub(crate) fn generated_output(code: u16) -> bool {
    let lo = code & 255;
    // Generated output admits modifier usages with prefix 0x10, unlike overrides.
    override_output(code)
        || (code < 0x2000 && matches!(lo, 0xe0..=0xe7))
        || (code < 0x2000 && code >> 8 != 16 && matches!(lo, 0xa5..=0xc2 | 0xcd..=0xdf))
        || matches!(code, 0x5000..=0x50bf | 0x7000..=0x7010 | 0x7014..=0x701d | 0x7700..=0x770f | 0x7820..=0x782d | 0x7c10..=0x7c15 | 0x7c53..=0x7c57 | 0x7c5a..=0x7c5f | 0x7c70..=0x7c73 | 0x7c79..=0x7c7b)
        || ((0x5200..=0x527f).contains(&code) && code & 31 < 6)
}

pub(crate) fn alt_code(code: u16) -> bool {
    let lo = code & 255;
    code == 0
        || (code < 0x5000 && (4..=0xa4).contains(&lo))
        || (code < 0x2000 && code >> 8 != 16 && matches!(lo, 0xa5..=0xc2 | 0xcd..=0xdf))
}

#[cfg(test)]
pub(crate) mod model {
    use super::*;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Source {
        Matrix,
        Encoder,
        Macro,
        MacroTap,
        MacroDown,
        MacroUp,
    }

    /// Candidate full-module assignment policy, before exact image admission.
    pub(crate) fn supports_keycode(code: u16, source: Source) -> bool {
        if matches!(code, 0x7c10..=0x7c15 | 0x7c53..=0x7c57 | 0x7c70..=0x7c72) {
            return matches!(source, Source::Matrix | Source::Encoder);
        }
        let lo = code & 255;
        let macro_lt = (0x40..=0x45).contains(&(code >> 8)) && (0xf0..=0xff).contains(&lo);
        if macro_lt && source != Source::Matrix {
            return false;
        }
        let basic = |v| matches!(v, 0 | 1 | 4..=0xc2 | 0xcd..=0xdf | 0xe0..=0xe7);
        let allowed = matches!(code, 0x7000..=0x701d | 0x7c7b | 0x52e0..=0x52e5 | 0x5280..=0x5285 | 0x7c5a..=0x7c5c | 0x7c50..=0x7c52 | 0x7e00..=0x7e02 | 0x7c18..=0x7c1e | 0x7c16 | 0x7c58 | 0x7c5d..=0x7c5f | 0x5700..=0x5707)
            || if code < 0x4000 {
                basic(lo)
            } else if code < 0x5000 {
                macro_lt || ((code >> 8) & 15 < 6 && basic(lo))
            } else if code < 0x5200 {
                (code - 0x5000) >> 5 < 6
            } else if matches!(code & 0xffe0, 0x5200 | 0x5220 | 0x5240 | 0x5260 | 0x52c0) {
                code & 31 < 6
            } else {
                matches!(code, 0x52a0..=0x52bf | 0x7700..=0x770f | 0x7820..=0x782d | 0x7c00..=0x7c03 | 0x7c73 | 0x7c77..=0x7c7a)
            };
        if !allowed {
            return false;
        }
        if source != Source::Matrix
            && matches!(code, 0x7c58 | 0x7c50..=0x7c52 | 0x7e00..=0x7e02)
        {
            return false;
        }
        let is_macro = !matches!(source, Source::Matrix | Source::Encoder);
        if (0x5700..=0x5707).contains(&code) && is_macro {
            return false;
        }
        if is_macro
            && (matches!(code, 0x7c7b | 0x7c5a..=0x7c5c | 0x5280..=0x5285 | 0x52c0..=0x52c5 | 0x52e0..=0x52e5 | 0x7c18..=0x7c1e)
                || ((0x7c5d..=0x7c5f).contains(&code) && source != Source::MacroTap))
        {
            return false;
        }
        true
    }

    pub(crate) fn override_trigger(code: u16) -> bool {
        code == 0 || (4..=0xa4).contains(&code)
    }
    pub(crate) fn combo(inputs: [u16; 4], output: u16) -> bool {
        inputs
            .iter()
            .enumerate()
            .all(|(i, &v)| v == 0 || (combo_member(v) && !inputs[..i].contains(&v)))
            && generated_output(output)
    }
    pub(crate) fn tap_dance(row: [u16; 5]) -> bool {
        row[..4].iter().all(|&c| generated_output(c)) && row[4] <= 32767
    }
    pub(crate) fn key_override(row: &[u8; 10]) -> bool {
        override_trigger(u16::from_le_bytes([row[0], row[1]]))
            && override_output(u16::from_le_bytes([row[2], row[3]]))
            && row[9] & 0x40 == 0
    }
    pub(crate) fn alt_repeat(row: &[u8; 6]) -> bool {
        alt_code(u16::from_le_bytes([row[0], row[1]]))
            && alt_code(u16::from_le_bytes([row[2], row[3]]))
            && row[5] & 0xf0 == 0
    }

    #[test]
    fn candidate_boundaries() {
        for code in 0x7011..=0x7013 {
            assert!(supports_keycode(code, Source::Matrix));
            assert!(!generated_output(code));
        }
        assert!(combo([0xa5, 0xc2, 0xcd, 0xdf], 4));
        assert!(combo([0, 0, 0xcd, 0], 0));
        assert!(!combo([0xcd, 0, 0, 0xcd], 4));
        for key in [1, 3, 0xc3, 0xcc, 0xe0, 0x1a5, 0x1cd, 0x5221] {
            assert!(!combo([4, key, 0, 0], 5));
        }
        for code in [0x7c10, 0x7c12, 0x7c13, 0x7c14, 0x7c15, 0x7c5a, 0x7c5b, 0x7c5c, 0x7c7b, 0x7c53, 0x7c57, 0x7c70, 0x7c72] {
            assert!(supports_keycode(code, Source::Encoder));
            assert!(supports_keycode(code, Source::Matrix));
            for source in [
                Source::Macro,
                Source::MacroTap,
                Source::MacroDown,
                Source::MacroUp,
            ] {
                assert!(!supports_keycode(code, source));
            }
            assert!(combo([4, 5, 0, 0], code));
            assert!(tap_dance([code, 0, 0, 0, 200]));
        }
        assert!(key_override(&[4, 0, 0, 1, 63, 0, 1, 0, 0, 7]));
        assert!(!key_override(&[4, 0, 0xcd, 1, 63, 0, 1, 0, 0, 7]));
        assert!(alt_repeat(&[0xa5, 0, 0xcd, 1, 0, 0]));
        assert!(!alt_repeat(&[0xa5, 0, 0xcd, 16, 0, 0]));
    }
}
