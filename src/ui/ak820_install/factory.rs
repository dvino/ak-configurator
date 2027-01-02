// SPDX-License-Identifier: GPL-3.0-or-later
//! The factory keyboard has no Vial session. Its one-shot confirmation belongs
//! to the exact package prepared on the worker, never to discovery or MCP.
use super::{copy, page, tr, EntropyApp};
use crate::ak820_install_executor::{cancelling, HANDOFF};
use crate::ak820_update::CopyDecision;
use crate::app::DeviceScanState;
use crate::hid::hid_ak820::oem::{self, Approval, Failure, Presence, Progress, Selection, CONFIRM};
use crate::ui_icons::Icon;
use crate::ui_style::{allocate_ui_at_rect, icon_button, primary_icon_button};
use std::sync::{atomic::Ordering, mpsc, Arc};
use std::time::Duration;

struct Worker {
    progress: Arc<Progress>,
    result: mpsc::Receiver<Result<(), Failure>>,
    prompt: mpsc::Receiver<Approval>,
    approval: Option<Approval>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.progress.cancel();
    }
}

#[derive(Default)]
pub(in crate::app) struct State {
    presence: Presence,
    probe: Option<mpsc::Receiver<Presence>>,
    pending: Option<(Selection, u64)>,
    copy: copy::Flow,
    worker: Option<Worker>,
    result: Option<Result<(), Failure>>,
}

fn available(app: &EntropyApp, ctx: &egui::Context) -> bool {
    app.selected_device.is_none()
        && app.hid_device.is_none()
        && app.layout.is_none()
        && app.device_manager.devices().is_empty()
        && matches!(app.device_scan_state, DeviceScanState::Idle)
        && matches!(
            app.connect_state,
            crate::app::ConnectState::Idle | crate::app::ConnectState::SelectingDevice
        )
        && page::user_actions_available(app)
        && !app.ak820_install_runtime.waiting_for_owner()
        && !app.ak820_rgb_scene_running()
        && !app.hid_write_lifecycle_busy()
        && !app.deferred_exit_has_pending_hid_writes()
        && !crate::app::ak820_offline_files::is_busy(ctx)
        && (cfg!(test) || !crate::isolated_runtime())
}

impl State {
    pub(in crate::app) fn begin_probe(&mut self) -> mpsc::Sender<Presence> {
        let (tx, rx) = mpsc::channel();
        self.probe = Some(rx);
        tx
    }

    pub(in crate::app) fn finish_probe(&mut self, accepted: bool) {
        let received = self.probe.take().and_then(|r| r.try_recv().ok());
        self.presence = if accepted {
            received.unwrap_or_default()
        } else {
            Presence::Absent
        };
    }

    pub(in crate::app) fn active(&self) -> bool {
        self.pending.is_some() || self.busy() || self.result.is_some()
    }

    pub(super) fn busy(&self) -> bool {
        self.worker.is_some()
    }

    pub(in crate::app) fn poll(&mut self, ctx: &egui::Context) {
        let Some(worker) = self.worker.as_mut() else {
            return;
        };
        self.copy.poll(copy::Kind::Factory);
        if let Ok(approval) = worker.prompt.try_recv() {
            worker.approval = Some(approval);
        }
        let result = match worker.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Disconnected) => {
                let stage = worker.progress.stage.load(Ordering::Acquire);
                Err(if cancelling(stage) {
                    Failure::Cancelled
                } else if stage >= HANDOFF {
                    Failure::Unverified
                } else {
                    Failure::Connection
                })
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(50));
                return;
            }
        };
        // A terminal result is sent only after the native handle and lease
        // have been released. Late copy receipts still belong to this dialog.
        self.copy.poll(copy::Kind::Factory);
        self.worker = None;
        self.result = Some(result);
        self.presence = Presence::Absent;
        ctx.request_repaint();
    }

    fn decide(&mut self, app: &EntropyApp, ctx: &egui::Context, decision: CopyDecision) {
        let path = match decision {
            CopyDecision::Cancel => {
                if let Some(worker) = &self.worker {
                    worker.progress.cancel();
                }
                self.pending = None;
                self.copy = copy::Flow::default();
                return;
            }
            CopyDecision::Save(path) => Some(path),
            CopyDecision::Skip => None,
        };
        let Some((selected, generation)) = self.pending.take() else {
            return;
        };
        if generation != app.connection_generation
            || !available(app, ctx)
            || self.presence != Presence::Available(selected.clone())
        {
            self.result = Some(Err(Failure::Changed));
            self.copy = copy::Flow::default();
            return;
        }
        let copy = self.copy.start(path);
        let (tx, result) = mpsc::channel();
        let (ask, prompt) = mpsc::channel();
        let progress = Arc::new(Progress::default());
        let shared = Arc::clone(&progress);
        let wake = ctx.clone();
        let thread = std::thread::Builder::new()
            .name("ak820-first-install".into())
            .spawn(move || {
                let outcome = oem::run(selected, copy, &shared, ask);
                let _ = tx.send(outcome);
                wake.request_repaint_of(egui::ViewportId::ROOT);
            });
        if thread.is_ok() {
            self.worker = Some(Worker {
                progress,
                result,
                prompt,
                approval: None,
            });
        } else {
            self.result = Some(Err(Failure::Connection));
        }
    }

    fn show(&mut self, app: &mut EntropyApp, ui: &mut egui::Ui, ctx: &egui::Context) -> bool {
        if !self.active()
            && (self.presence == Presence::Absent
                || app.ak820_demo
                || app.headless
                || app.layout.is_some())
        {
            return false;
        }
        // A replaced inventory invalidates the question itself. Discard any
        // old choice, even when both keyboards have the same model name.
        if app.pending_file_dialog.is_none() && self.pending.as_ref().is_some_and(|(selection, generation)|
            *generation != app.connection_generation ||
            !matches!(&self.presence, Presence::Available(current) if current == selection))
        {
            self.pending = None;
            self.copy = copy::Flow::default();
            self.result = Some(Err(Failure::Changed));
        }
        let ru = app.app_settings.language == crate::i18n::Language::Russian;
        let area = ui.max_rect();
        let width = (area.width() - 32.).clamp(120., 486.);
        let height = (area.height() - 112.).clamp(108., 316.);
        let rect = egui::Rect::from_center_size(area.center(), egui::vec2(width, height));
        allocate_ui_at_rect(ui, rect, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("factory_install_card")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| self.card(app, ui, ctx, width, ru))
                });
        });
        if self.result.is_none() {
            if let Some(decision) = self.copy.show(app, ctx, ru) {
                self.decide(app, ctx, decision);
                ctx.request_repaint();
            }
        }
        true
    }

    fn card(
        &mut self,
        app: &mut EntropyApp,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        width: f32,
        ru: bool,
    ) {
        ui.set_max_width(width.min(ui.available_width()));
        ui.spacing_mut().item_spacing.y = 9.;
        let button = egui::vec2(ui.available_width().min(315.), 34.);
        let (icon, _) = ui.allocate_exact_size(egui::vec2(36., 36.), egui::Sense::hover());
        Icon::Keyboard.paint(ui, icon.center(), 32., crate::app::app_accent());
        ui.heading("AJAZZ AK820");
        if let Some(result) = self.result {
            ui.label(result_text(result, ru));
            if self.copy.saved() == Some(true) {
                ui.label(tr(
                    ru,
                    "Original firmware saved and checked.",
                    "Заводская прошивка сохранена и проверена.",
                ));
            }
            if matches!(result, Err(Failure::Loader | Failure::Unverified)) {
                recovery_link(ui, ru);
            }
            if primary_icon_button(ui, Icon::Check, tr(ru, "Done", "Готово"), button, true)
                .clicked()
            {
                *self = Self::default();
                app.start_device_scan();
                ctx.request_repaint();
            }
            return;
        }
        if let Some(worker) = &mut self.worker {
            show_worker(worker, self.copy.saved(), ui, button, ru);
            return;
        }
        match &self.presence {
            Presence::Available(selection) => {
                ui.label(tr(ru,
                    "This wired keyboard appears to have its original firmware. The app will check the model before installing.",
                    "Похоже, на проводной клавиатуре стоит заводская прошивка. Приложение проверит модель перед установкой."));
                ui.strong(format!("Main · {}", crate::ak820_current::RELEASE));
                if primary_icon_button(
                    ui,
                    Icon::Download,
                    tr(ru, "Install firmware", "Установить прошивку"),
                    button,
                    available(app, ctx) && self.pending.is_none(),
                )
                .clicked()
                {
                    self.pending = Some((selection.clone(), app.connection_generation));
                    self.copy.ask(copy::Kind::Factory);
                    ctx.request_repaint();
                }
            }
            Presence::Incomplete => {
                ui.label(tr(ru,
                "Cannot identify one factory keyboard. Connect only one wired AK820 directly over USB and check device access.",
                "Не удалось определить одну заводскую клавиатуру. Подключите одну проводную AK820 напрямую по USB и проверьте доступ."));
            }
            Presence::Loader => {
                ui.label(tr(ru,
                "A bootloader is already connected. The app cannot verify the keyboard in this mode. If an installation was interrupted, use the recovery instructions.",
                "Клавиатура уже в загрузчике. В этом режиме приложение не может проверить модель. Если установка прервалась, откройте инструкцию по восстановлению."));
                recovery_link(ui, ru);
            }
            Presence::Absent => return,
        }
        if self.pending.is_none() {
            app.draw_demo_action(ui);
        }
    }
}

fn recovery_url(version: &str, ru: bool) -> String {
    let doc = tr(
        ru,
        "KEYBOARD-UPDATE.md#recovery",
        "ru/KEYBOARD-UPDATE.md#восстановление",
    );
    // The development build still carries beta.1's version, but its published
    // guide predates first installation and has no recovery section.
    let reference = match version {
        "0.2.0-beta.1" => "desktop-dev".to_owned(),
        version => format!("v{version}"),
    };
    format!("https://github.com/dvino/ak-configurator/blob/{reference}/docs/{doc}")
}

fn recovery_link(ui: &mut egui::Ui, ru: bool) {
    ui.label(tr(
        ru,
        "Leave the cable connected. Close other keyboard utilities. Note the last step and the message. Keep firmware and settings files private.",
        "Не отключайте кабель. Закройте другие программы для клавиатуры. Запишите последний шаг и сообщение. Не публикуйте файлы прошивки и настроек.",
    ));
    ui.hyperlink_to(
        tr(ru, "Recovery instructions", "Инструкция по восстановлению"),
        recovery_url(env!("CARGO_PKG_VERSION"), ru),
    );
}

impl EntropyApp {
    pub(in crate::app) fn draw_factory_install(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) -> bool {
        let mut state = std::mem::take(&mut self.ak820_install_runtime.factory);
        let shown = state.show(self, ui, ctx);
        self.ak820_install_runtime.factory = state;
        shown
    }
}
fn show_worker(
    worker: &mut Worker,
    saved: Option<bool>,
    ui: &mut egui::Ui,
    button: egui::Vec2,
    ru: bool,
) {
    let stage = worker.progress.stage.load(Ordering::Acquire);
    if cancelling(stage) {
        ui.label(tr(ru, "Cancelling…", "Отменяем установку…"));
        return;
    }
    if stage == CONFIRM && worker.approval.is_some() && saved.is_some() {
        ui.strong(format!("Main · {}", crate::ak820_current::RELEASE));
        ui.label(if saved == Some(true) {
            tr(
                ru,
                "Original firmware saved and checked.",
                "Заводская прошивка сохранена и проверена.",
            )
        } else {
            tr(
                ru,
                "No copy of the original firmware will be saved.",
                "Копия заводской прошивки не будет сохранена.",
            )
        });
        ui.label(tr(ru,"Installation replaces the original firmware and resets settings. Keep the USB cable connected until verification finishes.",
            "Установка заменит заводскую прошивку и сбросит настройки. Не отсоединяйте USB до конца проверки."));
        if primary_icon_button(
            ui,
            Icon::Download,
            tr(
                ru,
                "Install and reset settings",
                "Установить и сбросить настройки",
            ),
            button,
            true,
        )
        .clicked()
        {
            if let Some(approval) = worker.approval.take() {
                approval.confirm();
            }
        }
    } else {
        let text = match stage {
            0..=6 => tr(
                ru,
                "Reading the original firmware…",
                "Читаем заводскую прошивку…",
            ),
            7 => tr(
                ru,
                "Checking the keyboard and image…",
                "Проверяем клавиатуру и образ…",
            ),
            8..=9 => tr(ru, "Preparing the installation…", "Готовим установку…"),
            10..=19 => tr(
                ru,
                "Rechecking the same keyboard…",
                "Повторно проверяем клавиатуру…",
            ),
            20 => tr(ru, "Checking the bootloader…", "Проверяем загрузчик…"),
            21..=89 => tr(ru, "Installing firmware…", "Устанавливаем прошивку…"),
            _ => tr(
                ru,
                "Reconnecting and verifying the image…",
                "Подключаемся заново и проверяем образ…",
            ),
        };
        ui.label(text);
        ui.add(egui::ProgressBar::new(stage.min(100) as f32 / 100.).desired_width(button.x));
        if stage >= HANDOFF {
            ui.label(tr(
                ru,
                "Keep the USB cable connected.",
                "Не отсоединяйте USB.",
            ));
        }
    }
    if stage < HANDOFF
        && icon_button(ui, Icon::X, tr(ru, "Cancel", "Отмена"), button, true).clicked()
    {
        worker.progress.cancel();
    }
}

fn result_text(result: Result<(), Failure>, ru: bool) -> &'static str {
    match result {
        Ok(())=>tr(ru,"Firmware installed. The complete image and factory settings match the prepared copy.","Прошивка установлена. Весь образ и начальные настройки прошли проверку."),
        Err(Failure::Connection)=>tr(ru,"Cannot open the selected keyboard. Close other keyboard utilities and check USB access.","Не удалось открыть выбранную клавиатуру. Закройте другие программы управления клавиатурой и проверьте доступ по USB."),
        Err(Failure::Cancelled)=>tr(ru,"Installation cancelled before switching to the bootloader.","Установка отменена до перехода в загрузчик."),
        Err(Failure::Capture)=>tr(ru,"Could not verify a complete, stable read. The keyboard was left unchanged.","Не удалось получить полную и неизменную копию. Данные клавиатуры не изменились."),
        Err(Failure::Unsupported)=>tr(ru,"The original image or hardware revision is unsupported. Nothing was written.","Исходный образ или ревизия клавиатуры не поддерживается. Записи не было."),
        Err(Failure::Package)=>tr(ru,"The supplied firmware could not be approved. Nothing was written.","Не удалось проверить встроенную прошивку. Записи не было."),
        Err(Failure::Copy)=>tr(ru,"The file could not be saved and checked. Installation stopped.","Не удалось сохранить и проверить файл. Установка остановлена."),
        Err(Failure::Changed)=>tr(ru,"The device or its contents changed. Nothing was written.","Клавиатура или её данные изменились. Записи не было."),
        Err(Failure::Confirmation)=>tr(ru,"The confirmation expired. Nothing was written.","Время подтверждения истекло. Записи не было."),
        Err(Failure::Loader)=>tr(ru,"Bootloader verification failed before erase. The keyboard may be in bootloader mode. Follow the recovery instructions.","Не удалось проверить загрузчик до стирания. Клавиатура может остаться в загрузчике. Откройте инструкцию по восстановлению."),
        Err(Failure::Unverified)=>tr(ru,"Installation could not be verified. Keep the keyboard connected, keep any original copy and follow the recovery instructions. No automatic retry will run.","Не удалось подтвердить установку. Оставьте клавиатуру подключённой, сохраните исходную копию, если она есть, и откройте инструкцию по восстановлению. Автоповтора не будет."),
    }
}

#[cfg(test)]
#[path = "factory_test.rs"]
mod tests;
