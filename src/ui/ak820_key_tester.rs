//! Focused OS key events only. This does not communicate with a keyboard.
use crate::i18n::Language;
use eframe::egui::{self, Context, Event, Id, Key, Modifiers};

#[derive(Clone, Default)]
struct State {
    open: bool,
    autofocus: bool,
    pressed: Vec<(Key, Option<Key>)>,
    last: Option<(Key, Option<Key>)>,
    modifiers: Modifiers,
}

fn state_id() -> Id {
    Id::unique("ak820_key_tester_state")
}
fn focus_id() -> Id {
    Id::unique("ak820_key_tester_focus")
}
fn state(ctx: &Context) -> State {
    ctx.data(|d| d.get_temp(state_id()).unwrap_or_default())
}
fn store(ctx: &Context, value: State) {
    ctx.data_mut(|d| d.insert_temp(state_id(), value));
}
fn text(lang: Language, ru: &'static str, en: &'static str) -> &'static str {
    match lang {
        Language::Russian => ru,
        Language::English => en,
    }
}
pub(super) fn title(lang: Language) -> &'static str {
    text(lang, "Проверка клавиш", "Key tester")
}
pub(super) fn is_open(ctx: &Context) -> bool {
    state(ctx).open
}
pub(super) fn open(ctx: &Context) {
    store(
        ctx,
        State {
            open: true,
            autofocus: true,
            ..Default::default()
        },
    );
}
pub(super) fn close(ctx: &Context) {
    ctx.memory_mut(|m| m.surrender_focus(focus_id()));
    ctx.data_mut(|d| d.remove::<State>(state_id()));
}

/// Process keyboard events before egui moves focus (e.g. on Tab or Escape).
/// Suppress clipboard and text events without looking at their contents.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn capture_raw(ctx: &Context, input: &mut egui::RawInput) {
    if is_open(ctx) {
        capture_events(ctx, input.focused, &mut input.events);
    }
}

/// Also clear already-held keys on entry and suppress editor shortcuts on
/// passes that do not go through the native input hook.
pub(super) fn capture_input(ctx: &Context) {
    if !is_open(ctx) {
        return;
    }
    let (focused, mut events) = ctx.input_mut(|input| {
        input.keys_down.clear();
        input.modifiers = Modifiers::NONE;
        (input.focused, std::mem::take(&mut input.events))
    });
    capture_events(ctx, focused, &mut events);
    ctx.input_mut(|input| input.events = events);
}

fn capture_events(ctx: &Context, window_focused: bool, events: &mut Vec<Event>) {
    let mut s = state(ctx);
    let focused = window_focused
        && ctx.memory(|m| m.has_focus(focus_id()))
        && !events
            .iter()
            .any(|e| matches!(e, Event::WindowFocused(false)));
    let mut leave = false;
    if focused {
        for event in events.iter() {
            match event {
                Event::Key {
                    key,
                    physical_key,
                    pressed,
                    repeat,
                    modifiers,
                } => {
                    if *key == Key::Enter && modifiers.ctrl && *pressed {
                        leave = true;
                        break;
                    }
                    s.modifiers = *modifiers;
                    let identity = (*key, *physical_key);
                    s.pressed.retain(|(logical, physical)| {
                        if physical_key.is_some() && physical.is_some() {
                            physical != physical_key
                        } else {
                            logical != key
                        }
                    });
                    if *pressed {
                        s.pressed.push(identity);
                        if !repeat {
                            s.last = Some(identity);
                        }
                    }
                }
                Event::ModifiersChanged(modifiers) => s.modifiers = *modifiers,
                _ => {}
            }
        }
    } else {
        s.pressed.clear();
        s.last = None;
        s.modifiers = Modifiers::NONE;
    }
    events.retain(|event| {
        !matches!(
            event,
            Event::Key { .. }
                | Event::ModifiersChanged(_)
                | Event::Text(_)
                | Event::Ime(_)
                | Event::Copy
                | Event::Cut
                | Event::Paste(_)
                | Event::PasteImage(_)
        )
    });
    if leave {
        close(ctx);
    } else {
        store(ctx, s);
    }
}

fn key_label((logical, physical): (Key, Option<Key>), lang: Language) -> String {
    match physical {
        Some(key) if key != logical => format!(
            "{} · {} {}",
            logical.name(),
            text(lang, "позиция", "position"),
            key.name()
        ),
        _ => logical.name().to_owned(),
    }
}

fn modifier_names(mods: Modifiers) -> Vec<&'static str> {
    let mut names = Vec::new();
    if mods.ctrl {
        names.push("Ctrl");
    }
    if mods.shift {
        names.push("Shift");
    }
    if mods.alt {
        names.push("Alt");
    }
    if mods.mac_cmd {
        names.push("⌘");
    }
    names
}

fn chord_label(s: &State, lang: Language, focused: bool) -> String {
    if !focused {
        return text(
            lang,
            "Нажмите здесь для проверки",
            "Click here to test keys",
        )
        .into();
    }
    let mut names = modifier_names(s.modifiers)
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    names.extend(s.pressed.iter().map(|(key, _)| key.name().to_owned()));
    if names.is_empty() {
        return text(
            lang,
            "Нажмите клавишу или сочетание",
            "Press a key or shortcut",
        )
        .into();
    }
    names.join(" + ")
}

pub(super) fn show(ctx: &Context, lang: Language) {
    use crate::ui_style;
    let mut s = state(ctx);
    if !s.open {
        return;
    }
    let mut close_clicked = false;
    let style = ctx.global_style();
    let dark = style.visuals.dark_mode;
    let frame = ui_style::modal_window_frame(&style, dark)
        .inner_margin(16)
        .corner_radius(14);
    egui::Modal::new(Id::unique("ak820_key_tester_modal"))
        .frame(frame)
        .show(ctx, |ui| {
            let width = (ctx.content_rect().width() - 64.0).clamp(240.0, 520.0);
            ui.set_width(width);
            ui.heading(egui::RichText::new(title(lang)).strong());
            ui.add_space(5.0);
            let short = ctx.content_rect().height() < 350.0;
            if !short {
                ui.label(text(
                    lang,
                    "Видны только нажатия в этом окне. Они не сохраняются.",
                    "Only key presses in this window appear here. Nothing is saved.",
                ));
                ui.add_space(10.0);
            }
            let height = if short { 54.0 } else { 86.0 };
            let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
            let response = ui.interact(rect, focus_id(), egui::Sense::click());
            if s.autofocus || response.clicked() {
                response.request_focus();
                s.autofocus = false;
            }
            let focused = response.has_focus();
            if !focused {
                s.pressed.clear();
                s.last = None;
                s.modifiers = Modifiers::NONE;
            }
            let label = chord_label(&s, lang, focused);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            let stroke = if focused || response.hovered() {
                egui::Stroke::new(1.5, ui_style::accent())
            } else {
                egui::Stroke::new(1.0, ui_style::border_color(dark))
            };
            ui.painter().rect(
                rect,
                10.0,
                ui_style::surface_fill(dark),
                stroke,
                egui::StrokeKind::Inside,
            );
            let mut job = egui::text::LayoutJob::simple(
                label,
                egui::FontId::proportional(if width < 400.0 || short { 16.0 } else { 20.0 }),
                ui.visuals().strong_text_color(),
                width - 18.0,
            );
            job.wrap.max_rows = if short { 2 } else { 3 };
            job.halign = egui::Align::Center;
            let galley = ui.painter().layout_job(job);
            let pos = egui::pos2(rect.center().x, rect.center().y - galley.size().y * 0.5);
            ui.painter().with_clip_rect(rect.shrink(2.0)).galley(
                pos,
                galley,
                ui.visuals().text_color(),
            );
            ui.add_space(8.0);
            ui.label(format!(
                "{}: {}",
                text(lang, "Последняя клавиша", "Last key"),
                s.last
                    .map(|k| key_label(k, lang))
                    .unwrap_or_else(|| "—".to_owned())
            ));
            let mods = modifier_names(s.modifiers);
            ui.label(format!(
                "{}: {}",
                text(lang, "Модификаторы", "Modifiers"),
                if mods.is_empty() {
                    "—".to_owned()
                } else {
                    mods.join(" + ")
                }
            ));
            ui.add_space(6.0);
            if !short {
                ui.label(
                    egui::RichText::new(text(
                        lang,
                        "Система может перехватывать часть сочетаний.",
                        "The operating system may intercept some shortcuts.",
                    ))
                    .size(12.5)
                    .color(ui_style::muted_text(dark)),
                );
                ui.add_space(8.0);
            }
            ui.horizontal(|ui| {
                if ui_style::icon_button(
                    ui,
                    crate::ui_icons::Icon::Trash2,
                    text(lang, "Очистить", "Clear"),
                    egui::vec2(90.0, 32.0),
                    true,
                )
                .clicked()
                {
                    s = State {
                        open: true,
                        autofocus: true,
                        ..Default::default()
                    };
                    ctx.request_repaint();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let size = egui::vec2(102.0, 32.0);
                    if ui_style::primary_icon_button(
                        ui,
                        crate::ui_icons::Icon::X,
                        text(lang, "Закрыть", "Close"),
                        size,
                        true,
                    )
                    .clicked()
                    {
                        close_clicked = true;
                    }
                    if width >= 320.0 {
                        ui.weak("Ctrl+Enter");
                    }
                });
            });
        });
    if close_clicked {
        close(ctx);
    } else {
        store(ctx, s);
    }
}

/// The optional separate tester never constructs a device manager, reads
/// settings, writes diagnostic logs, or attaches to a running GUI instance.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn run_key_tester(lang: Language) -> eframe::Result<()> {
    use std::io::{Read, Write};
    struct Tester {
        lang: Language,
        ready: bool,
    }

    impl eframe::App for Tester {
        fn raw_input_hook(&mut self, ctx: &Context, input: &mut egui::RawInput) {
            capture_raw(ctx, input);
        }

        fn persist_egui_memory(&self) -> bool {
            false
        }

        fn ui(&mut self, root: &mut egui::Ui, _: &mut eframe::Frame) {
            let ctx = root.ctx();
            capture_input(ctx);
            show(ctx, self.lang);
            if !is_open(ctx) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if self.ready {
                // Only a constant readiness byte is written. Losing the
                // parent or closing its input pipe ends a managed test.
                self.ready = false;
                let sender = ctx.clone();
                let listening = std::thread::Builder::new()
                    .name("tester-close".into())
                    .spawn(move || {
                        let _ = std::io::stdin().read(&mut [0u8; 1]);
                        sender.send_viewport_cmd(egui::ViewportCommand::Close);
                        sender.request_repaint();
                    });
                let mut out = std::io::stdout().lock();
                if listening.is_err() || out.write_all(b"1").and_then(|_| out.flush()).is_err() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    assert!(crate::isolated_runtime());
    let name = format!("AK820 · {}", title(lang));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(name.clone())
            .with_icon(crate::app_icon::egui_icon(64))
            .with_inner_size([620.0, 430.0])
            .with_min_inner_size([430.0, 370.0]),
        centered: true,
        persistence_path: Some(crate::eframe_persistence_path()),
        ..Default::default()
    };
    eframe::run_native(
        &name,
        options,
        Box::new(move |cc| {
            crate::install_editor_fonts(&cc.egui_ctx);
            open(&cc.egui_ctx);
            Ok(Box::new(Tester {
                lang,
                ready: std::env::var_os("AK820_TESTER_MANAGED").as_deref()
                    == Some(std::ffi::OsStr::new("1")),
            }))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;

    #[test]
    fn localized_modal_opens_and_closes_without_device() {
        for lang in [Language::English, Language::Russian] {
            let mut opened = false;
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(800.0, 500.0))
                .with_context_setup(crate::install_editor_fonts)
                .build_ui(move |ui| {
                    if !opened {
                        open(ui.ctx());
                        opened = true;
                    }
                    capture_input(ui.ctx());
                    show(ui.ctx(), lang);
                });
            harness.run();
            assert!(harness.query_by_label(title(lang)).is_some());
            harness.get_by_label(text(lang, "Закрыть", "Close")).click();
            harness.run_steps(3);
            assert!(harness.query_by_label(title(lang)).is_none());
        }
    }

    #[test]
    fn raw_actions_require_focus_and_never_forward_shortcuts_or_text() {
        let ctx = Context::default();
        open(&ctx);
        let mut input = egui::RawInput {
            focused: true,
            ..Default::default()
        };
        let key = |pressed| Event::Key {
            key: Key::Z,
            physical_key: Some(Key::Y),
            pressed,
            repeat: false,
            modifiers: Modifiers::CTRL,
        };
        input.events = vec![
            key(true),
            Event::Copy,
            Event::Paste("private".into()),
            Event::Text("private".into()),
        ];
        capture_raw(&ctx, &mut input);
        assert!(input.events.is_empty());
        assert!(state(&ctx).last.is_none());
        ctx.memory_mut(|m| m.request_focus(focus_id()));
        input.events = vec![key(true), key(true)];
        capture_raw(&ctx, &mut input);
        assert_eq!(state(&ctx).pressed, [(Key::Z, Some(Key::Y))]);
        assert!(state(&ctx).modifiers.ctrl);
        assert_eq!(
            chord_label(&state(&ctx), Language::English, true),
            "Ctrl + Z"
        );
        assert_eq!(
            key_label(state(&ctx).last.unwrap(), Language::English),
            "Z · position Y"
        );
        input.events = vec![key(false)];
        capture_raw(&ctx, &mut input);
        assert!(state(&ctx).pressed.is_empty());
        assert_eq!(state(&ctx).last, Some((Key::Z, Some(Key::Y))));
        input.events = vec![key(true), Event::WindowFocused(false)];
        capture_raw(&ctx, &mut input);
        assert!(matches!(
            input.events.as_slice(),
            [Event::WindowFocused(false)]
        ));
        assert!(state(&ctx).last.is_none() && state(&ctx).pressed.is_empty());
    }

    #[test]
    fn close_clears_all_transient_state() {
        let ctx = Context::default();
        open(&ctx);
        let mut s = state(&ctx);
        s.last = Some((Key::A, None));
        s.pressed.push((Key::A, None));
        store(&ctx, s);
        close(&ctx);
        assert!(!is_open(&ctx));
        assert!(state(&ctx).last.is_none());
        assert!(state(&ctx).pressed.is_empty());
    }
}
