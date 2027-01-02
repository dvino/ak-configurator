// SPDX-License-Identifier: GPL-3.0-or-later
//! Freeze the reviewed JSON before the user chooses a destination. Neither
//! export nor opening the fixed issue page ever sends the file or a log.
use super::{
    file_browser::{self, BrowserResult, FileBrowser},
    ConnectionFailure, EntropyApp,
};
use crate::ak820_report::{Operation, Report, ISSUE_URL};
use std::sync::{mpsc, Arc, Mutex};

fn id() -> egui::Id {
    egui::Id::unique("ak820_support_report")
}

#[derive(Clone, Default)]
struct State {
    operation: Option<Operation>,
    snapshot: Option<Arc<String>>,
    browser: Option<Arc<Mutex<FileBrowser>>>,
    saving: Option<Arc<Mutex<mpsc::Receiver<bool>>>>,
    feedback: Option<&'static str>,
}

pub(super) fn open(ctx: &egui::Context, operation: Option<Operation>) {
    ctx.data_mut(|d| {
        d.insert_temp(
            id(),
            State {
                operation,
                ..Default::default()
            },
        )
    });
}
pub(super) fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<State>(id()).is_some())
}

pub(super) fn link(ui: &mut egui::Ui, ru: bool, operation: Operation) {
    if ui
        .link(if ru {
            "Технический отчёт…"
        } else {
            "Technical report…"
        })
        .clicked()
    {
        open(ui.ctx(), Some(operation));
    }
}

fn snapshot(app: &EntropyApp, requested: Option<Operation>) -> Report {
    let mut report = Report::new(if app.ak820_demo { "demo" } else { "desktop" });
    let checks = &mut report.checks;
    if !app.ak820_demo {
        checks.lighting_active = app.ak820_rgb_scene_running();
        checks.indicator_error = app.indicator_issue_code();
        if let Some(hid) = app.hid_device.as_ref().filter(|h| {
            app.selected_device
                .and_then(|i| app.device_manager.devices().get(i))
                .is_some_and(|d| d.is_ak820() && h.is_bound_to(d))
        }) {
            checks.device_session = true;
            checks.settings_loaded = hid.ak820_editing_ready();
            checks.operation_stopped = hid.ak820_failure().is_some();
        } else if app.current_connection_view().is_some() && app.hid_write_task_owner_active() {
            checks.device_session = true;
            checks.settings_loaded = app.layout.is_some();
        }
        let (lookup, operation) = app.update_report_status();
        checks.update_check = lookup;
        report.operation = operation;
        if let Some(tag) = app
            .hid_device
            .as_ref()
            .filter(|_| report.checks.device_session)
            .and_then(|h| h.as_vial())
            .and_then(|vial| vial.ak820_update_source())
            .map(|s| s.tag)
            .or_else(|| app.ak820_display_image().map(|img| img.label()))
        {
            report.set_verified_version(&tag);
        }
    }
    report.operation = requested.or(report.operation).or_else(|| {
        if let Some((_, reason)) = app
            .connection_failure
            .filter(|(generation, _)| *generation == app.connection_generation)
        {
            return Some(Operation::failed(
                "connection",
                match reason {
                    ConnectionFailure::LeaseBusy => "device_busy",
                    ConnectionFailure::Failed => "connection_failed",
                },
            ));
        }
        if report.checks.operation_stopped {
            return Some(Operation::failed("device", "session_stopped"));
        }
        if app.rgb_uncertain == Some(app.connection_generation) {
            return Some(Operation::failed("lighting", "readback_unconfirmed"));
        }
        if let Some(reason) = report.checks.indicator_error {
            return Some(Operation::failed("indicator", reason));
        }
        if report.checks.logging_error {
            return Some(Operation::failed("diagnostics", "log_unavailable"));
        }
        app.app_update_runtime.report_operation()
    });
    report
}

fn start_save(ctx: &egui::Context, state: &mut State, path: std::path::PathBuf, json: Arc<String>) {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    state.saving = Some(Arc::new(Mutex::new(rx)));
    let _ = std::thread::Builder::new()
        .name("ak820-report".into())
        .spawn(move || {
            let ok = file_browser::write_new_file(&path, json.as_bytes()).is_ok();
            let _ = tx.send(ok);
            ctx.request_repaint();
        });
}

pub(super) fn show(app: &mut EntropyApp, root: &mut egui::Ui) {
    let ctx = root.ctx().clone();
    let Some(mut state) = ctx.data(|d| d.get_temp::<State>(id())) else {
        return;
    };
    let ru = app.app_settings.language == crate::i18n::Language::Russian;
    let tr = |ru_text: &'static str, en_text: &'static str| if ru { ru_text } else { en_text };
    let operation = state.operation;
    let json = state
        .snapshot
        .get_or_insert_with(|| {
            Arc::new(
                serde_json::to_string_pretty(&snapshot(app, operation))
                    .expect("fixed report schema"),
            )
        })
        .clone();
    let description = tr(
        "Проверьте содержимое отчёта. Сообщение на GitHub открывается отдельно. Приложение ничего не отправляет.",
        "Review the report before sharing. The GitHub issue opens separately. Nothing is sent automatically.",
    );
    let dark = root.visuals().dark_mode;
    let frame = crate::ui_style::modal_window_frame(root.style(), dark)
        .inner_margin(16)
        .corner_radius(14);
    let modal = egui::Modal::new(egui::Id::unique("ak820_report_dialog"))
        .frame(frame)
        .show(&ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 64.0).clamp(240.0, 560.0));
            ui.heading(egui::RichText::new(tr("Технический отчёт", "Technical report")).strong());
            ui.add_space(4.0);
            if let Some(browser) = &state.browser {
                let result = browser
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .show(ui, ru);
                if let Some(result) = result {
                    state.browser = None;
                    let path = match result {
                        BrowserResult::Selected(path) => path,
                        BrowserResult::Directory(path) => path.join("ak820-report.json"),
                        BrowserResult::Cancelled => return false,
                    };
                    start_save(&ctx, &mut state, path, json);
                }
                return false;
            }
            let narrow = ui.available_width() < 470.0;
            let compact = ctx.content_rect().height() < 360.0;
            let controls = if narrow { 72.0 } else { 34.0 };
            let feedback = if state.feedback.is_some() { 38.0 } else { 0.0 };
            let available =
                (ctx.content_rect().height() - controls - feedback - 120.0).clamp(50.0, 332.0);
            egui::ScrollArea::vertical()
                .max_height(available)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.label(description);
                    ui.add_space(6.0);
                    egui::Frame::new()
                        .inner_margin(10)
                        .corner_radius(8)
                        .fill(crate::ui_style::surface_fill(dark))
                        .stroke(egui::Stroke::new(1.0, crate::ui_style::border_color(dark)))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            egui::ScrollArea::horizontal()
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.monospace(json.as_str());
                                });
                        });
                });
            if let Some(rx) = &state.saving {
                let result = rx.lock().unwrap_or_else(|e| e.into_inner()).try_recv();
                match result {
                    Err(mpsc::TryRecvError::Empty) => {
                        ui.spinner();
                        return false;
                    }
                    reply => {
                        state.saving = None;
                        state.feedback = Some(if matches!(reply, Ok(true)) {
                            tr("Отчёт сохранён.", "Report saved.")
                        } else {
                            tr(
                                "Не удалось сохранить файл. Выберите другое имя или папку.",
                                "Cannot save the file. Try another name or folder.",
                            )
                        });
                    }
                }
            }
            if let Some(message) = state.feedback {
                ui.label(message);
            }
            ui.add_space(if compact { 4.0 } else { 10.0 });
            let mut close = false;
            ui.horizontal_wrapped(|ui| {
                let width = if narrow {
                    (ui.available_width() - ui.spacing().item_spacing.x) * 0.5
                } else {
                    (ui.available_width() - 3.0 * ui.spacing().item_spacing.x - 162.0) / 3.0
                };
                let size = egui::vec2(width, 32.0);
                if crate::ui_style::primary_icon_button(
                    ui,
                    crate::ui_icons::Icon::Save,
                    tr("Сохранить…", "Save…"),
                    size,
                    true,
                )
                .clicked()
                {
                    state.feedback = None;
                    let home = dirs::home_dir().unwrap_or_else(|| ".".into());
                    state.browser = Some(Arc::new(Mutex::new(FileBrowser::save(
                        app,
                        home,
                        "ak820-report.json",
                        &ctx,
                    ))));
                }
                if crate::ui_style::icon_button(
                    ui,
                    crate::ui_icons::Icon::Copy,
                    tr("Копировать", "Copy"),
                    size,
                    true,
                )
                .clicked()
                {
                    ctx.copy_text((*json).clone());
                    state.feedback = Some(tr("Отчёт скопирован.", "Report copied."));
                }
                let issue_size = if narrow {
                    size
                } else {
                    egui::vec2(162.0, 32.0)
                };
                if crate::ui_style::icon_button(
                    ui,
                    crate::ui_icons::Icon::ExternalLink,
                    tr("Сообщить об ошибке", "Report an issue"),
                    issue_size,
                    true,
                )
                .clicked()
                    && !crate::app::open_url_in_browser(ISSUE_URL)
                {
                    state.feedback = Some(tr(
                        "Не удалось открыть браузер.",
                        "Could not open the browser.",
                    ));
                }
                close = crate::ui_style::icon_button(
                    ui,
                    crate::ui_icons::Icon::X,
                    tr("Закрыть", "Close"),
                    size,
                    true,
                )
                .clicked();
            });
            close
        });
    if modal.inner || (state.browser.is_none() && state.saving.is_none() && modal.should_close()) {
        ctx.data_mut(|d| d.remove::<State>(id()));
    } else {
        ctx.data_mut(|d| d.insert_temp(id(), state));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;
    use egui_kittest::{kittest::Queryable, Harness};

    #[test]
    fn report_is_local_omits_raw_errors_and_never_replaces_files() {
        let _dir = crate::app::app_storage::ScopedTempConfig::new();
        let mut app = EntropyApp::new_inert_for_test();
        app.status_msg = "secret typed text, secret token, /home/secret/keyboard".into();
        app.app_settings.ak820_backup_folder = Some("/home/secret".into());
        app.connection_failure = Some((app.connection_generation, ConnectionFailure::LeaseBusy));
        let report = snapshot(&app, None);
        let text = Arc::new(serde_json::to_string_pretty(&report).unwrap());
        assert!(!text.contains("secret"));
        assert!(text.contains("device_busy"));
        assert_eq!(report.operation.unwrap().stage, "connection");
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.json");
        let mut state = State::default();
        for (contents, ok) in [(text.clone(), true), (Arc::new("other".to_string()), false)] {
            start_save(&ctx, &mut state, path.clone(), contents);
            let result = state.saving.take().unwrap();
            assert_eq!(
                result
                    .lock()
                    .unwrap()
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap(),
                ok
            );
            assert_eq!(std::fs::read_to_string(&path).unwrap(), *text);
        }
    }

    #[test]
    fn report_is_reviewable_and_dismissible_in_both_languages() {
        let _dir = crate::app::app_storage::ScopedTempConfig::new();
        for (lang, close, issue) in [
            (Language::English, "Close", "Report an issue"),
            (Language::Russian, "Закрыть", "Сообщить об ошибке"),
        ] {
            let mut app = EntropyApp::new_inert_for_test();
            app.app_settings.language = lang;
            let mut first = true;
            let mut h = Harness::builder()
                .with_context_setup(crate::install_editor_fonts)
                .with_size(egui::vec2(800.0, 500.0))
                .build_ui_state(
                    move |ui, app: &mut EntropyApp| {
                        if first {
                            open(
                                ui.ctx(),
                                Some(Operation::failed("connection", "connection_failed")),
                            );
                            first = false;
                        }
                        show(app, ui);
                    },
                    app,
                );
            h.run();
            h.get_by_label(issue);
            h.get_by_label(close).click();
            h.run_steps(3);
            assert!(h.query_by_label(close).is_none());
        }
    }
}
