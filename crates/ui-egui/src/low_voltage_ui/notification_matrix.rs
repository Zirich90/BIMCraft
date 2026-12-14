//! A project-wide view of the same links edited in the detection zone properties.
use bimcraft_core::model::{Element, FireZoneKind};
use bimcraft_i18n::msg;
use egui::{Context, Grid, WidgetInfo, WidgetType};
use serde_json::json;

use crate::BimApp;
use crate::lang::t;

impl BimApp {
    pub(crate) fn notification_matrix_window(&mut self, ctx: &Context) {
        if !self.notification_matrix {
            return;
        }
        // A boundary draft contains its own copy of notify until Apply.
        if self.sketch.is_some() {
            self.notification_matrix = false;
            return;
        }
        let model = self.session.model.clone();
        let (sources, targets): (Vec<_>, Vec<_>) = model
            .rare("fire_zone")
            .into_iter()
            .filter_map(|id| {
                let Element::FireZone(z) = model.elements.get(id)? else { return None };
                Some((id, z))
            })
            .partition(|(_, z)| z.kind == FireZoneKind::Detection);
        let mut open = true;
        egui::Window::new(t(msg!("Notification matrix"))).open(&mut open).default_width(480.).scroll([true, true]).show(ctx, |ui| {
            ui.label(t(msg!("Fire in a detection zone → activate notification in the checked zones.")));
            if sources.is_empty() || targets.is_empty() {
                ui.weak(t(msg!("Create a detection zone and a notification zone to assign links.")));
                return;
            }
            Grid::new("notification-matrix").striped(true).spacing([18., 8.]).show(ui, |ui| {
                ui.strong(t(msg!("Detection Zone")));
                for (id, target) in &targets {
                    ui.strong(format!("{} ({id})", target.name));
                }
                ui.end_row();
                for (id, source) in sources {
                    ui.label(format!("{} ({id})", source.name));
                    for &(target_id, target) in &targets {
                        let guid = model.guid(target_id);
                        let mut on = source.notify.contains(&guid);
                        let cell = ui.checkbox(&mut on, "");
                        let label = || format!("{} ({id}) → {} ({target_id})", source.name, target.name);
                        cell.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, label()));
                        if cell.on_hover_text(label()).changed() {
                            let mut changed = source.clone();
                            crate::sketch::zone::set_notification(&mut changed, guid, on);
                            self.run("fire_zone", json!({"id":id,"zone":changed}));
                        }
                    }
                    ui.end_row();
                }
            });
        });
        self.notification_matrix = open;
    }
}
