//! Application lighting changes only the frame being composed. It never switches
//! the active keymap or starts a device, process, capture or server.
use crate::ak820_rgb::{Rgb, SLOT_MAP};
use crate::ak820_rgb_compositor::{Axis, Effect, Layer, Scene};
use crate::ak820_rgb_scheduler::Frame;
use crate::application_layouts::{application_identity_match_score, DetectedApplication};
use serde::{Deserialize, Serialize};

pub(crate) const MAX_RULES: usize = 16;
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub(crate) enum Look {
    Game,
    Aurora,
    Sunset,
    Tide,
    Rain,
}

impl Look {
    pub(crate) const ALL: [Self; 5] = [
        Self::Game,
        Self::Aurora,
        Self::Sunset,
        Self::Tide,
        Self::Rain,
    ];
    pub(crate) fn label(self, ru: bool) -> &'static str {
        match (self, ru) {
            (Self::Game, true) => "Игра · WASD",
            (Self::Game, false) => "Game · WASD",
            (Self::Aurora, true) => "Сияние",
            (Self::Aurora, false) => "Aurora",
            (Self::Sunset, true) => "Закат",
            (Self::Sunset, false) => "Sunset",
            (Self::Tide, true) => "Прилив",
            (Self::Tide, false) => "Tide",
            (Self::Rain, true) => "Дождь",
            (Self::Rain, false) => "Rain",
        }
    }

    pub(crate) fn scene(self) -> Scene {
        let (effect, a, b, period_ms, axis) = match self {
            Self::Aurora => (
                Effect::Wave,
                [12, 228, 190],
                [140, 77, 248],
                7000,
                Axis::Horizontal,
            ),
            Self::Sunset => (
                Effect::Gradient,
                [255, 134, 40],
                [159, 34, 152],
                5000,
                Axis::Horizontal,
            ),
            Self::Tide => (
                Effect::Wave,
                [0, 42, 110],
                [47, 203, 255],
                5100,
                Axis::Vertical,
            ),
            Self::Rain => (
                Effect::Rain,
                [31, 255, 170],
                [13, 20, 45],
                1900,
                Axis::Vertical,
            ),
            Self::Game => (
                Effect::Gradient,
                [19, 26, 56],
                [51, 22, 82],
                5000,
                Axis::Horizontal,
            ),
        };
        let mut scene = Scene::default();
        scene.layers.push(Layer {
            name: self.label(false).into(),
            effect,
            color: Rgb(a),
            color2: Rgb(b),
            period_ms,
            axis,
            ..Default::default()
        });
        if self == Self::Game {
            for (name, keys, color) in [
                ("WASD", &[26, 4, 22, 7][..], [20, 255, 194]),
                ("Arrows", &[0x4f, 0x50, 0x51, 0x52][..], [95, 187, 255]),
                (
                    "Modifiers",
                    &[0xe0, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7][..],
                    [255, 141, 54],
                ),
                ("Space", &[0x2c][..], [145, 109, 245]),
            ] {
                let mask = SLOT_MAP
                    .iter()
                    .enumerate()
                    .filter(|(_, slot)| keys.contains(&base_keycodes()[usize::from(**slot)]))
                    .map(|(index, _)| index)
                    .collect();
                scene.layers.push(Layer {
                    name: name.into(),
                    mask,
                    color: Rgb(color),
                    ..Default::default()
                });
            }
        }
        scene
    }

    pub(crate) fn with_limits(self, current: &Scene) -> Scene {
        let mut scene = self.scene();
        scene.base.brightness = current.base.brightness;
        scene.quiet_hours = current.quiet_hours.clone();
        scene
    }
}

/// Physical locations stay the same if a layer changes while playing.
pub(crate) fn base_keycodes() -> &'static [u16] {
    &crate::ak820_current::default_layers()[0]
}

/// The window title is never part of a rule, including for saved rules.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Target {
    pub(crate) executable: String,
    pub(crate) label: String,
    identities: Vec<String>,
}
fn text_ok(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= 512 && !text.chars().any(char::is_control)
}
impl Target {
    pub(crate) fn from_app(app: &DetectedApplication) -> Option<Self> {
        let executable = app.executable.trim();
        if !text_ok(executable) {
            return None;
        }
        let name = app.name().trim();
        let mut target = Self {
            executable: executable.into(),
            label: if text_ok(name) { name } else { executable }.into(),
            identities: app
                .identities
                .iter()
                .filter(|s| text_ok(s))
                .take(16)
                .cloned()
                .collect(),
        };
        // An empty identity list denotes an explicitly typed process rule.
        // Discovery without an app ID must remain limited to unclassified
        // windows even if a named app later uses the same executable.
        if cfg!(target_os = "linux") && executable.starts_with('/') && target.identities.is_empty()
        {
            if target.short_name().is_empty() {
                return None;
            }
            target.identities.push(target.short_name().to_owned());
        }
        Some(target)
    }

    pub(crate) fn short_name(&self) -> &str {
        self.executable.rsplit(['/', '\\']).next().unwrap_or("")
    }

    /// Disambiguate shared runtimes without exposing paths, process IDs,
    /// window titles or arbitrary display text in an MCP discovery reply.
    pub(crate) fn choice_name(&self) -> String {
        let short = self.short_name();
        if !cfg!(target_os = "linux") || !self.executable.starts_with('/') {
            return short.to_owned();
        }
        let mut ids = self
            .identities
            .iter()
            .map(String::as_str)
            .filter(|id| {
                !id.eq_ignore_ascii_case(short)
                    && id.len() <= 128
                    && id.chars().any(char::is_alphabetic)
                    && id
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'))
            })
            .collect::<Vec<_>>();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() || ids.len() > 2 {
            short.to_owned()
        } else {
            format!("{short} · {}", ids.join(", "))
        }
    }

    pub(crate) fn display_label(&self) -> String {
        let name = self.choice_name();
        if name == self.short_name() {
            self.label.clone()
        } else {
            name
        }
    }

    /// Keep separate identities through discovery. Hide choices that
    /// genuinely cannot be distinguished by the user or during playback.
    pub(crate) fn choices(apps: &[DetectedApplication]) -> Vec<Self> {
        let mut targets = Vec::new();
        for target in apps.iter().filter_map(Self::from_app) {
            if !targets.contains(&target) {
                targets.push(target);
            }
        }
        let names = targets.iter().map(Self::choice_name).collect::<Vec<_>>();
        let mut unique = Vec::new();
        for (i, target) in targets.iter().enumerate() {
            if !target.short_name().is_empty()
                && !targets.iter().enumerate().any(|(j, other)| {
                    i != j && (target.same(other) || names[i].eq_ignore_ascii_case(&names[j]))
                })
            {
                unique.push(target.clone());
            }
        }
        unique
    }

    pub(crate) fn named(executable: &str) -> Result<Self, &'static str> {
        let text = executable.trim();
        if !text_ok(text) {
            return Err("invalid application name");
        }
        Ok(Self {
            executable: text.into(),
            label: text.into(),
            identities: vec![],
        })
    }

    fn ids(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.executable.as_str()).chain(self.identities.iter().map(String::as_str))
    }
    fn valid(&self) -> bool {
        self.identities.len() <= 16 && text_ok(&self.label) && self.ids().all(text_ok)
    }
    pub(crate) fn same(&self, other: &Target) -> bool {
        self == other
            || self.match_score(&other.executable, &other.identities) > 0
            || other.match_score(&self.executable, &self.identities) > 0
    }

    fn score(&self, app: &DetectedApplication) -> usize {
        self.match_score(&app.executable, &app.identities)
    }

    fn match_score(&self, executable: &str, identities: &[String]) -> usize {
        // A class-only fallback cannot prove the path of a discovered
        // executable. An explicitly typed name can still match an alias.
        if cfg!(target_os = "linux")
            && self.executable.starts_with('/')
            && !self.identities.is_empty()
            && !executable.starts_with('/')
        {
            return 0;
        }
        if cfg!(target_os = "linux")
            && self.executable.starts_with('/')
            && executable.starts_with('/')
        {
            if self.executable != executable {
                return 0;
            }
            // An Electron process can host different apps at different times.
            // Ignore the shared executable itself, but require every window ID
            // from a discovered target to agree before selecting its scene.
            let common = |id: &str| id == executable || id == self.short_name();
            let specific = |id: &&String| !common(id);
            if !self.identities.is_empty()
                && (!self
                    .identities
                    .iter()
                    .filter(specific)
                    .all(|id| identities.contains(id))
                    || !identities
                        .iter()
                        .filter(specific)
                        .all(|id| self.identities.contains(id)))
            {
                return 0;
            }
            return usize::MAX;
        }
        // ASCII launcher aliases can collapse unrelated names such as
        // "Игра 2" and "Редактор 2" into a single digit. Preserve the full
        // name for a manual binding, and prefer platform IDs when available.
        let basename = |text: &str| {
            let name = text
                .trim()
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or("")
                .to_lowercase();
            name.strip_suffix(".exe")
                .or_else(|| name.strip_suffix(".desktop"))
                .unwrap_or(&name)
                .to_owned()
        };
        if !self.executable.is_ascii() || !executable.is_ascii() {
            if !self.identities.is_empty() && !identities.is_empty() {
                let left = self
                    .identities
                    .iter()
                    .filter(|v| v.is_ascii())
                    .map(String::as_str);
                let right = identities
                    .iter()
                    .filter(|v| v.is_ascii())
                    .map(String::as_str);
                if left.clone().next().is_some() && right.clone().next().is_some() {
                    return application_identity_match_score(left, right);
                }
            }
            let name = basename(&self.executable);
            if name == basename(executable) {
                return name.len();
            }
            return 0;
        }
        application_identity_match_score(
            self.ids(),
            std::iter::once(executable).chain(identities.iter().map(String::as_str)),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Binding {
    pub(crate) target: Target,
    pub(crate) look: Option<Look>,
    /// A copy of the user's scene, independent of subsequent edits.
    custom: Option<String>,
}

impl Binding {
    pub(crate) fn scene(&self) -> Result<Scene, &'static str> {
        if !self.target.valid() {
            return Err("invalid application identity");
        }
        match (&self.look, &self.custom) {
            (Some(look), None) => Ok(look.scene()),
            (None, Some(text)) => Scene::decode_preset(text),
            _ => Err("choose a single application scene"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rules {
    pub(crate) entries: Vec<Binding>,
    pub(crate) desktop: Option<String>,
}

impl Rules {
    pub(crate) fn set_scene(&mut self, index: usize, scene: &Scene) -> Result<(), &'static str> {
        let encoded = scene.encode_preset()?;
        let binding = self
            .entries
            .get_mut(index)
            .ok_or("unknown application binding")?;
        binding.look = None;
        binding.custom = Some(encoded);
        Ok(())
    }
    pub(crate) fn desktop_scene(&self) -> Option<Scene> {
        Scene::decode_preset(self.desktop.as_deref()?).ok()
    }
    pub(crate) fn bind(
        &mut self,
        target: Target,
        look: Option<Look>,
        current: &Scene,
    ) -> Result<usize, &'static str> {
        let custom = if look.is_none() {
            Some(current.encode_preset()?)
        } else {
            None
        };
        let binding = Binding {
            target,
            look,
            custom,
        };
        binding.scene()?;
        let i = self
            .entries
            .iter()
            .position(|b| b.target.same(&binding.target))
            .unwrap_or(self.entries.len());
        if i >= MAX_RULES {
            return Err("at most 16 application scenes");
        }
        if i == self.entries.len() {
            self.entries.push(binding);
        } else {
            self.entries[i] = binding;
        }
        Ok(i)
    }
    pub(crate) fn remove(&mut self, index: usize) -> Result<(), &'static str> {
        if index >= self.entries.len() {
            return Err("unknown application binding");
        }
        // Removing the final application must not discard the independently
        // edited desktop scene.
        self.entries.remove(index);
        Ok(())
    }
    pub(crate) fn compile(&self) -> Result<Playback, &'static str> {
        if self.entries.len() > MAX_RULES {
            return Err("at most 16 application scenes");
        }
        let mut scenes = Vec::new();
        for binding in &self.entries {
            if scenes
                .iter()
                .any(|(target, _): &(Target, Scene)| target.same(&binding.target))
            {
                return Err("ambiguous application rules");
            }
            scenes.push((binding.target.clone(), binding.scene()?));
        }
        Ok(Playback { scenes })
    }
}

/// All scenes are decoded once, before the first frame goes to the scheduler.
/// Ambiguous or unavailable foreground data always selects the desktop.
pub(crate) struct Playback {
    scenes: Vec<(Target, Scene)>,
}
impl Playback {
    pub(crate) fn resolve(&self, app: Option<&DetectedApplication>) -> Option<usize> {
        let app = app.filter(|a| text_ok(&a.executable))?;
        let mut best = 0;
        let mut found = None;
        for (i, (target, _)) in self.scenes.iter().enumerate() {
            let score = target.score(app);
            if score > best {
                best = score;
                found = Some(i);
            } else if score == best {
                found = None;
            }
        }
        found
    }
    pub(crate) fn active_name(&self, active: usize) -> Option<&str> {
        self.scenes
            .get(active)
            .map(|(target, _)| target.short_name())
    }

    /// The overlay uses the same ceiling as the scene below it, even
    /// when the application's own quiet hours are more restrictive.
    pub(crate) fn brightness_at(&self, desktop: &Scene, active: Option<usize>, minute: u16) -> u8 {
        let cap = desktop.brightness_at(minute);
        match active {
            None => cap,
            Some(i) => self
                .scenes
                .get(i)
                .map_or(0, |(_, scene)| cap.min(scene.brightness_at(minute))),
        }
    }

    pub(crate) fn frame(
        &self,
        desktop: &Scene,
        active: Option<usize>,
        elapsed: u64,
        minute: u16,
    ) -> Result<Frame, &'static str> {
        let Some(i) = active else {
            return desktop.render(elapsed, minute);
        };
        let (_, scene) = self.scenes.get(i).ok_or("unknown application binding")?;
        // Never allow an application switch to override the user's night cap.
        scene.render_capped(elapsed, minute, desktop.brightness_at(minute))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ak820_rgb_compositor::QuietHours;
    fn app(exe: &str) -> DetectedApplication {
        DetectedApplication {
            executable: exe.into(),
            window_title: "PRIVATE WINDOW TITLE".into(),
            ..Default::default()
        }
    }

    #[test]
    fn layer_colors_follow_the_earliest_app_or_desktop_cap() {
        let mut desktop = Look::Game.scene();
        desktop.base.brightness = 106;
        desktop.quiet_hours = Some(QuietHours {
            start_minute: 1320,
            end_minute: 300,
            brightness: 12,
        });
        let mut game = Look::Game.scene();
        game.base.brightness = 80;
        game.quiet_hours = Some(QuietHours {
            start_minute: 1260,
            end_minute: 30,
            brightness: 28,
        });
        let p = Playback {
            scenes: vec![(Target::from_app(&app("/games/game")).unwrap(), game)],
        };
        assert_eq!(p.active_name(0), Some("game"));
        assert_eq!(p.brightness_at(&desktop, Some(0), 750), 80);
        assert_eq!(p.brightness_at(&desktop, Some(0), 1290), 28);
        assert_eq!(p.brightness_at(&desktop, Some(0), 1320), 12);
        assert_eq!(p.brightness_at(&desktop, None, 1290), 106);
        assert_eq!(p.brightness_at(&desktop, Some(100), 1290), 0);
    }

    #[test]
    fn ambiguous_window_identities_do_not_create_selectable_bindings() {
        let mut a = app("writer");
        a.identities = vec!["common-app".into()];
        let mut b = app("editor");
        b.identities = a.identities.clone();
        let same_a = a.clone();
        let c = app("clear");
        assert_eq!(
            Target::choices(&[a, same_a, b, c.clone(), c])
                .iter()
                .map(Target::short_name)
                .collect::<Vec<_>>(),
            ["clear"]
        );
        assert!(Target::choices(&[app("/one/game"), app("/two/game")]).is_empty());
        #[cfg(target_os = "linux")]
        {
            let rule = Target::from_app(&app("/one/game")).unwrap();
            assert!(rule.score(&app("/one/game")) > 0);
            assert_eq!(rule.score(&app("/two/game")), 0);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_shared_executable_never_selects_another_windows_scene() {
        let mut writer = app("/usr/bin/electron");
        writer.identities = vec!["electron".into(), "org.writer".into(), "Shared".into()];
        let mut editor = writer.clone();
        editor.identities[1] = "org.editor".into();
        let writer_target = Target::from_app(&writer).unwrap();
        let editor_target = Target::from_app(&editor).unwrap();
        let playback = Playback {
            scenes: vec![(writer_target.clone(), Look::Game.scene())],
        };
        assert_eq!(playback.resolve(Some(&writer)), Some(0));
        assert_eq!(playback.resolve(Some(&editor)), None);
        assert_eq!(playback.resolve(Some(&app("/usr/bin/electron"))), None);
        assert!(!writer_target.same(&editor_target));
        for ids in [vec![], vec!["electron".into()]] {
            let mut plain = app("/usr/bin/electron");
            plain.identities = ids;
            let discovered = Target::from_app(&plain).unwrap();
            assert!(discovered.score(&plain) > 0);
            assert_eq!(discovered.score(&writer), 0);
            assert_eq!(discovered.score(&editor), 0);
            let playback = Playback {
                scenes: vec![
                    (discovered, Look::Tide.scene()),
                    (writer_target.clone(), Look::Game.scene()),
                ],
            };
            for class in ["electron", "org.writer"] {
                let mut missing_process = app(class);
                missing_process.identities.push(class.into());
                assert_eq!(playback.resolve(Some(&missing_process)), None);
            }
        }
        let manual = Target::named("/usr/bin/electron").unwrap();
        assert!(manual.same(&writer_target) && writer_target.same(&manual));
        editor.identities[1] = "org.wri-ter".into();
        assert_eq!(playback.resolve(Some(&editor)), None);
        writer.identities.reverse();
        assert_eq!(playback.resolve(Some(&writer)), Some(0));
        let choices = Target::choices(&[writer, editor]);
        assert_eq!(choices.len(), 2);
        assert!(choices[0].display_label().contains("org.writer"));
        assert!(choices[1].display_label().contains("org.wri-ter"));
        assert!(!choices[0].choice_name().contains('/'));
        let mut ambiguous = app("/usr/bin/electron");
        ambiguous.identities = vec!["/one/secret".into(), "1234".into()];
        let mut other = ambiguous.clone();
        other.identities[0] = "/two/secret".into();
        assert!(Target::choices(&[ambiguous, other]).is_empty());
    }

    #[test]
    fn game_highlights_physical_controls_and_keeps_user_caps() {
        let scene = Look::Game.scene();
        for (i, key) in [
            (1, 26),
            (1, 4),
            (1, 22),
            (1, 7),
            (2, 0x52),
            (2, 0x51),
            (2, 0x50),
            (2, 0x4f),
            (3, 0xe1),
            (3, 0xe0),
            (4, 44),
        ] {
            let led = SLOT_MAP
                .iter()
                .position(|&slot| base_keycodes()[usize::from(slot)] == key)
                .unwrap();
            assert!(scene.layers[i].mask.contains(&led));
        }
        let mut desktop = Look::Tide.scene();
        desktop.base.brightness = 91;
        desktop.quiet_hours = Some(QuietHours {
            start_minute: 1380,
            end_minute: 360,
            brightness: 15,
        });
        for look in Look::ALL {
            let scene = look.with_limits(&desktop);
            assert_eq!(
                scene,
                Scene::decode_preset(&scene.encode_preset().unwrap()).unwrap()
            );
            assert!(scene
                .render(500, 120)
                .unwrap()
                .iter()
                .flatten()
                .all(|v| *v <= 15));
        }
    }

    #[test]
    fn focus_returns_to_same_running_desktop_with_its_night_limit() {
        let mut desktop = Look::Aurora.scene();
        let other = Look::Sunset.scene();
        let game = app("example-game.exe");
        let target = Target::from_app(&game).unwrap();
        let mut rules = Rules::default();
        assert_eq!(rules.bind(target, Some(Look::Game), &desktop).unwrap(), 0);
        rules
            .bind(Target::named("art.exe").unwrap(), None, &other)
            .unwrap();
        rules.desktop = Some(desktop.encode_preset().unwrap());
        let serialized = serde_json::to_string(&rules).unwrap();
        assert!(!serialized.contains("PRIVATE"));
        let saved: Rules = serde_json::from_str(&serialized).unwrap();
        assert_eq!(saved.desktop_scene(), Some(desktop.clone()));
        let playback = saved.compile().unwrap();
        for (elapsed, focused, index) in [
            (0, None, None),
            (500, Some(game), Some(0)),
            (1000, Some(app("art.exe")), Some(1)),
            (2000, Some(app("text-editor")), None),
            (2222, None, None),
        ] {
            let active = playback.resolve(focused.as_ref());
            assert_eq!(active, index);
            let scene = match index {
                Some(0) => Look::Game.scene(),
                Some(1) => other.clone(),
                _ => desktop.clone(),
            };
            assert_eq!(
                playback.frame(&desktop, active, elapsed, 0).unwrap(),
                scene.render(elapsed, 0).unwrap()
            );
        }
        desktop.quiet_hours = Some(QuietHours {
            start_minute: 1380,
            end_minute: 360,
            brightness: 12,
        });
        for i in [None, Some(0), Some(1)] {
            assert!(playback
                .frame(&desktop, i, 321, 42)
                .unwrap()
                .iter()
                .flatten()
                .all(|v| *v <= 12));
        }
        assert!(playback.frame(&desktop, Some(3), 0, 1).is_err());
    }

    #[test]
    fn removing_last_app_keeps_the_desktop() {
        let mut rules = Rules::default();
        let scene = Look::Sunset.scene();
        rules.desktop = Some(scene.encode_preset().unwrap());
        rules
            .bind(Target::named("example").unwrap(), Some(Look::Game), &scene)
            .unwrap();
        rules.remove(0).unwrap();
        assert_eq!(rules.desktop_scene(), Some(scene));
    }

    #[test]
    fn manual_targets_roundtrip_and_aliases_do_not_match_different_bundle_ids() {
        let mut rules = Rules::default();
        let scene = Look::Game.scene();
        for name in ["Пример игры", "Editor", "game.exe"] {
            let target = Target::named(name).unwrap();
            assert!(target.same(&target));
            assert_eq!(rules.bind(target.clone(), None, &scene), Ok(0));
            assert_eq!(rules.bind(target, Some(Look::Sunset), &scene), Ok(0));
            assert_eq!(rules.compile().unwrap().resolve(Some(&app(name))), Some(0));
            rules.remove(0).unwrap();
        }
        assert!(Target::named("\n").is_err());
        assert!(Target::named("x\0y").is_err());
        let mut a = app("game.exe");
        a.identities = vec!["org.one.play".into()];
        let t = Target::from_app(&a).unwrap();
        let mut b = a.clone();
        b.identities = vec!["org.two.play".into()];
        assert!(!t.same(&Target::from_app(&b).unwrap()));
        assert_eq!(t.score(&b), 0);
    }

    #[test]
    fn unicode_program_names_do_not_collapse_to_shared_numbers() {
        let game = Target::named("Игра 2.exe").unwrap();
        let other = Target::named("Редактор 2.exe").unwrap();
        assert!(!game.same(&other));
        assert!(game.same(&Target::named("игра 2.EXE").unwrap()));
        let mut rules = Rules::default();
        for (target, look) in [(game, Look::Game), (other, Look::Tide)] {
            rules.bind(target, Some(look), &Scene::default()).unwrap();
        }
        let play = rules.compile().unwrap();
        assert_eq!(play.resolve(Some(&app(r"C:\Игры\ИГРА 2.exe"))), Some(0));
        assert_eq!(play.resolve(Some(&app("редактор 2"))), Some(1));
        assert_eq!(play.resolve(Some(&app("Пример 2.exe"))), None);
    }

    #[test]
    fn fail_closed_on_corrupt_or_overlapping_rules_and_ambiguous_focus() {
        let mut rules = Rules::default();
        let scene = Look::Game.scene();
        for i in 0..MAX_RULES {
            rules
                .bind(Target::named(&format!("app-{i:02}")).unwrap(), None, &scene)
                .unwrap();
        }
        assert!(rules
            .bind(Target::named("overflow").unwrap(), None, &scene)
            .is_err());
        let mut focused = app("game.exe");
        focused.identities = vec!["app-01".into(), "app-02".into()];
        assert_eq!(rules.compile().unwrap().resolve(Some(&focused)), None);
        rules.entries[0].custom = Some("{}".into());
        assert!(rules.compile().is_err());
        rules.entries[0] = rules.entries[1].clone();
        assert!(rules.compile().is_err());
    }
}
