// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared Save As step. A dismissed picker never chooses Skip or starts a write.
use super::{tr, EntropyApp};
use crate::ak820_update::{CopyDecision, CopyEvent, InstallCopy};
use crate::app::file_browser::{BrowserResult, FileBrowser};
use crate::ui_icons::Icon;
use crate::ui_style::{icon_button, primary_icon_button};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Settings,
    Factory,
}

impl Kind {
    fn suggested(self) -> &'static str {
        match self {
            Self::Settings => "ak820-settings-report.json",
            Self::Factory => "ak820-original.bin",
        }
    }
    fn save_label(self, ru: bool) -> &'static str {
        match self {
            Self::Settings => tr(ru, "Save settings as…", "Сохранить настройки как…"),
            Self::Factory => tr(
                ru,
                "Save original firmware as…",
                "Сохранить заводскую прошивку как…",
            ),
        }
    }
    fn title(self, ru: bool) -> &'static str {
        match self {
            Self::Settings => tr(
                ru,
                "The update will reset your settings",
                "Обновление сбросит настройки",
            ),
            Self::Factory => tr(ru, "Keep the original firmware", "Копия заводской прошивки"),
        }
    }
    fn detail(self, ru: bool) -> &'static str {
        match self {
            Self::Settings => tr(ru,
                "Save a local JSON report so you or an agent can recreate your layout, macros and saved settings. It cannot be imported automatically. Macros may contain private text.",
                "Сохраните отчёт JSON, чтобы вы или агент могли воссоздать раскладку, макросы и настройки. Автоматического переноса нет. В макросах может быть личный текст."),
            Self::Factory => tr(ru,
                "Installing AK820 firmware replaces the original software and settings. You will need this keyboard’s original file to return to factory firmware. Keep the file private.",
                "Установка прошивки AK820 заменит заводскую прошивку и настройки. Для возврата понадобится исходный файл именно этой клавиатуры. Храните его у себя."),
        }
    }
}

struct Prompt {
    kind: Kind,
    picker: Option<FileBrowser>,
    name: String,
    folder: Option<PathBuf>,
    retry: Option<Sender<CopyDecision>>,
    can_save: bool,
}

impl Prompt {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            picker: None,
            name: kind.suggested().into(),
            folder: None,
            retry: None,
            can_save: true,
        }
    }

    fn destination(&self) -> Option<PathBuf> {
        let name = self.name.trim();
        if name.is_empty()
            || Path::new(name).file_name()? != name
            || name.contains(['/', '\\', ':', '\0'])
        {
            return None;
        }
        Some(self.folder.as_ref()?.join(name))
    }

    fn show(
        &mut self,
        app: &mut EntropyApp,
        ctx: &egui::Context,
        ru: bool,
    ) -> Option<CopyDecision> {
        let width = (ctx.content_rect().width() - 48.).clamp(230., 460.);
        let height = (ctx.content_rect().height() - 48.).max(150.);
        let kind = self.kind;
        let mut action = None;
        let modal = egui::Modal::new(egui::Id::unique("ak820_copy_choice")).show(ctx, |ui| {
            ui.set_width(width);
            let button = egui::vec2(width, 36.);
            egui::ScrollArea::vertical().max_height(height).auto_shrink([false,true]).show(ui, |ui| {
                ui.set_width(ui.available_width().min(width));
                ui.heading(kind.title(ru));
                ui.add_space(6.);
                if let Some(browser) = self.picker.as_mut() {
                    let result = browser.show(ui,ru);
                    if let Some(result) = result {
                        self.picker = None;
                        match result {
                            BrowserResult::Selected(path) => action=Some(CopyDecision::Save(path)),
                            BrowserResult::Directory(path) => self.folder=Some(path),
                            BrowserResult::Cancelled => {}
                        }
                        ctx.request_repaint();
                    }
                    return;
                }
                if let Some(folder) = &self.folder {
                    ui.label(folder.to_string_lossy().as_ref());
                    ui.label(tr(ru,"File name","Имя файла"));
                    ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(f32::INFINITY).char_limit(180));
                    let target = self.destination();
                    if primary_icon_button(ui,Icon::Save,tr(ru,"Save","Сохранить"),button,target.is_some()).clicked() {
                        action=target.map(CopyDecision::Save);
                    }
                    if icon_button(ui,Icon::X,tr(ru,"Back","Назад"),button,true).clicked() {
                        self.folder = None;
                    }
                    return;
                }
                if self.retry.is_some() {
                    let text = if self.can_save {
                        tr(ru,"Could not verify the file. Choose a new name in a folder you own or continue without a copy. Existing files are kept.",
                            "Не удалось проверить файл. Выберите новое имя в своей папке или продолжите без копии. Существующие файлы сохранятся.")
                    } else {
                        tr(ru,"The report could not be prepared. You can continue without it or cancel.",
                            "Не удалось подготовить отчёт. Можно продолжить без копии или отменить обновление.")
                    };
                    ui.colored_label(ui.visuals().warn_fg_color, text);
                    ui.add_space(4.);
                }
                ui.label(kind.detail(ru));
                if self.can_save {
                    let hint=if cfg!(target_os="windows"){
                        tr(ru,"Choose a new file in a local folder. Network paths and redirected folders are unsupported.",
                            "Укажите новое имя в локальной папке. Сетевые пути и перенаправленные папки не поддерживаются.")
                    }else{
                        tr(ru,"Choose a new file in your own local folder. Avoid shared folders and symbolic links.",
                            "Укажите новое имя файла в своей локальной папке. Избегайте общих папок и символических ссылок.")
                    };
                    ui.label(egui::RichText::new(hint).size(12.));
                }
                ui.add_space(10.);
                ui.spacing_mut().item_spacing.y = 6.;
                if self.can_save && primary_icon_button(ui,Icon::Save,kind.save_label(ru),button,app.pending_file_dialog.is_none()).clicked(){
                    let root=dirs::home_dir().unwrap_or_else(|| ".".into());
                    self.picker=Some(FileBrowser::save(app,root,kind.suggested(),ctx));
                }
                if icon_button(ui,Icon::ChevronRight,tr(ru,"Continue without a copy","Продолжить без копии"),button,true).clicked(){
                    action=Some(CopyDecision::Skip);
                }
                if icon_button(ui,Icon::X,tr(ru,"Cancel","Отмена"),button,true).clicked(){
                    action=Some(CopyDecision::Cancel);
                }
            });
        });
        if modal.should_close() && app.pending_file_dialog.is_none() {
            if self.picker.take().is_some() || self.folder.take().is_some() {
                ctx.request_repaint();
                return None;
            }
            return Some(CopyDecision::Cancel);
        }
        action
    }
}

#[derive(Default)]
pub(super) struct Flow {
    prompt: Option<Prompt>,
    events: Option<Receiver<CopyEvent>>,
    saved: Option<bool>,
}

impl Flow {
    pub(super) fn ask(&mut self, kind: Kind) {
        *self = Self {
            prompt: Some(Prompt::new(kind)),
            ..Self::default()
        };
    }

    pub(super) fn pending(&self) -> bool {
        self.prompt.is_some()
    }
    pub(super) fn saved(&self) -> Option<bool> {
        self.saved
    }

    pub(super) fn start(&mut self, path: Option<PathBuf>) -> InstallCopy {
        let (copy, events) = InstallCopy::interactive(path);
        *self = Self {
            events: Some(events),
            ..Self::default()
        };
        copy
    }

    pub(super) fn poll(&mut self, kind: Kind) {
        let Some(rx) = &self.events else { return };
        while let Ok(event) = rx.try_recv() {
            match event {
                CopyEvent::Saved => self.saved = Some(true),
                CopyEvent::Skipped => self.saved = Some(false),
                CopyEvent::Failed { can_save, reply } => {
                    self.prompt = Some(Prompt {
                        can_save,
                        retry: Some(reply),
                        ..Prompt::new(kind)
                    });
                }
            }
        }
    }

    /// Return the initial choice to the caller. A retry already has an owner,
    /// so only that worker receives the new path or explicit skip.
    pub(super) fn show(
        &mut self,
        app: &mut EntropyApp,
        ctx: &egui::Context,
        ru: bool,
    ) -> Option<CopyDecision> {
        let decision = self.prompt.as_mut()?.show(app, ctx, ru)?;
        // The owner sets its stop flag before dropping the reply channel.
        if matches!(decision, CopyDecision::Cancel) {
            return Some(decision);
        }
        let prompt = self.prompt.take()?;
        if let Some(tx) = prompt.retry {
            let _ = tx.send(decision);
            return None;
        }
        Some(decision)
    }
}
