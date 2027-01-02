// SPDX-License-Identifier: GPL-3.0-or-later
//! Explicit application update UI; no keyboard or preferences operations.
use super::app_update::verified::{self, Channel, Job, Offer, VerifiedDownload};
use super::{UpdateAsset, UpdateAssetState, UpdateCheckResult, UpdateCheckState, VersionRelation};
use crate::i18n::{tr_catalog, Language};
use crate::ui_style::{
    modern_button, settings_list_row, settings_list_row_with_tooltip,
    settings_switch_sized_stable_interactive, settings_value_label, ResponsiveMetrics,
};

#[derive(Default)]
pub(crate) struct Runtime {
    allow_prereleases: bool,
    check: Option<Job<Option<Offer>>>,
    download: Option<Job<VerifiedDownload>>,
    offer: Option<Offer>,
    downloaded: Option<VerifiedDownload>,
    #[cfg(windows)]
    install_requested: bool,
    error: Option<String>,
    cancelled: bool,
}

fn label(lang: Language, ru: &'static str, en: &'static str) -> &'static str {
    match lang {
        Language::Russian => ru,
        Language::English => en,
    }
}

fn relation(version: &str) -> Option<VersionRelation> {
    let current = semver::Version::parse(env!("CARGO_PKG_VERSION")).ok()?;
    let offered = semver::Version::parse(version).ok()?;
    Some(match offered.cmp_precedence(&current) {
        std::cmp::Ordering::Greater => VersionRelation::UpdateAvailable,
        std::cmp::Ordering::Equal => VersionRelation::UpToDate,
        std::cmp::Ordering::Less => VersionRelation::DevelopmentBuild,
    })
}

impl Runtime {
    #[cfg(windows)]
    pub(crate) fn take_install_request(&mut self) -> bool {
        std::mem::take(&mut self.install_requested)
    }

    #[cfg(windows)]
    pub(crate) fn report_unsaved_edits(&mut self, lang: Language) {
        self.error = Some(label(
            lang,
            "Сохраните изменения проекта или подсветки перед установкой обновления и повторите попытку.",
            "Save your project or lighting changes before installing the update and try again.",
        ).into());
    }

    #[cfg(windows)]
    pub(crate) fn launch_installer(&mut self, lang: Language, blocked: bool) -> bool {
        let Some(download) = &mut self.downloaded else { return false };
        if blocked {
            self.error = Some(label(lang, "Завершите текущую операцию и повторите попытку.", "Finish the current operation and try again.").into());
            return false;
        }
        if let Err(error) = download.launch(lang) {
            self.error = Some(error);
            return false;
        }
        self.downloaded = None;
        true
    }

    pub(super) fn report_operation(&self) -> Option<crate::ak820_report::Operation> {
        use crate::ak820_report::Operation;
        if self.busy() {
            Some(Operation::running("application_update"))
        } else {
            self.error
                .as_ref()
                .map(|_| Operation::failed("application_update", "operation_failed"))
        }
    }

    pub(crate) fn busy(&self) -> bool {
        self.check.is_some() || self.download.is_some()
    }

    fn cancel(&mut self) {
        // Dropping jobs signals cancellation. A worker may finish an outstanding
        // HTTP read, but it has no installation or keyboard access.
        self.check = None;
        self.download = None;
        self.cancelled = true;
    }

    fn finish_check(
        &mut self,
        summary: &mut UpdateCheckState,
        result: Result<Option<Offer>, String>,
    ) {
        match result {
            Ok(None) => {
                self.reset_selection(summary);
                *summary = UpdateCheckState::PrereleasesOnly;
            }
            Ok(Some(offer)) => {
                if let Some(relation) = relation(&offer.version) {
                    *summary = UpdateCheckState::Ready(UpdateCheckResult {
                        latest_version: offer.tag.clone(),
                        #[cfg(test)]
                        release_url: offer.release_url.clone(),
                        platform_label: super::current_platform_label(),
                        asset: UpdateAssetState::Available(UpdateAsset {
                            name: offer.name.clone(),
                            url: offer.asset_url().to_owned(),
                        }),
                        relation,
                    });
                    self.offer = Some(offer);
                } else {
                    let error = "Invalid application version".to_owned();
                    *summary = UpdateCheckState::Failed(error.clone());
                    self.error = Some(error);
                }
            }
            Err(error) => {
                *summary = UpdateCheckState::Failed(error.clone());
                self.error = Some(error);
            }
        }
    }

    pub(crate) fn poll(&mut self, summary: &mut UpdateCheckState) {
        if let Some(result) = self.check.as_ref().and_then(Job::poll) {
            self.check = None;
            self.finish_check(summary, result);
        }
        if let Some(result) = self.download.as_ref().and_then(Job::poll) {
            self.download = None;
            match result {
                Ok(download) => self.downloaded = Some(download),
                Err(error) => self.error = Some(error),
            }
        }
    }

    fn reset_selection(&mut self, summary: &mut UpdateCheckState) {
        *summary = UpdateCheckState::Idle;
        self.cancel();
        self.offer = None;
        self.downloaded = None;
        self.error = None;
        self.cancelled = false;
    }

    pub(crate) fn draw(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        summary: &mut UpdateCheckState,
        offline: bool,
    ) {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        let metrics = ResponsiveMetrics::from_ctx(ui.ctx());
        let width = ui.available_width();
        let height = metrics.settings_control_height() + metrics.value(12.0);
        let busy = self.busy();
        let current = if offline {
            label(lang, "Офлайн-демо", "Offline demo").to_owned()
        } else if self.download.is_some() {
            label(lang, "Проверяем файл…", "Verifying file…").to_owned()
        } else if self.check.is_some() {
            tr_catalog(lang, "about.checking").to_owned()
        } else if self.downloaded.is_some() {
            if cfg!(windows) {
                label(lang, "Установщик проверен", "Installer verified").to_owned()
            } else {
                label(lang, "Архив проверен", "Archive verified").to_owned()
            }
        } else if self.cancelled {
            label(lang, "Отменено", "Cancelled").to_owned()
        } else {
            super::about_device_ui::app_update_summary(lang, summary)
        };
        let mut prereleases = self.allow_prereleases;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            settings_list_row_with_tooltip(
                ui,
                width,
                height,
                tr_catalog(lang, "about.app_updates"),
                true,
                Some(tr_catalog(lang, "about.app_updates_tip")),
                width * 0.55,
                |ui| {
                    settings_value_label(
                        ui,
                        egui::RichText::new(current).size(metrics.settings_control_font_size()),
                    );
                },
            );
            if !offline {
                let caption = label(lang, "Показывать бета-версии", "Include prereleases");
                settings_list_row(
                    ui,
                    width,
                    height,
                    caption,
                    !busy,
                    metrics.value(70.0),
                    |ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let response = settings_switch_sized_stable_interactive(
                                ui,
                                "app_prereleases",
                                &mut prereleases,
                                egui::vec2(metrics.value(46.0), metrics.value(24.0)),
                                !busy,
                            );
                            response.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::Role::CheckBox,
                                    !busy,
                                    prereleases,
                                    caption,
                                )
                            });
                        });
                    },
                );
            }
        });
        if offline {
            return;
        }
        if self.allow_prereleases != prereleases {
            self.allow_prereleases = prereleases;
            self.reset_selection(summary);
        }
        ui.add_space(metrics.value(14.0));
        let button = |ui: &mut egui::Ui, caption: &str| {
            modern_button(
                ui,
                caption,
                egui::vec2(
                    metrics.value(200.0).min(width),
                    metrics.settings_control_height(),
                ),
                true,
            )
            .clicked()
        };
        if busy {
            if button(ui, label(lang, "Отмена", "Cancel")) {
                self.cancel();
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        } else if let Some(download) = &self.downloaded {
            let path = download.path.display().to_string();
            ui.label(&path);
            if button(ui, label(lang, "Скопировать путь", "Copy path")) {
                ui.ctx().copy_text(path);
            }
            ui.label(download.installer_instructions(lang));
            #[cfg(windows)]
            if button(ui, label(lang, "Закрыть и установить", "Quit and install")) {
                self.install_requested = true;
                ui.ctx().request_repaint();
            }
        } else if let Some(offer) = self
            .offer
            .as_ref()
            .filter(|offer| relation(&offer.version) == Some(VersionRelation::UpdateAvailable))
        {
            if button(
                ui,
                label(lang, "Скачать и проверить", "Download and verify"),
            ) {
                self.error = None;
                self.cancelled = false;
                self.download = Some(verified::start_download(offer.clone()));
            }
        } else if button(ui, label(lang, "Проверить обновления", "Check for updates"))
        {
            self.reset_selection(summary);
            self.check = Some(verified::start_check(if self.allow_prereleases {
                Channel::IncludePrereleases
            } else {
                Channel::Stable
            }));
        }
        if let Some(offer) = &self.offer {
            ui.collapsing(label(lang, "О версии", "Release details"), |ui| {
                ui.label(&offer.tag);
                ui.label(format!(
                    "{} · {:.1} MiB",
                    offer.name,
                    offer.size as f64 / 1_048_576.0
                ));
                ui.label(format!("SHA-256: {}", offer.sha256));
                if ui
                    .link(label(lang, "Что нового", "Release notes"))
                    .clicked()
                    && !super::open_url_in_browser(&offer.release_url)
                {
                    self.error = Some(
                        label(
                            lang,
                            "Не удалось открыть браузер.",
                            "Cannot open the browser.",
                        )
                        .to_owned(),
                    );
                }
            });
        }
        if let Some(error) = &self.error {
            ui.colored_label(
                ui.visuals().error_fg_color,
                label(
                    lang,
                    "Не удалось завершить операцию.",
                    "Could not complete the operation.",
                ),
            );
            super::ak820_report_ui::link(
                ui,
                lang == Language::Russian,
                crate::ak820_report::Operation::failed("application_update", "operation_failed"),
            );
            ui.collapsing(
                label(lang, "Подробности ошибки", "Error details"),
                |ui| {
                    ui.label(error);
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_ui_defaults_to_no_network_no_prereleases_and_no_download() {
        let mut state = Runtime::default();
        let mut summary = UpdateCheckState::Idle;
        state.poll(&mut summary);
        assert!(!state.busy());
        assert!(!state.allow_prereleases);
        assert!(state.offer.is_none());
        assert!(state.downloaded.is_none());
        assert!(matches!(summary, UpdateCheckState::Idle));
    }

    #[test]
    fn stable_without_a_release_has_a_localized_status_and_no_offer() {
        let mut state = Runtime::default();
        let mut summary = UpdateCheckState::Idle;
        state.finish_check(&mut summary, Ok(None));
        assert!(matches!(summary, UpdateCheckState::PrereleasesOnly));
        assert!(state.error.is_none() && state.offer.is_none() && !state.busy());
        for (lang, expected) in [
            (Language::Russian, "Стабильных версий пока нет"),
            (Language::English, "No stable release yet"),
        ] {
            assert_eq!(
                super::super::about_device_ui::app_update_summary(lang, &summary),
                expected
            );
        }
        state.reset_selection(&mut summary);
        assert!(matches!(summary, UpdateCheckState::Idle));
        state.finish_check(&mut summary, Err("offline".to_owned()));
        assert!(matches!(summary, UpdateCheckState::Failed(_)));
        assert_eq!(state.error.as_deref(), Some("offline"));
    }

    #[test]
    fn update_section_keeps_long_paths_and_failures_inside_small_viewports() {
        for lang in [Language::Russian, Language::English] {
            let ctx = egui::Context::default();
            let mut state = Runtime {
                error: Some("Network unavailable. ".repeat(25)),
                downloaded: Some(VerifiedDownload::new(std::path::PathBuf::from("/long-cache-path/".repeat(15)))),
                ..Default::default()
            };
            let mut clip = egui::Rect::NOTHING;
            for _ in 0..3 {
                let _ = crate::app::discard_texture_deltas(ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800.0, 500.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("verified_app_update")
                            .show(ui, |ui| {
                                clip = ui.clip_rect();
                                state.draw(ui, lang, &mut UpdateCheckState::Idle, false);
                            });
                    },
                ));
            }
            assert!(clip.width() <= 800.0 && clip.height() <= 500.0, "{clip:?}");
            assert!(clip.is_positive());
            assert!(!state.busy());
        }
    }
}
