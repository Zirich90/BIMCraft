//! Focus controls for the existing spatial run tool. No separate model or placement commands.
use super::{BimApp, Model, Tool, t};
use crate::Sheet;
use bimcraft_core::view3d::P3;
use bimcraft_i18n::msg;
use egui::{Painter, Pos2, Ui};

impl BimApp {
    pub(super) fn spatial_controls(&mut self, ui: &mut Ui) -> bool {
        let Tool::Run(category @ ("wire" | "cablecarrier"), _) = self.tool else { return false };
        if self.sheet != Sheet::View3D || self.sketch.is_some() || self.note_edit.is_some() {
            return false;
        }
        let model = self.session.model.clone();
        let current = self.placement_level();
        let levels = model.levels();
        ui.horizontal(|ui| {
            ui.label(t(msg!("Work Level")));
            egui::ComboBox::from_id_salt("focus-run-level")
                .selected_text(levels.iter().find(|(i, _)| Some(*i) == current).map_or("—", |(_, l)| l.name.as_str()))
                .show_ui(ui, |ui| {
                    for (i, l) in levels {
                        if ui.selectable_label(Some(i) == current, &l.name).clicked() && Some(i) != current {
                            self.work_level = Some(model.guid(i));
                            self.set_tool(Tool::Run(category, None));
                        }
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            for (axis, label) in [(2, "XY"), (1, "XZ"), (0, "YZ"), (3, t(msg!("Free 3D")))] {
                let active = if self.free_run_3d { axis == 3 } else { self.work_axis == axis };
                if ui.selectable_label(active, label).clicked() && !active {
                    self.set_tool(Tool::Run(category, None));
                    self.free_run_3d = axis == 3;
                    self.work_axis = axis.min(2);
                    self.run_vertical = false;
                }
            }
        });
        if !self.free_run_3d && self.work_axis == 2 {
            ui.horizontal_wrapped(|ui| self.run_options(ui, category));
            ui.weak(t(msg!("Ctrl snaps to axes, midpoints and crossings. Shift locks direction.")));
            let start = model.units.parse(&self.beam_offset);
            let end = if self.run_end_offset.trim().is_empty() { start } else { model.units.parse(&self.run_end_offset) };
            if start.is_none() || end.is_none() || self.run_vertical && start == end {
                ui.colored_label(ui.visuals().warn_fg_color, t(msg!("Check both heights. A riser needs different heights.")));
            }
        } else {
            if self.free_run_3d {
                ui.weak(t(msg!("Pick a face or a device. Shift locks the dominant axis.")));
                ui.horizontal(|ui| {
                    ui.label(t(msg!("Fallback height")));
                    ui.add(egui::TextEdit::singleline(&mut self.beam_offset).desired_width(85.));
                });
            } else {
                ui.horizontal(|ui| {
                    ui.label(if self.work_axis == 0 { "X" } else { "Y" });
                    if ui.add(egui::TextEdit::singleline(&mut self.work_coordinate).desired_width(95.)).changed() {
                        self.set_tool(Tool::Run(category, None));
                    }
                    ui.label(model.units.name());
                });
                if model.units.parse(&self.work_coordinate).is_none() {
                    ui.colored_label(ui.visuals().warn_fg_color, t(msg!("Plane Coordinate")));
                }
            }
            ui.checkbox(&mut self.chain, t("Chain"));
            if category == "wire" {
                crate::low_voltage_ui::system_combo(ui, "new-wire-system", &mut self.wire_system, msg!("Infer from Model"));
            }
        }
        if let Tool::Run(_, Some(_)) = self.tool {
            if ui.button(t(msg!("Finish chain"))).clicked() {
                self.set_tool(Tool::Run(category, None));
            }
        } else if category == "wire" && (self.free_run_3d || self.work_axis == 2) && !self.run_vertical {
            ui.weak(t(msg!("Click a device to choose a free terminal.")));
        }
        true
    }
}
pub(crate) fn dimensions(p: &Painter, m: &Model, at: Pos2, a: P3, b: P3, length: f64) {
    let dz = b[2] - a[2];
    let mut text = format!("L  {}", m.units.with_unit(length));
    if dz.abs() > bimcraft_core::model::TOL {
        text.push_str(&format!("   ΔZ  {}{}", if dz > 0. { "+" } else { "" }, m.units.with_unit(dz)));
    }
    crate::canvas::tag(p, at + egui::vec2(14., 12.), egui::Align2::LEFT_TOP, text);
}
pub(crate) fn distance(a: P3, b: P3) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}
