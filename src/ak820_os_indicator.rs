//! FD02 leases are volatile. A v1 SET replaces the entire v2 lease and
//! returns Caps Word to its local selector. Neither version changes the saved FD16 selector.
use serde::{Deserialize, Serialize};

pub(crate) const REFRESH_MS: u64 = 1000;
/// Host layout is sampled frequently; the firmware lease is still renewed at REFRESH_MS.
pub(crate) const SAMPLE_INTERVAL_MS: u64 = 100;

pub(crate) fn should_send(lease: Lease, previous: Option<Lease>, refresh_due: bool) -> bool {
    let previous = previous.unwrap_or_default();
    if lease.is_clear() {
        return !previous.is_clear();
    }
    lease != previous || refresh_due
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub(crate) enum Mode {
    #[default]
    Normal,
    Off,
    On,
    Breathing,
}

impl Mode {
    pub(crate) fn wire(self) -> u8 {
        self as u8
    }
}

/// No language field means v1. A local language in v2 explicitly removes
/// the override when an input source becomes unknown or unsupported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Language {
    Local = 0,
    English = 4,
    Russian = 8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Lease {
    led: Mode,
    language: Option<Language>,
}

impl From<Mode> for Lease {
    fn from(led: Mode) -> Self {
        Self {
            led,
            language: None,
        }
    }
}

impl Lease {
    pub(crate) const CLEAR: Self = Self {
        led: Mode::Normal,
        language: None,
    };

    pub(crate) fn is_clear(self) -> bool {
        self.value() == 0
    }

    pub(crate) fn release(self) -> Self {
        Self {
            led: Mode::Normal,
            language: self.language.map(|_| Language::Local),
        }
    }

    pub(crate) fn tagged(self) -> bool {
        self.language.is_some()
    }

    fn version(self) -> u8 {
        if self.tagged() {
            2
        } else {
            1
        }
    }

    fn value(self) -> u8 {
        self.led.wire() | self.language.map_or(0, |lang| lang as u8)
    }
}

/// Stored only in application preferences. Missing/unknown layouts release
/// the override; several detected layouts may intentionally share one mode.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Settings {
    pub(crate) enabled: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) sync_caps_word: bool,
    pub(crate) layouts: std::collections::BTreeMap<String, Mode>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            sync_caps_word: false,
            layouts: [("en".into(), Mode::Off), ("ru".into(), Mode::On)]
                .into_iter()
                .collect(),
        }
    }
}

impl Settings {
    pub(crate) fn active(&self) -> bool {
        self.enabled || (crate::ak820_current::CAPS_WORD_SYNC && self.sync_caps_word)
    }

    pub(crate) fn lease(&self, layout: Option<&str>) -> Option<Lease> {
        self.lease_for(layout, crate::ak820_current::CAPS_WORD_SYNC)
    }

    fn lease_for(&self, layout: Option<&str>, supported: bool) -> Option<Lease> {
        if !self.sync_caps_word || !supported {
            return self.mode(layout).map(Lease::from);
        }
        let language = match layout {
            Some("en") => Language::English,
            Some("ru") => Language::Russian,
            _ => Language::Local,
        };
        Some(Lease {
            led: self.mode(layout).unwrap_or_default(),
            language: Some(language),
        })
    }

    #[cfg(test)]
    pub(crate) fn test_lease(&self, layout: Option<&str>) -> Lease {
        self.lease_for(layout, true).unwrap()
    }

    pub(crate) fn mode(&self, layout: Option<&str>) -> Option<Mode> {
        if !self.enabled {
            return Some(Mode::Normal);
        }
        match layout {
            Some(key @ ("en" | "ru")) => self.layouts.get(key).copied(),
            _ => None,
        }
    }
}

pub(crate) fn request(lease: Lease) -> [u8; 32] {
    let mut p = [0; 32];
    p[..5].copy_from_slice(&[0xfd, 2, lease.version(), 1, lease.value()]);
    if lease.tagged() {
        p[5] = 0xa8;
    }
    p
}

pub(crate) fn validate_reply(lease: Lease, reply: &[u8; 32]) -> Result<(), &'static str> {
    if reply[..10]
        != [
            0xfd,
            2,
            lease.version(),
            0,
            lease.value(),
            0xa8,
            0xb8,
            0x0b,
            0,
            0x10,
        ]
        || reply[10..].iter().any(|b| *b != 0)
    {
        return Err("AK820 input language reply differs from the requested FD02 lease");
    }
    Ok(())
}

/// Single outstanding exchange. Failure latches until a new verified session;
/// pausing drops the lease locally and never queues a stale refresh.
#[derive(Default)]
pub(crate) struct Scheduler {
    session: Option<u64>,
    last: Option<(u64, Lease)>,
    failed: bool,
}

impl Scheduler {
    pub(crate) fn failed(&self) -> bool {
        self.failed
    }

    pub(crate) fn bind(&mut self, generation: u64) {
        if self.session != Some(generation) {
            *self = Self {
                session: Some(generation),
                ..Self::default()
            };
        }
    }
    pub(crate) fn pause(&mut self) {
        self.last = None;
    }
    pub(crate) fn due(&self, now: u64, lease: Lease) -> bool {
        let refresh_due = self
            .last
            .is_some_and(|(at, _)| now.saturating_sub(at) >= REFRESH_MS);
        !self.failed && should_send(lease, self.last.map(|(_, previous)| previous), refresh_due)
    }
    pub(crate) fn completed(&mut self, now: u64, mode: Lease, success: bool) {
        self.failed |= !success;
        if success {
            self.last = Some((now, mode));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_wire_contract_rejects_every_changed_reply_byte() {
        for mode in [Mode::Normal, Mode::Off, Mode::On, Mode::Breathing] {
            let p = request(mode.into());
            assert_eq!(&p[..5], &[0xfd, 2, 1, 1, mode.wire()]);
            assert!(p[5..].iter().all(|b| *b == 0));
            let mut reply = [0; 32];
            reply[..10].copy_from_slice(&[0xfd, 2, 1, 0, mode.wire(), 0xa8, 0xb8, 0x0b, 0, 0x10]);
            assert!(validate_reply(mode.into(), &reply).is_ok());
            for i in 0..32 {
                let mut bad = reply;
                bad[i] ^= 1;
                assert!(validate_reply(mode.into(), &bad).is_err());
            }
        }
    }
    #[test]
    fn v2_lease_is_tagged_and_checks_every_reply_byte_for_all_modes_and_languages() {
        let mut settings = Settings {
            enabled: true,
            sync_caps_word: true,
            ..Default::default()
        };
        for led in [Mode::Normal, Mode::Off, Mode::On, Mode::Breathing] {
            for (input, language) in [("en", 4), ("ru", 8)] {
                settings.layouts.insert(input.into(), led);
                let current = settings.test_lease(Some(input));
                for (lease, value) in [(current, language | led.wire()), (current.release(), 0)] {
                    let mut expected = [0u8; 32];
                    expected[..6].copy_from_slice(&[0xfd, 2, 2, 1, value, 0xa8]);
                    assert_eq!(request(lease), expected);
                    let mut reply = [0u8; 32];
                    reply[..10].copy_from_slice(&[0xfd, 2, 2, 0, value, 0xa8, 0xb8, 0x0b, 0, 0x10]);
                    assert!(validate_reply(lease, &reply).is_ok());
                    for i in 0..32 {
                        let mut wrong = reply;
                        wrong[i] ^= 1;
                        assert!(validate_reply(lease, &wrong).is_err());
                    }
                }
            }
        }
    }

    #[test]
    fn sync_needs_opt_in_and_the_matching_image_and_does_not_depend_on_leds() {
        let mut settings: Settings =
            serde_json::from_str(r#"{"enabled":false,"layouts":{}}"#).unwrap();
        assert!(!settings.active());
        assert!(!settings.sync_caps_word);
        assert!(serde_json::to_value(&settings)
            .unwrap()
            .get("sync_caps_word")
            .is_none());
        assert_eq!(settings.lease_for(Some("ru"), true), Some(Lease::CLEAR));
        settings.sync_caps_word = true;
        assert_eq!(settings.active(), crate::ak820_current::CAPS_WORD_SYNC);
        assert_eq!(settings.lease_for(Some("en"), false), Some(Lease::CLEAR));
        let en = settings.test_lease(Some("en"));
        let ru = settings.test_lease(Some("ru"));
        assert_eq!((en.value(), ru.value()), (4, 8));
        assert_eq!(settings.test_lease(Some("fr")), en.release());
        assert_eq!(settings.test_lease(None), en.release());
        assert!(should_send(en.release(), Some(ru), false));
        assert!(!should_send(en.release(), None, true));
        assert!(!should_send(Lease::CLEAR, Some(ru.release()), true));

        settings.enabled = true;
        assert_eq!(settings.test_lease(Some("ru")), ru);
        for key in ["en", "ru"] {
            settings.layouts.insert(key.into(), Mode::Off);
        }
        let en = settings.test_lease(Some("en"));
        let ru = settings.test_lease(Some("ru"));
        assert_eq!((en.value(), ru.value()), (5, 9));
        let mut scheduler = Scheduler::default();
        scheduler.bind(1);
        scheduler.completed(10, en, true);
        assert!(!scheduler.due(11, en));
        assert!(scheduler.due(11, ru));
        assert!(scheduler.due(1010, en));
        let legacy = settings.lease_for(Some("en"), false).unwrap();
        assert_eq!(legacy, Lease::from(Mode::Off));
        assert!(scheduler.due(11, legacy));
        scheduler.completed(11, legacy, true);
        assert!(scheduler.due(12, en));
        scheduler.completed(12, ru, false);
        assert!(!scheduler.due(2000, en));
        scheduler.bind(2);
        assert!(scheduler.due(2000, en));
    }

    #[test]
    fn heartbeat_stops_on_failure_until_new_identity_generation() {
        let mut s = Scheduler::default();
        s.bind(1);
        assert!(!s.due(0, Mode::Normal.into()));
        assert!(s.due(0, Mode::Off.into()));
        s.completed(0, Mode::Off.into(), true);
        assert!(!s.due(999, Mode::Off.into()));
        assert!(s.due(1000, Mode::Off.into()));
        assert!(s.due(1, Mode::Normal.into()));
        s.completed(1, Mode::Normal.into(), false);
        s.pause();
        s.bind(1);
        assert!(!s.due(10000, Mode::On.into()));
        s.bind(2);
        assert!(s.due(10000, Mode::On.into()));
    }
    #[test]
    fn layout_transition_is_sampled_promptly_without_extra_same_mode_writes() {
        const {
            assert!(SAMPLE_INTERVAL_MS <= 100);
            assert!(SAMPLE_INTERVAL_MS * 2 < 2_000);
        }
        assert!(should_send(Mode::Off.into(), Some(Mode::On.into()), false));
        assert!(should_send(Mode::On.into(), Some(Mode::Off.into()), false));
        assert!(!should_send(
            Mode::Off.into(),
            Some(Mode::Off.into()),
            false
        ));
        assert!(should_send(Mode::Off.into(), Some(Mode::Off.into()), true));
        assert!(!should_send(
            Mode::Normal.into(),
            Some(Mode::Normal.into()),
            true
        ));

        let mut scheduler = Scheduler::default();
        scheduler.bind(9);
        scheduler.completed(0, Mode::Off.into(), true);
        assert!(!scheduler.due(SAMPLE_INTERVAL_MS, Mode::Off.into()));
        assert!(scheduler.due(REFRESH_MS, Mode::Off.into()));
    }
    #[test]
    fn defaults_are_opt_in_and_explicit_empty_mapping_survives_reload() {
        let fresh: Settings = serde_json::from_str("{}").unwrap();
        assert!(!fresh.enabled);
        assert_eq!(fresh.layouts.get("en"), Some(&Mode::Off));
        assert_eq!(fresh.layouts.get("ru"), Some(&Mode::On));
        let saved: Settings = serde_json::from_str(r#"{"enabled":true,"layouts":{}}"#).unwrap();
        assert_eq!(saved.mode(Some("en")), None);
        assert_eq!(saved.mode(Some("ru")), None);
    }
    #[test]
    fn unknown_disabled_and_shared_layouts_have_explicit_policy() {
        let mut s = Settings::default();
        s.layouts.insert("en".into(), Mode::Off);
        s.layouts.insert("ru".into(), Mode::Off);
        assert_eq!(s.mode(Some("en")), Some(Mode::Normal));
        s.enabled = true;
        assert_eq!(s.mode(Some("ru")), Some(Mode::Off));
        s.layouts.insert("fr".into(), Mode::On);
        assert_eq!(s.mode(Some("fr")), None);
        assert_eq!(s.mode(None), None);
        s.layouts.remove("ru");
        assert_eq!(s.mode(Some("ru")), None);
        s.layouts.insert("ru".into(), Mode::Normal);
        assert_eq!(s.mode(Some("ru")), Some(Mode::Normal));
        let round: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(round.mode(Some("en")), Some(Mode::Off));
        assert_eq!(round.layouts.get("fr"), Some(&Mode::On));
    }
}
