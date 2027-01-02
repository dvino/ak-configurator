use super::*;

impl EntropyApp {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn draw_bluetooth_reconnect_status(&mut self, ctx: &egui::Context) {
        let Some(device_name) = self.bluetooth_reconnect_display_name().map(str::to_owned) else {
            return;
        };
        let lang = self.app_settings.language;
        let text = crate::i18n::tr_catalog_format(
            lang,
            "connection.reconnecting",
            &[("device", &device_name)],
        );

        egui::Area::new(egui::Id::unique("bluetooth_reconnect_status"))
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -22.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                top_dropdown_frame(self.dark_mode).show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.add(
                            egui::Spinner::new()
                                .size(16.0)
                                .color(app_muted_text(self.dark_mode)),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(text)
                                .size(13.0)
                                .color(app_muted_text(self.dark_mode)),
                        );
                        ui.add_space(8.0);
                        if crate::ui_style::modern_button(
                            ui,
                            crate::i18n::tr_catalog(lang, "connection.choose_another_device"),
                            egui::vec2(132.0, 30.0),
                            true,
                        )
                        .clicked()
                        {
                            self.cancel_bluetooth_reconnect_for_device_selection();
                            ctx.request_repaint();
                        }
                    });
                });
            });
    }

    pub(super) fn draw_layout(
        &mut self,
        ui: &mut egui::Ui,
        layout: &KeyboardLayout,
        ctx: &egui::Context,
    ) {
        self.application_layout_editor_active = self.application_layouts_supported();
        let application_layout = self
            .application_layout_editor_active
            .then(|| self.application_layout_rendered_copy(layout));
        let layout = application_layout.as_ref().unwrap_or(layout);
        let viewport = ui.max_rect();
        let avail = viewport.size();
        // This reserve belongs only to the Layout tab's application selector.
        // Config/Advanced use their own shared navigation-to-content spacing.
        let application_layout_settings_reserve_h = if self.application_layout_editor_active {
            58.0
        } else {
            0.0
        };
        let application_layout_selector_h = if self.show_main_menu_application_layout_switcher() {
            application_layout_settings_reserve_h
        } else {
            0.0
        };
        let layout_top_reserved_h = LAYOUT_TOP_RESERVED_H
            + application_layout_selector_h
            + if self.main_menu_reserves_battery_status_space() {
                layout_layer_switcher::MAIN_MENU_BATTERY_RESERVED_H
            } else {
                0.0
            };
        let responsive = crate::ui_style::ResponsiveViewport::new(avail);
        let ak_editor = self.keycode_picker.ak820_profile && !self.application_layout_editor_active;
        let main_tabs_h = 32.0_f32;
        let layer_bar_h = if ak_editor && responsive.compact() { 36.0 } else { 68.0 };
        let top_base_y = viewport.top() + 6.0;
        // Fit against the actual remaining logical area. Egui has already applied zoom.
        let fit_viewport = if ak_editor {
            let top = if responsive.compact() {
                let layer_center = 6.0 + main_tabs_h + 4.0 + layer_bar_h / 2.0;
                let row_bottom = layer_center + if self.editing_layer.is_some() { 26.0 } else { 18.0 };
                if self.main_menu_reserves_battery_status_space() { row_bottom.max(layer_center + 52.0) } else { row_bottom }
            } else { layout_top_reserved_h.max(6.0 + main_tabs_h + 24.0 + layer_bar_h) };
            egui::Rect::from_min_max(
                egui::pos2(viewport.left(), (viewport.top() + top).min(viewport.bottom())),
                egui::pos2(viewport.right(), (viewport.bottom() - responsive.footer_height()).max((viewport.top() + top).min(viewport.bottom()))),
            )
        } else { viewport };
        let mut geometry = layout_geometry_with_reserved_and_filter(
            ui.ctx(),
            layout,
            fit_viewport,
            LayoutFit {
                ui_scale: if ak_editor { 1.0 } else { clamp_ui_scale(self.app_settings.ui_scale) },
                top_reserved: if ak_editor { 0.0 } else { layout_top_reserved_h },
                bottom_reserved: if ak_editor { 0.0 } else { LAYOUT_BOTTOM_RESERVED_H },
                fit_margin: if ak_editor { 16.0 } else { LAYOUT_FIT_MARGIN },
                max_scale_override: None,
            },
            |key| {
                Self::layout_key_visible(
                    &self.module_settings,
                    layout,
                    key,
                    self.layout_options_value,
                )
            },
            |encoder| {
                Self::encoder_layout_condition_visible(layout, encoder, self.layout_options_value)
                    && Self::module_settings_encoder_visible(
                        &self.module_settings,
                        layout,
                        encoder.encoder_idx,
                    )
                    && Self::encoder_visibility_allows(
                        layout,
                        encoder.encoder_idx,
                        &self.encoder_visibility,
                    )
                    && !Self::module_settings_encoder_has_press_key(
                        &self.module_settings,
                        layout,
                        encoder.encoder_idx,
                    )
            },
        );
        if ak_editor {
            geometry.padding = geometry.padding.min(geometry.unit * 0.045);
        }
        let offset_x = geometry.offset_x;
        let offset_y = geometry.offset_y;
        let unit = geometry.unit;
        let padding = geometry.padding;
        self.last_layout_geometry = Some((offset_x, offset_y, unit, padding));

        if self.draw_layout_chrome(
            ui,
            layout,
            ctx,
            top_base_y,
            main_tabs_h,
            layer_bar_h,
            viewport,
        ) {
            return;
        }

        #[cfg(not(target_arch = "wasm32"))]
        let editable = self
            .hid_device
            .as_ref()
            .and_then(|session| session.ak820_failure())
            .is_none();
        #[cfg(target_arch = "wasm32")]
        let editable = true;
        ui.add_enabled_ui(editable, |ui| {
            self.draw_layout_keyboard_canvas(ui, layout, ctx, avail, geometry);
        });
    }

}
