//! On-demand review. A model edit invalidates both the list and plan marker.
use super::{BimApp, Tool, t};
use crate::{Sheet, settings::Interface};
use bimcraft_core::{
    geom::P2,
    ids::{Guid, Id},
    low_voltage::carrier_clashes::{Hit, check},
};
use bimcraft_i18n::msg;
use egui::{Align2, Color32, Painter, Stroke, Ui, vec2};
use std::sync::Arc;

#[derive(Clone)]
struct Review {
    revision: Guid,
    id: Id,
    results: Arc<Result<Vec<Hit>, String>>,
    active: usize,
}
fn slot() -> egui::Id {
    egui::Id::new("focus-carrier-clashes")
}

impl BimApp {
    fn clash_location(&self, hit: &Hit) -> String {
        if crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
            format!("№{} · Z {}", hit.obstacle, super::localized_length(self.session.model.units, hit.at[2]))
        } else {
            format!("№{} · Z {:.0} mm", hit.obstacle, hit.at[2])
        }
    }

    pub(super) fn carrier_clash_panel(&mut self, ui: &mut Ui, id: Id) {
        let rev = self.session.revision();
        let mut review = ui.data(|d| d.get_temp::<Review>(slot())).filter(|r| r.id == id && r.revision == rev);
        let check_button = ui.button(t(msg!("Check carrier clashes")));
        if check_button.clicked() {
            if self.compact_carrier(ui, id) {
                check_button.scroll_to_me(Some(egui::Align::Min));
            }
            let r = Review { revision: rev, id, results: Arc::new(check(&self.session.model, &[id])), active: 0 };
            ui.data_mut(|d| d.insert_temp(slot(), r.clone()));
            review = Some(r);
        }
        let Some(mut r) = review else { return };
        let results = r.results.clone();
        match results.as_ref() {
            Err(err) => {
                ui.colored_label(ui.visuals().warn_fg_color, err);
            }
            Ok(hits) if hits.is_empty() => {
                ui.label(t(msg!("No structural clashes found")));
            }
            Ok(hits) => {
                if let Some(run) = self.session.model.run_of(id)
                    && run.mount.is_none()
                    && !self.session.model.is_pinned(id)
                    && let Some(level) = self.session.model.elements.id(run.level)
                    && ui.button(t(msg!("Preview bypass"))).clicked()
                {
                    if self.plan_level() != Some(level) {
                        self.open_sheet(Sheet::Plan(level));
                    }
                    self.selection = vec![id];
                    self.start_ortho(level, true, true);
                }
                self.vertical_panel(ui, id);
                ui.label(t(if self.sheet == Sheet::View3D {
                    msg!("Select a clash to locate it in 3D")
                } else {
                    msg!("Select a clash to locate it on the plan")
                }));
                egui::ScrollArea::vertical().max_height(130.).show(ui, |ui| {
                    for (i, h) in hits.iter().enumerate() {
                        let label = t(match h.kind {
                            "bend" => msg!("Elbow"),
                            "tee" => msg!("Tee"),
                            "reducer" => msg!("Reducer"),
                            "support" => msg!("Support"),
                            "anchor" => msg!("Anchor"),
                            _ => msg!("Cable Carrier"),
                        });
                        if ui.selectable_label(i == r.active, format!("{label} · {}", self.clash_location(h))).clicked()
                            && let Some(level) = self.session.model.run_of(id).and_then(|run| self.session.model.elements.id(run.level))
                        {
                            r.active = i;
                            ui.data_mut(|d| d.insert_temp(slot(), r.clone()));
                            if self.sheet == Sheet::View3D {
                                self.frame_point(h.at, 2000.);
                                continue;
                            }
                            self.open_sheet(Sheet::Plan(level));
                            self.selection = vec![id];
                            let at = P2(h.at[0], h.at[1]);
                            let extent = P2(1200., 900.);
                            self.canvas.show(level, at - extent, at + extent);
                        }
                    }
                });
            }
        }
    }

    pub(crate) fn carrier_clash_overlay(&mut self, p: &Painter) {
        if self.interface != Interface::Engineer || self.tool != Tool::Modify || self.ortho.is_some() {
            return;
        }
        let Some(r) = p.ctx().data(|d| d.get_temp::<Review>(slot())) else { return };
        if self.selection != [r.id]
            || self.session.revision() != r.revision
            || !self
                .plan_level()
                .is_some_and(|level| self.session.model.run_of(r.id).is_some_and(|w| self.session.model.same(w.level, level)))
        {
            return;
        }
        let Some(h) = r.results.as_ref().as_ref().ok().and_then(|v| v.get(r.active)) else { return };
        let pos = self.screen(P2(h.at[0], h.at[1]));
        let stroke = Stroke::new(2.5, Color32::from_rgb(255, 116, 51));
        p.circle_stroke(pos, 12., stroke);
        for dy in [-6., 6.] {
            let d = vec2(6., dy);
            p.line_segment([pos - d, pos + d], stroke);
        }
        let caption = self.clash_location(h);
        let width = p.layout_no_wrap(caption.clone(), egui::FontId::proportional(12.), Color32::WHITE).size().x + 21.;
        let area = self.plan_reading_area(p.ctx());
        if crate::style::dark_focus()
            && crate::lang::get() == crate::lang::Lang::Russian
            && pos.x + width > area.right()
            && pos.x - width >= area.left()
        {
            crate::canvas::tag(p, pos + vec2(-17., -14.), Align2::RIGHT_BOTTOM, caption);
        } else {
            crate::canvas::tag(p, pos + vec2(17., -14.), Align2::LEFT_BOTTOM, caption);
        }
    }
}
