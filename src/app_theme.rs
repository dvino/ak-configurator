use super::*;

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum AppAccentColor {
    Rose,
    Violet,
    Blue,
    Amber,
    Copper,
    Slate,
}

impl AppAccentColor {
    pub(crate) const ALL: [Self; 6] = [
        Self::Rose,
        Self::Violet,
        Self::Blue,
        Self::Amber,
        Self::Copper,
        Self::Slate,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Rose => "Rose",
            Self::Violet => "Violet",
            Self::Blue => "Blue",
            Self::Amber => "Amber",
            Self::Copper => "Copper",
            Self::Slate => "Teal",
        }
    }

    pub(crate) fn color(self) -> Color32 {
        match self {
            Self::Rose => Color32::from_rgb(196, 132, 144),
            Self::Violet => Color32::from_rgb(146, 128, 184),
            Self::Blue => Color32::from_rgb(116, 154, 212),
            Self::Amber => Color32::from_rgb(210, 156, 92),
            Self::Copper => Color32::from_rgb(192, 116, 88),
            Self::Slate => Color32::from_rgb(88, 158, 148),
        }
    }
}

pub(crate) fn app_accent() -> Color32 {
    crate::ui_style::accent()
}
pub(crate) fn app_panel_fill(dark: bool) -> Color32 {
    crate::ui_style::panel_fill(dark)
}
pub(crate) fn app_window_fill(dark: bool) -> Color32 {
    crate::ui_style::window_fill(dark)
}
pub(crate) fn app_surface_fill(dark: bool) -> Color32 {
    crate::ui_style::surface_fill(dark)
}
pub(crate) fn app_hover_fill(dark: bool) -> Color32 {
    crate::ui_style::hover_fill(dark)
}
pub(crate) fn app_border_color(dark: bool) -> Color32 {
    crate::ui_style::border_color(dark)
}
pub(crate) fn app_muted_text(dark: bool) -> Color32 {
    crate::ui_style::muted_text(dark)
}

pub(crate) fn app_top_bar_quiet_text(dark: bool) -> Color32 {
    if dark {
        Color32::from_gray(58)
    } else {
        Color32::from_gray(178)
    }
}

pub(crate) fn app_inactive_entry_text(dark: bool) -> Color32 {
    if dark {
        Color32::from_gray(105)
    } else {
        Color32::from_gray(165)
    }
}

pub(super) fn deserialize_theme_preference<'de, D>(
    deserializer: D,
) -> Result<egui::ThemePreference, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum StoredTheme {
        Preference(egui::ThemePreference),
        LegacyDarkMode(bool),
    }
    use serde::Deserialize as _;
    Ok(match StoredTheme::deserialize(deserializer)? {
        StoredTheme::Preference(preference) => preference,
        StoredTheme::LegacyDarkMode(true) => egui::ThemePreference::Dark,
        StoredTheme::LegacyDarkMode(false) => egui::ThemePreference::Light,
    })
}

pub(crate) fn draw_theme_selector_labels(
    ui: &mut egui::Ui,
    lang: crate::i18n::Language,
    selected: egui::ThemePreference,
    dark_mode: bool,
    options: &[egui::ThemePreference],
) -> Option<egui::ThemePreference> {
    ui.horizontal(|ui| {
        let active = app_accent();
        let inactive = app_muted_text(dark_mode);
        let mut clicked = None;
        let icons_only = ui.available_width() < 200.0;
        if icons_only {
            ui.spacing_mut().item_spacing.x = 4.0;
        }
        for (index, &choice) in options.iter().enumerate() {
            if index != 0 && !icons_only {
                ui.add(
                    egui::Label::new(RichText::new("|").size(12.0).color(inactive))
                        .selectable(false),
                );
            }
            let (icon, label) = match (choice, lang) {
                (egui::ThemePreference::System, crate::i18n::Language::English) => {
                    (crate::ui_icons::Icon::Monitor, "Auto")
                }
                (egui::ThemePreference::System, crate::i18n::Language::Russian) => {
                    (crate::ui_icons::Icon::Monitor, "Авто")
                }
                (egui::ThemePreference::Light, crate::i18n::Language::English) => {
                    (crate::ui_icons::Icon::Sun, "Light")
                }
                (egui::ThemePreference::Light, crate::i18n::Language::Russian) => {
                    (crate::ui_icons::Icon::Sun, "Светлая")
                }
                (egui::ThemePreference::Dark, crate::i18n::Language::English) => {
                    (crate::ui_icons::Icon::Moon, "Dark")
                }
                (egui::ThemePreference::Dark, crate::i18n::Language::Russian) => {
                    (crate::ui_icons::Icon::Moon, "Тёмная")
                }
            };
            let color = if selected == choice { active } else { inactive };
            let galley = ui.painter().layout_no_wrap(
                label.to_owned(),
                egui::FontId::proportional(12.0),
                color,
            );
            let (rect, resp) = ui.allocate_exact_size(
                egui::vec2(if icons_only { 26.0 } else { 19.0 + galley.size().x }, 20.0),
                egui::Sense::click(),
            );
            resp.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::Role::Button,
                    ui.is_enabled(),
                    selected == choice,
                    label,
                )
            });
            if resp.has_focus() {
                ui.painter().rect_stroke(
                    rect,
                    3.0,
                    egui::Stroke::new(1.0, active),
                    egui::StrokeKind::Inside,
                );
            }
            icon.paint(
                ui,
                if icons_only { rect.center() } else { egui::pos2(rect.left() + 7.0, rect.center().y) },
                14.0,
                color,
            );
            if icons_only {
                resp.clone().on_hover_text(label);
            } else {
                ui.painter().galley(
                    egui::pos2(rect.left() + 19.0, rect.center().y - galley.size().y * 0.5),
                    galley,
                    color,
                );
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() && selected != choice {
                clicked = Some(choice);
            }
        }
        clicked
    })
    .inner
}

/// winit reports no system theme on Linux. Feed the desktop portal's
/// preference into the same egui input as native platform theme events.
#[cfg(target_os = "linux")]
pub(super) mod portal_theme {
    use dbus::arg::{RefArg, Variant};
    use dbus::{blocking::Connection, message::MatchRule};
    use egui::{Context, Id, Theme, ViewportId};
    use std::sync::{Arc, Weak};
    use std::time::Duration;

    const DESTINATION: &str = "org.freedesktop.portal.Desktop";
    const PATH: &str = "/org/freedesktop/portal/desktop";
    const INTERFACE: &str = "org.freedesktop.portal.Settings";
    const APPEARANCE: &str = "org.freedesktop.appearance";
    const COLOR_SCHEME: &str = "color-scheme";

    fn id() -> Id {
        Id::unique("entropy.portal_color_scheme")
    }

    pub(crate) fn preference(ctx: &Context) -> Option<Theme> {
        ctx.data(|data| data.get_temp::<Option<Theme>>(id()).flatten())
    }

    fn publish(ctx: &Context, value: &dyn RefArg) {
        // RefArg unwraps the additional variant returned by legacy Read.
        let theme = match value.as_u64() {
            Some(1) => Some(Theme::Dark),
            Some(2) => Some(Theme::Light),
            _ => None,
        };
        if theme != preference(ctx) {
            ctx.data_mut(|data| data.insert_temp(id(), theme));
            ctx.request_repaint_of(ViewportId::ROOT);
        }
    }

    /// Owned only by the open editor. Closing to the AK820 helper must
    /// release the old UI and its textures even when the bus stays online.
    pub(crate) struct Subscription {
        _context: Arc<Context>,
    }

    pub(crate) fn watch(ctx: Context) -> Subscription {
        let context = Arc::new(ctx);
        let subscriber = Arc::downgrade(&context);
        let result = std::thread::Builder::new()
            .name("desktop-theme".into())
            .spawn(move || {
                if let Err(error) = watch_portal(subscriber) {
                    log::debug!("System theme portal unavailable: {error}");
                }
            });
        if let Err(error) = result {
            log::debug!("Could not start system theme watcher: {error}");
        }
        Subscription { _context: context }
    }

    fn watch_portal(ctx: Weak<Context>) -> Result<(), dbus::Error> {
        let connection = Connection::new_session()?;
        let signal_ctx = ctx.clone();
        connection.add_match(
            MatchRule::new_signal(INTERFACE, "SettingChanged")
                .with_sender(DESTINATION)
                .with_path(PATH),
            move |(namespace, key, value): (String, String, Variant<Box<dyn RefArg>>), _, _| {
                if namespace == APPEARANCE && key == COLOR_SCHEME {
                    let Some(ctx) = signal_ctx.upgrade() else {
                        return false;
                    };
                    publish(&ctx, &*value.0);
                }
                true
            },
        )?;
        let proxy = connection.with_proxy(DESTINATION, PATH, Duration::from_secs(2));
        let read: Result<(Variant<Box<dyn RefArg>>,), _> =
            proxy.method_call(INTERFACE, "Read", (APPEARANCE, COLOR_SCHEME));
        if let (Ok((value,)), Some(ctx)) = (read, ctx.upgrade()) {
            publish(&ctx, &*value.0);
        }
        while ctx.strong_count() > 0 {
            connection.process(Duration::from_secs(1))?;
        }
        Ok(())
    }
}
