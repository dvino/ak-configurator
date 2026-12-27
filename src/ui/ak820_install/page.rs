// SPDX-License-Identifier: GPL-3.0-or-later
//! Device details and one in-place action when an approved update exists.
use super::*;
use crate::ak820::ImageContract;
use crate::ak820_install_executor::{cancelling, HANDOFF};
use crate::ak820_update::Availability;
use crate::ui_style::{
    allocate_ui_at_rect, modern_button, modern_primary_button_with_font,
    paint_floating_scrollbar_handle, settings_list_row, settings_value_label, ResponsiveMetrics,
};

fn available_for(app: &EntropyApp) -> Availability {
    if app.ak820_demo {
        return Availability::Connect;
    }
    let image = app.ak820_display_image();
    ak820_update::availability(image, &app.app_settings.ak820_release_observation)
}
pub(crate) fn update_available(app: &EntropyApp) -> bool {
    matches!(available_for(app), Availability::Available(_))
}

fn selected_verified(app: &EntropyApp) -> Option<(crate::device::Device, ImageContract)> {
    if app.ak820_demo || app.headless || !matches!(app.connect_state, ConnectState::Idle) {
        return None;
    }
    let device = app.device_manager.devices().get(app.selected_device?)?;
    if !device.is_ak820() || device.path.is_empty() || device.instance_token.is_empty() {
        return None;
    }
    let hid = app.hid_device.as_ref()?.as_vial()?;
    if !hid.is_bound_to(device) || !hid.ak820_editing_ready() {
        return None;
    }
    let image = hid.ak820_image()?;
    if image != ImageContract::Beta6 || !hid.ak820_control_session() {
        return None;
    }
    Some((device.clone(), image))
}

fn idle_owner(app: &EntropyApp) -> bool {
    let runtime = &app.ak820_install_runtime;
    !app.ak820_demo
        && !app.headless
        && matches!(app.connect_state, ConnectState::Idle)
        && !runtime.owns_hid()
        && !app.ak820_rgb_scene_running()
        && app.pending_layer_name_writes.is_empty()
        && app.pending_universal_geometry.is_none()
        && !app.hid_write_lifecycle_busy()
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
        && !app.exit_after_hid_write
}

fn begin(app: &mut EntropyApp) {
    let Availability::Available(version) = available_for(app) else {
        return;
    };
    if crate::isolated_runtime() || !idle_owner(app) || selected_verified(app).is_none() {
        return;
    }
    if let Err(failure) = launch(app, version) {
        app.ak820_install_runtime.result = Some(Err(failure));
    }
}

pub(super) fn update_stage(progress: u32, ru: bool) -> &'static str {
    match progress {
        p if cancelling(p) => tr(ru, "Cancelling…", "Отменяем обновление…"),
        0..=4 => tr(ru, "Checking the keyboard…", "Проверяем клавиатуру…"),
        5..=9 => tr(ru, "Saving the backup…", "Сохраняем резервную копию…"),
        10 => tr(
            ru,
            "Hold Esc and Left Ctrl for 3 seconds",
            "Удерживайте Esc и левый Ctrl 3 секунды",
        ),
        11..=19 => tr(ru, "Checking the keyboard…", "Проверяем клавиатуру…"),
        20..=89 => tr(ru, "Installing the update…", "Устанавливаем обновление…"),
        _ => tr(ru, "Verifying the update…", "Проверяем обновление…"),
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

fn device_rows(ui: &mut egui::Ui, rows: &[(&str, &str)], reserve: f32) -> egui::Rect {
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
                |ui| labeled_value(ui, name, value),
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
            tr(ru, "Keyboard updated", "Клавиатура обновлена"),
            tr(
                ru,
                "The firmware and your settings were verified.",
                "Прошивка и настройки проверены.",
            ),
        ),
        Err(Failure::Cancelled) => (
            tr(ru, "Update cancelled", "Обновление отменено"),
            tr(
                ru,
                "Nothing was written to the keyboard.",
                "В память клавиатуры ничего не записано.",
            ),
        ),
        Err(failure) => (
            tr(ru, "Update stopped", "Обновление остановлено"),
            failure.message(ru),
        ),
    };
    settings_page(ui, rect, title, details, |ui| {
        let m = ResponsiveMetrics::from_ctx(ui.ctx());
        let size = egui::vec2(m.value(152.), m.settings_control_height());
        if modern_button(ui, tr(ru, "Close", "Закрыть"), size, true).clicked() {
            app.ak820_install_runtime.show_overview();
            app.main_menu_tab = MainMenuTab::Keyboard;
        }
    });
}

pub(crate) fn show_page(app: &mut EntropyApp, ui: &mut egui::Ui, rect: egui::Rect) {
    let ru = app.app_settings.language == crate::i18n::Language::Russian;
    if let Some(token) = app.ak820_install_runtime.waiting_for_indicator.take() {
        if app.ak820_os_indicator_owns_hid() && token.same_selection(app) {
            app.ak820_install_runtime.waiting_for_indicator = Some(token);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(20));
        } else if token.returned(app)
            && idle_owner(app)
            && selected_verified(app).is_some()
            && update_available(app)
        {
            begin(app);
        } else {
            app.ak820_install_runtime.result = Some(Err(Failure::Connection));
        }
    }
    if let Some(result) = app.ak820_install_runtime.result {
        return result_page(app, ui, rect, ru, result);
    }
    let progress = app.ak820_install_runtime.progress();
    let waiting = app.ak820_install_runtime.waiting_for_indicator.is_some();
    let state = available_for(app);
    let offer = match state {
        Availability::Available(version) => Some(version),
        _ => app.ak820_install_runtime.target,
    };
    // These are display fixtures only. begin() independently requires a live
    // approved release and a currently verified, bound control handle.
    #[cfg(test)]
    let offer = if app.ak820_install_runtime.simulated_offer {
        Some(tr(ru, "Test build", "Тестовая версия"))
    } else {
        offer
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
        None if state == Availability::Connect => (
            "AJAZZ AK820",
            tr(
                ru,
                "Connect the keyboard via USB to check the version",
                "Подключите клавиатуру по USB, чтобы проверить версию",
            ),
        ),
        None if state == Availability::Unsupported => (
            "AJAZZ AK820",
            tr(
                ru,
                "This build only supports beta.6",
                "Эта сборка поддерживает только beta.6",
            ),
        ),
        _ => ("AJAZZ AK820", ""),
    };

    settings_page(ui, rect, title, subtitle, |ui| {
        let m = ResponsiveMetrics::from_ctx(ui.ctx());
        let current = crate::ak820_current::RELEASE.trim_start_matches('v');
        let mut rows = Vec::new();
        if !app.ak820_demo
            && (offer.is_some()
                || !matches!(state, Availability::Connect | Availability::Unsupported))
        {
            rows.push((tr(ru, "Firmware", "Прошивка"), current));
        }
        let limits = crate::ak820_current::limits();
        let layers = limits.layers.to_string();
        let leds = limits.rgb_leds.to_string();
        let macros = limits.macros.to_string();
        if let Some(version) = offer {
            rows.push((
                tr(ru, "New version", "Новая версия"),
                version.trim_start_matches('v'),
            ));
            rows.push((
                tr(ru, "Settings", "Настройки"),
                tr(ru, "Kept after update", "Сохранятся"),
            ));
            rows.push((
                tr(ru, "Backup", "Резервная копия"),
                if progress.is_some_and(|p| p >= 10 && !cancelling(p)) {
                    tr(ru, "Saved and verified", "Сохранена и проверена")
                } else {
                    tr(ru, "Automatic", "Создаётся автоматически")
                },
            ));
        } else if !matches!(state, Availability::Unsupported) {
            rows.push((tr(ru, "Layers", "Слои"), &layers));
            rows.push((tr(ru, "Macros", "Макросы"), &macros));
            rows.push((tr(ru, "RGB LEDs", "Светодиоды RGB"), &leds));
            match state {
                Availability::NoUpdate => rows.push((
                    tr(ru, "Updates", "Обновления"),
                    tr(ru, "No updates available", "Нет доступных обновлений"),
                )),
                Availability::Withdrawn => rows.push((
                    tr(ru, "Updates", "Обновления"),
                    tr(ru, "Release withdrawn", "Версия отозвана"),
                )),
                _ => {}
            }
        }
        if rows.is_empty() {
            return;
        }
        let viewport = device_rows(ui, &rows, m.value(if offer.is_some() { 72. } else { 18. }));
        if offer.is_none() {
            return;
        }
        let size = egui::vec2(m.value(150.), m.settings_control_height());
        let action = fixed_settings_action_bar_rect(viewport, m, size, 1, 0.);
        allocate_ui_at_rect(ui, action, |ui| {
            if let Some(p) = progress.filter(|&p| p >= HANDOFF) {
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
                let loan = app.wait_for_indicator().filter(|_| !app.key_override_dirty);
                let ready = loan.is_some() || (idle_owner(app) && selected_verified(app).is_some());
                if modern_primary_button_with_font(
                    ui,
                    tr(ru, "Update", "Обновить"),
                    size,
                    size.x,
                    m.settings_control_font_size(),
                    ready,
                )
                .clicked()
                {
                    if let Some(token) = loan {
                        app.ak820_install_runtime.waiting_for_indicator = Some(token);
                    } else {
                        begin(app);
                    }
                }
            }
        });
    });
}

#[cfg(test)]
#[path = "page_test.rs"]
mod ui_tests;
