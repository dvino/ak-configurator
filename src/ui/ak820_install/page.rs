// SPDX-License-Identifier: GPL-3.0-or-later
//! Device details and one in-place action when an approved update exists.
use super::*;
#[cfg(test)]
use crate::ak820::ImageContract;
use crate::ak820_install_executor::{cancelling, HANDOFF};
use crate::ak820_update::{CopyDecision, Issue, SettingsEffect, Source};
use crate::ui_style::{
    allocate_ui_at_rect, modern_button, paint_floating_scrollbar_handle, settings_list_row, settings_value_label, ResponsiveMetrics,
};

fn available_for(app: &EntropyApp) -> Option<Arc<Offer>> {
    let offer = app
        .keyboard_update_check()?
        .result
        .as_ref()?
        .as_ref()
        .ok()?;
    Some(Arc::clone(offer))
}
pub(crate) fn update_available(app: &EntropyApp) -> bool {
    available_for(app).is_some()
}

pub(super) fn selected_verified(app: &EntropyApp) -> Option<(crate::device::Device, Source)> {
    if app.ak820_demo || app.headless || !matches!(app.connect_state, ConnectState::Idle) {
        return None;
    }
    let device = app.device_manager.devices().get(app.selected_device?)?;
    if !device.is_ak820() || device.path.is_empty() || device.instance_token.is_empty() {
        return None;
    }
    let hid = app.hid_device.as_ref()?.as_vial()?;
    if !hid.is_transport_available() || !hid.is_bound_to(device) || !hid.ak820_update_control() {
        return None;
    }
    Some((device.clone(), hid.ak820_update_source()?))
}

fn user_can_request(app: &EntropyApp) -> bool {
    matches!(app.connect_state, ConnectState::Idle) && user_actions_available(app)
}

pub(super) fn user_actions_available(app: &EntropyApp) -> bool {
    let runtime = &app.ak820_install_runtime;
    !app.ak820_demo
        && !app.headless
        && !runtime.owns_hid()
        && app.pending_layer_name_writes.is_empty()
        && app.pending_universal_geometry.is_none()
        && !app.hid_user_action_busy()
        && !app.vial_hid_task_active()
        && !app.unlock_open
        && !app.vial_unlock_polling
        && app.pending_device_connect.is_none()
        && app.pending_file_dialog.is_none()
        && !app.import_pending()
        && !app.combo_dirty
        && app.pending_layer_write.is_none()
        && !app.pending_layout_undo
        && !app.keycode_picker.macros_dirty
        && !app.key_override_dirty
        && !app.ak820_tables_pending()
        && !app.exit_after_hid_write
}

fn idle_owner(app: &EntropyApp) -> bool {
    user_can_request(app) && !app.ak820_rgb_scene_running() && !app.hid_write_lifecycle_busy()
}

fn borrowing(app: &EntropyApp) -> bool {
    app.ak820_os_indicator_owns_hid() || app.ak820_rgb_scene_owns_hid()
}

fn ready_for_click(app: &EntropyApp) -> bool {
    user_can_request(app)
        && (selected_verified(app).is_some()
            || app.ak820_os_indicator_owns_hid()
            || (app.ak820_rgb_scene_owns_hid() && app.ak820_rgb_continuous()))
}

#[cfg(feature = "mcp")]
pub(in crate::app) fn can_share_with_mcp(app: &EntropyApp, ctx: &egui::Context) -> bool {
    user_can_request(app)
        && (!app.ak820_rgb_scene_running() || app.ak820_rgb_continuous())
        && !app.hid_write_lifecycle_busy()
        && !borrowing(app)
        && !app.ak820_install_runtime.waiting_for_owner()
        && !app.ak820_install_runtime.has_result()
        && !app.deferred_exit_has_pending_hid_writes()
        && !crate::app::ak820_offline_files::is_busy(ctx)
        && selected_verified(app).is_some()
}

fn request_update(app: &mut EntropyApp) {
    let Some(offer) = available_for(app) else {
        return;
    };
    if !ready_for_click(app) {
        return;
    }
    if offer.effect.reset() {
        let runtime = &mut app.ak820_install_runtime;
        runtime.pending_offer = Some(offer);
        runtime.copy.ask(copy::Kind::Settings);
        return;
    }
    start_chosen(app, offer, None);
}

fn start_chosen(app: &mut EntropyApp, offer: Arc<Offer>, path: Option<std::path::PathBuf>) {
    if !ready_for_click(app) || !available_for(app).is_some_and(|o| Arc::ptr_eq(&o, &offer)) {
        return;
    }
    // Stop producing new frames. No RGB restore command is sent here.
    app.ak820_rgb_scene_stop();
    if borrowing(app) {
        app.ak820_install_runtime.waiting = Some(Waiting {
            offer,
            path,
            since: std::time::Instant::now(),
        });
    } else {
        begin(app, path);
    }
}

fn choose_copy(app: &mut EntropyApp, ctx: &egui::Context, ru: bool) {
    if !app.ak820_install_runtime.copy.pending() {
        return;
    }
    if let Some(expected) = &app.ak820_install_runtime.pending_offer {
        if !available_for(app).is_some_and(|o| Arc::ptr_eq(&o, expected)) {
            app.ak820_install_runtime.cancel();
            return;
        }
    }
    let mut flow = std::mem::take(&mut app.ak820_install_runtime.copy);
    let decision = flow.show(app, ctx, ru);
    app.ak820_install_runtime.copy = flow;
    let Some(choice) = decision else { return };
    let path = match choice {
        CopyDecision::Cancel => {
            app.ak820_install_runtime.cancel();
            return;
        }
        CopyDecision::Save(path) => Some(path),
        CopyDecision::Skip => None,
    };
    if let Some(offer) = app.ak820_install_runtime.pending_offer.take() {
        start_chosen(app, offer, path);
    }
}

fn begin(app: &mut EntropyApp, path: Option<std::path::PathBuf>) {
    let Some(offer) = available_for(app) else {
        return;
    };
    if crate::isolated_runtime()
        || !idle_owner(app)
        || !selected_verified(app).is_some_and(|(_, source)| offer.source == source)
    {
        return;
    }
    if let Err(failure) = launch(app, offer, path) {
        app.ak820_install_runtime.result = Some(Err(failure));
    }
}

pub(super) fn update_stage(progress: u32, ru: bool) -> &'static str {
    match progress {
        p if cancelling(p) => tr(ru, "Cancelling…", "Отменяем обновление прошивки…"),
        0 => tr(ru, "Verifying firmware files…", "Проверяем файлы прошивки…"),
        1..=4 => tr(ru, "Checking the keyboard…", "Проверяем клавиатуру…"),
        5..=9 => tr(ru, "Preparing the update…", "Готовим обновление…"),
        10 => tr(
            ru,
            "Hold Esc and Left Ctrl for 3 seconds",
            "Удерживайте Esc и левый Ctrl 3 секунды",
        ),
        11..=19 => tr(ru, "Checking the keyboard…", "Проверяем клавиатуру…"),
        20..=89 => tr(ru, "Installing firmware…", "Устанавливаем прошивку…"),
        _ => tr(ru, "Verifying firmware…", "Проверяем прошивку…"),
    }
}

pub(super) fn labeled_value(ui: &mut egui::Ui, caption: &str, value: &str) {
    let font = ResponsiveMetrics::from_ctx(ui.ctx()).settings_control_font_size();
    let response = settings_value_label(ui, egui::RichText::new(value).size(font));
    // The shared list paints its caption directly. Include it with the value
    // for screen readers, especially when both rows contain version numbers.
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{caption} · {value}"))
    });
}

fn device_rows(
    ui: &mut egui::Ui,
    rows: &[(&str, &str)],
    reserve: f32,
    notes: Option<&str>,
    ru: bool,
    status: &mut String,
) -> egui::Rect {
    let m = ResponsiveMetrics::from_ctx(ui.ctx());
    let row_height = ((ui.available_height() - reserve) / rows.len().max(1) as f32)
        .floor()
        .clamp(
            m.settings_control_height() + m.value(4.0),
            m.settings_row_height(),
        );
    let list = allocate_adaptive_settings_list_viewport_with_row_height(
        ui,
        "ak820_device",
        m,
        rows.len(),
        reserve,
        row_height,
    );
    allocate_ui_at_rect(ui, list.content_rect, |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(list.viewport));
        ui.spacing_mut().item_spacing.y = 0.;
        for &(name, value) in &rows[list.first_visible_row..list.last_visible_row] {
            settings_list_row(
                ui,
                list.row_content_width,
                list.row_height,
                name,
                true,
                (list.row_content_width * 0.62).min(m.value(390.0)),
                |ui| {
                    let Some(url) = notes.filter(|_| name == tr(ru, "New firmware", "Новая прошивка"))
                    else {
                        return labeled_value(ui, name, value);
                    };
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let description = tr(ru, "Release notes", "Что нового");
                        let link = ui
                            .link(egui::RichText::new(value).size(m.settings_control_font_size()))
                            .on_hover_text(description);
                        link.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::Link,
                                true,
                                format!("{description} · {value}"),
                            )
                        });
                        if link.clicked() && !crate::app::open_url_in_browser(url) {
                            *status = tr(
                                ru,
                                "Cannot open the browser.",
                                "Не удалось открыть браузер.",
                            )
                            .into();
                        }
                    });
                },
            );
        }
    });
    if list.has_scrollbar {
        paint_floating_scrollbar_handle(
            ui,
            list.track_rect,
            list.handle_height,
            list.scroll_ratio,
            list.track_hovered,
        );
    }
    list.viewport
}

fn result_page(
    app: &mut EntropyApp,
    ui: &mut egui::Ui,
    rect: egui::Rect,
    ru: bool,
    result: Result<(), Failure>,
) {
    let (title, details) = match result {
        Ok(()) => (
            tr(ru, "Firmware updated", "Прошивка обновлена"),
            if app
                .ak820_install_runtime
                .active
                .as_ref()
                .is_some_and(|o| o.effect.reset())
            {
                tr(
                    ru,
                    "Firmware verified. Keyboard settings were reset.",
                    "Прошивка проверена. Настройки клавиатуры сброшены.",
                )
            } else {
                tr(
                    ru,
                    "Firmware verified. Your settings were kept.",
                    "Прошивка проверена. Настройки сохранены.",
                )
            },
        ),
        Err(Failure::Cancelled) => (
            tr(ru, "Firmware update cancelled", "Обновление прошивки отменено"),
            tr(
                ru,
                "Nothing was written to the keyboard.",
                "В память клавиатуры ничего не записано.",
            ),
        ),
        Err(failure) => (
            tr(ru, "Firmware update stopped", "Обновление прошивки остановлено"),
            failure.message(ru),
        ),
    };
    settings_page(ui, rect, title, details, |ui| {
        let m = ResponsiveMetrics::from_ctx(ui.ctx());
        let size = egui::vec2(m.value(152.), m.settings_control_height());
        let escape = !egui::Popup::is_any_open(ui.ctx())
            && !app.modal_or_popup_open(ui.ctx())
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let needs_app = result == Err(Failure::Release(Issue::NewApp));
        let action = if needs_app {
            tr(ru, "About the app", "О приложении")
        } else {
            tr(ru, "Close", "Закрыть")
        };
        if let Err(failure) = result {
            if failure != Failure::Cancelled {
                crate::app::ak820_report_ui::link(ui, ru, super::report_failure(failure));
                ui.add_space(6.0);
            }
        }
        if modern_button(ui, action, size, true).clicked() || escape {
            app.ak820_install_runtime.show_overview();
            if needs_app && !escape {
                app.open_about_entropy_page();
                return;
            }
            app.main_menu_tab = MainMenuTab::Keyboard;
            // A new connection can be offered after a deliberate cancellation
            // or a preflight failure. Never retry a failed USB exchange here.
            if matches!(
                result,
                Ok(()) | Err(Failure::Cancelled | Failure::Release(_))
            ) && !crate::isolated_runtime()
                && app.hid_device.is_none()
            {
                app.connection_failure = None;
                app.start_device_scan();
            }
        }
    });
}

pub(crate) fn show_page(app: &mut EntropyApp, ui: &mut egui::Ui, rect: egui::Rect) {
    let ru = app.app_settings.language == crate::i18n::Language::Russian;
    if let Some(token) = app.ak820_install_runtime.waiting.take() {
        let same = token.since.elapsed() < std::time::Duration::from_secs(5)
            && available_for(app).is_some_and(|offer| Arc::ptr_eq(&offer, &token.offer));
        if same && borrowing(app) {
            app.ak820_install_runtime.waiting = Some(token);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(20));
        } else if same && idle_owner(app) && selected_verified(app).is_some() {
            begin(app, token.path);
        } else {
            app.ak820_install_runtime.result = Some(Err(Failure::Connection));
        }
    }
    if let Some(result) = app.ak820_install_runtime.result {
        return result_page(app, ui, rect, ru, result);
    }
    let progress = app.ak820_install_runtime.progress();
    let waiting = app.ak820_install_runtime.waiting.is_some();
    let lookup = app.keyboard_update_check();
    let issue = lookup
        .and_then(|d| d.result.as_ref()?.as_ref().err())
        .copied();
    let shown = available_for(app).or_else(|| app.ak820_install_runtime.active.clone());
    let source = shown
        .as_ref()
        .map(|offer| offer.source.clone())
        .or_else(|| lookup.map(|d| d.source.clone()))
        .or_else(|| selected_verified(app).map(|(_, source)| source));
    let needs_editor =
        issue == Some(Issue::Current) && source.as_ref().is_some_and(|s| !s.supports_editor());
    let offer = shown.as_ref().map(|o| o.target());
    let effect = shown
        .as_ref()
        .map_or(SettingsEffect::Preserve, |o| o.effect);
    // These are display fixtures only. begin() independently requires a live
    // approved release and a currently verified, bound control handle.
    #[cfg(test)]
    let offer = if app.ak820_install_runtime.simulated_offer {
        Some(tr(ru, "Test build", "Тестовая версия"))
    } else {
        offer.or(app.ak820_install_runtime.target)
    };
    let countdown;
    let (title, subtitle) = match progress {
        Some(p) if cancelling(p) => (update_stage(p, ru), ""),
        Some(10) => {
            let remaining = app
                .ak820_install_runtime
                .worker
                .as_ref()
                .and_then(|w| w.hold.remaining_ms());
            let hint = match remaining {
                Some(0) => tr(ru, "Confirmed", "Подтверждено"),
                Some(ms @ 1..=2999) => {
                    let seconds = ms / 1000;
                    let fraction = ms % 1000 / 100;
                    countdown = if ru {
                        format!("Не отпускайте клавиши · осталось {seconds},{fraction} с")
                    } else {
                        format!("Keep holding · {seconds}.{fraction} s left")
                    };
                    &countdown
                }
                _ => tr(
                    ru,
                    "If you are already holding the keys, release them and press again.",
                    "Если клавиши уже нажаты, отпустите их и нажмите заново.",
                ),
            };
            (update_stage(10, ru), hint)
        }
        Some(p) => (
            update_stage(p, ru),
            tr(
                ru,
                "Keep the keyboard connected",
                "Не отключайте клавиатуру",
            ),
        ),
        None if app.ak820_demo => (
            "AJAZZ AK820",
            tr(ru, "Offline demo", "Демонстрационный режим"),
        ),
        None if offer.is_some() => ("AJAZZ AK820", effect.message(ru)),
        None if source.is_none() => (
            "AJAZZ AK820",
            tr(
                ru,
                "Connect the keyboard via USB to check the firmware version",
                "Подключите клавиатуру по USB, чтобы проверить версию прошивки",
            ),
        ),
        None if needs_editor => (
            "AJAZZ AK820",
            tr(
                ru,
                "Update AK Configurator to edit this keyboard",
                "Для редактирования нужна новая версия AK Configurator",
            ),
        ),
        None if source.as_ref().is_some_and(|s| !s.supports_editor()) => (
            "AJAZZ AK820",
            tr(
                ru,
                "Only firmware updates are available for this version",
                "Доступно только обновление прошивки",
            ),
        ),
        _ => ("AJAZZ AK820", ""),
    };

    settings_page(ui, rect, title, subtitle, |ui| {
        let m = ResponsiveMetrics::from_ctx(ui.ctx());
        let current = source
            .as_ref()
            .map_or(crate::ak820_current::RELEASE, |s| s.tag.as_str())
            .trim_start_matches('v');
        let mut rows = Vec::new();
        if !app.ak820_demo && (offer.is_some() || source.is_some()) {
            rows.push((tr(ru, "Firmware", "Прошивка"), current));
        }
        let limits = crate::ak820_current::limits();
        let layers = limits.layers.to_string();
        let leds = limits.rgb_leds.to_string();
        let macros = limits.macros.to_string();
        if let Some(version) = offer {
            rows.push((
                tr(ru, "New firmware", "Новая прошивка"),
                version.trim_start_matches('v'),
            ));
            if progress.is_some() {
                rows.push((
                    tr(ru, "Settings", "Настройки"),
                    match effect {
                        SettingsEffect::Reset => tr(
                            ru,
                            "Reset · no backward compatibility",
                            "Сброс · нет обратной совместимости",
                        ),
                        SettingsEffect::Unknown => tr(
                            ru,
                            "Reset · compatibility unknown",
                            "Сброс · совместимость неизвестна",
                        ),
                        SettingsEffect::UnsupportedTransfer => tr(
                            ru,
                            "Reset · transfer unavailable",
                            "Сброс · перенос недоступен",
                        ),
                        SettingsEffect::Preserve => tr(ru, "Kept after update", "Сохранятся"),
                    },
                ));
            }
            if shown.as_ref().is_some_and(|o| o.offline) && progress.is_none() {
                rows.push((
                    tr(ru, "Source", "Источник"),
                    tr(ru, "Bundled · offline", "Встроенная версия · без сети"),
                ));
            }
            if let Some(offer) = shown.as_ref().filter(|o| !o.target_editable()) {
                rows.push((
                    if offer.target_update_source_supported() {
                        tr(ru, "Editor", "Редактор")
                    } else {
                        tr(ru, "Editor and later updates", "Редактор и обновления")
                    },
                    tr(
                        ru,
                        "Update the app after installation",
                        "После установки обновите приложение",
                    ),
                ));
            }
            if app.ak820_rgb_scene_running() {
                rows.push((
                    tr(ru, "Lighting", "Подсветка"),
                    tr(ru, "Playback will stop", "Сцена остановится"),
                ));
            }
            if effect.reset() {
                rows.push((
                    tr(ru, "Settings copy", "Копия настроек"),
                    match app.ak820_install_runtime.copy.saved() {
                        Some(true) => tr(ru, "Saved and verified", "Сохранена и проверена"),
                        Some(false) => tr(ru, "Skipped", "Пропущена"),
                        None => tr(ru, "Optional JSON report", "Отчёт JSON по желанию"),
                    },
                ));
            }
        } else if let Some(source) = &source {
            if source.supports_editor() {
                rows.push((tr(ru, "Layers", "Слои"), &layers));
                rows.push((tr(ru, "Macros", "Макросы"), &macros));
                rows.push((tr(ru, "RGB LEDs", "Светодиоды RGB"), &leds));
            }
            rows.push((
                tr(ru, "Firmware updates", "Обновления прошивки"),
                issue
                    .map(|e| e.message(ru))
                    .unwrap_or_else(|| tr(ru, "Checking…", "Проверяем…")),
            ));
        }
        #[cfg(feature = "mcp")]
        if !app.ak820_demo && progress.is_none() && !waiting && source.as_ref().is_some_and(|s| s.supports_editor()) {
            rows.push(("MCP", tr(ru, "Shared editing", "Совместное редактирование")));
        }
        if rows.is_empty() {
            return;
        }
        let retry = offer.is_none() && issue.is_some();
        let notes = shown
            .as_ref()
            .filter(|o| progress.is_none() && !waiting && !o.offline)
            .and_then(|o| ak820_update::release_notes_url(o.target()));
        let viewport = device_rows(
            ui,
            &rows,
            m.value(if offer.is_some() || retry { 72. } else { 18. }),
            notes.as_deref(),
            ru,
            &mut app.status_msg,
        );
        if offer.is_none() && !retry {
            return;
        }
        let size = egui::vec2(m.value(210.).min(viewport.width()), m.settings_control_height());
        let action = fixed_settings_action_bar_rect(viewport, m, size, 1, 0.);
        allocate_ui_at_rect(ui, action, |ui| {
            if retry {
                let needs_app = needs_editor || issue == Some(Issue::NewApp);
                let title = if needs_app {
                    tr(ru, "About the app", "О приложении")
                } else if issue == Some(Issue::Current) {
                    tr(ru, "Check again", "Проверить ещё раз")
                } else {
                    tr(ru, "Retry", "Повторить")
                };
                let icon = if needs_app { crate::ui_icons::Icon::Info } else { crate::ui_icons::Icon::RefreshCw };
                if crate::ui_style::icon_button(ui, icon, title, size, true).clicked() {
                    if needs_app {
                        app.open_about_entropy_page();
                    } else if !crate::isolated_runtime() {
                        app.ak820_install_runtime.discovery = None;
                        app.poll_keyboard_updates(ui.ctx());
                    }
                }
            } else if let Some(p) = progress.filter(|&p| p >= HANDOFF) {
                if !cancelling(p) {
                    ui.add_sized(
                        size,
                        egui::ProgressBar::new(p as f32 / 100.).show_percentage(),
                    );
                }
            } else if progress.is_some() || waiting {
                if modern_button(ui, tr(ru, "Cancel", "Отмена"), size, true).clicked() {
                    app.ak820_install_runtime.cancel();
                }
            } else {
                let ready = ready_for_click(app) && !app.ak820_install_runtime.copy.pending();
                if crate::ui_style::primary_icon_button(
                    ui,
                    crate::ui_icons::Icon::Download,
                    tr(ru, "Update firmware", "Обновить прошивку"),
                    size,
                    ready,
                )
                .clicked()
                {
                    request_update(app);
                }
            }
        });
    });
    choose_copy(app, ui.ctx(), ru);
}

#[cfg(test)]
#[path = "page_test.rs"]
mod ui_tests;
