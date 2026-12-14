//! A pending plan edit is tied to the selected segments and project revision.
use super::{BimApp, Element, Guid, Tool, t};
use crate::{low_voltage_ui::metres, settings::Interface, style::pal};
use bimcraft_core::{
    geom::P2,
    low_voltage::orthogonal::{Obstacles, Paths},
    model::{Id, Model},
};
use bimcraft_i18n::msg;
use egui::{Painter, Stroke, Ui};
use serde_json::{Value, json};

fn show_parts(ui: &mut Ui, value: &serde_json::Value) {
    super::carriers::part_counts(ui, value["parts"].as_array().into_iter().flatten().filter_map(|v| v["kind"].as_str()));
}

fn signed_length(mm: f64) -> String {
    let sign = if mm > 0. { "+" } else { "" };
    format!("{sign}{}", metres(mm))
}

pub(crate) struct Edit {
    ids: Vec<Id>,
    carrier: bool,
    resize: Option<String>,
    review: Option<Result<Value, String>>,
    level: Id,
    revision: Guid,
    by: P2,
    end: Option<bool>,
    pub(super) bypass: bool,
    cables: super::carriers::CarrierLengths,
    proposed: super::carriers::CarrierLengths,
    avoid: bool,
    clearance: f64,
    obstacles: Obstacles,
    paths: Result<Paths, String>,
}

impl Edit {
    fn update(&mut self, m: &Model) {
        self.review = None;
        self.proposed.clear();
        let gap = self.avoid.then_some(self.clearance);
        self.paths = if self.carrier {
            self.obstacles.carrier_paths(m, &self.ids, self.by, self.end, gap, self.resize.as_deref())
        } else {
            self.obstacles.paths(m, &self.ids, self.by, self.end, gap)
        };
    }
}

impl BimApp {
    pub(crate) fn ortho_valid(&mut self) -> bool {
        let Some(edit) = &self.ortho else { return false };
        if self.interface == Interface::Engineer
            && self.tool == Tool::Modify
            && self.plan_level() == Some(edit.level)
            && self.selection == edit.ids
            && self.session.revision() == edit.revision
        {
            return true;
        }
        self.ortho = None;
        false
    }

    pub(crate) fn ortho_shift(&mut self, by: P2, end: Option<bool>) -> bool {
        if !self.ortho_valid() {
            return false;
        }
        if let Some(edit) = &mut self.ortho
            && !edit.bypass
            && (edit.by != by || edit.end != end)
        {
            edit.by = by;
            edit.end = end;
            edit.update(&self.session.model);
        }
        true
    }

    pub(crate) fn ortho_overlay(&mut self, p: &Painter) {
        if !self.ortho_valid() {
            return;
        }
        let Some(edit) = &self.ortho else { return };
        let Ok(paths) = &edit.paths else { return };
        for &id in paths.keys() {
            if let Some(run) = self.session.model.run_of(id) {
                let old = [self.screen(run.start), self.screen(run.end)];
                p.line_segment(old, Stroke::new(2., pal().surface));
                p.extend(egui::Shape::dashed_line(&old, Stroke::new(1., pal().icon), 6., 5.));
            }
        }
        for (&id, path) in paths {
            for pair in path.windows(2) {
                let a = self.screen(pair[0]);
                let b = self.screen(pair[1]);
                p.line_segment([a, b], Stroke::new(2.5, pal().accent));
                p.circle_filled(a, 3., pal().accent);
                p.circle_filled(b, 3., pal().accent);
            }
            if !edit.carrier
                && let [a, b] = path.as_slice()
            {
                for lead in self.session.model.plan_wire_leads(id, *a, *b) {
                    p.line_segment(lead.map(|pt| self.screen(pt)), Stroke::new(1.5, pal().accent));
                }
            }
        }
        if let Some(Ok(review)) = &edit.review {
            for part in review["parts"].as_array().into_iter().flatten() {
                let (Some(x), Some(y)) = (part["at"][0].as_f64(), part["at"][1].as_f64()) else { continue };
                let at = self.screen(P2(x, y));
                let stroke = Stroke::new(1.8, pal().accent);
                match part["kind"].as_str() {
                    Some("tee") => {
                        p.rect_stroke(egui::Rect::from_center_size(at, egui::vec2(12., 12.)), 1., stroke, egui::StrokeKind::Middle);
                    }
                    Some("reducer") => {
                        let d = 9.;
                        p.add(egui::Shape::closed_line(
                            vec![at + egui::vec2(0., -d), at + egui::vec2(d, 0.), at + egui::vec2(0., d), at + egui::vec2(-d, 0.)],
                            stroke,
                        ));
                    }
                    _ => {
                        p.circle_stroke(at, 5., stroke);
                    }
                }
            }
        }
    }

    pub(super) fn start_ortho(&mut self, level: Id, carrier: bool, bypass: bool) {
        let mut edit = Edit {
            ids: self.selection.clone(),
            carrier,
            resize: None,
            review: None,
            level,
            revision: self.session.revision(),
            by: P2::default(),
            end: None,
            avoid: true,
            bypass,
            cables: if bypass && let [id] = self.selection.as_slice() {
                let m = &self.session.model;
                super::carriers::carrier_lengths(m, &[m.guid(*id)])
            } else {
                Default::default()
            },
            proposed: Default::default(),
            clearance: if bypass { 150. } else { 50. },
            obstacles: Obstacles::collect(&self.session.model),
            paths: Ok(Paths::new()),
        };
        edit.update(&self.session.model);
        self.ortho = Some(edit);
    }

    pub(super) fn ortho_target(&self) -> Option<(Id, bool)> {
        let level = self.plan_level()?;
        let m = &self.session.model;
        let carrier = self.selection.first().is_some_and(|&id| matches!(m.elements.get(id), Some(Element::CableCarrier(_))));
        let editable = |&id: &Id| {
            let w = match m.elements.get(id) {
                Some(Element::Wire(w)) if !carrier => w,
                Some(Element::CableCarrier(w)) if carrier => w,
                _ => return false,
            };
            w.feeder.is_none() && w.carrier.is_none() && w.mount.is_none() && !m.is_pinned(id) && m.same(w.level, level)
        };
        (!self.selection.is_empty() && self.selection.iter().all(editable)).then_some((level, carrier))
    }

    pub(super) fn ortho_panel(&mut self, ui: &mut Ui) -> bool {
        let Some((level, carrier)) = self.ortho_target() else { return false };
        let label = t(if carrier { msg!("Edit carrier with cables") } else { msg!("Edit at 90°") });
        if !self.ortho_valid() {
            if self.selection.len() > 1 {
                ui.label(format!("{} · {}", t(msg!("Selected segments")), self.selection.len()));
            }
            let edit = ui.button(label);
            Self::enter_parameters(&edit);
            if edit.clicked() {
                if edit.has_focus() && crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
                    edit.surrender_focus();
                }
                self.start_ortho(level, carrier, false);
            }
            return false;
        }
        let Some(edit) = &mut self.ortho else { return false };
        let compact = crate::style::dark_focus()
            && crate::lang::get() == crate::lang::Lang::Russian
            && ui.available_width() < 260.
            && egui::TextStyle::Body.resolve(ui.style()).size > 14.;
        if edit.bypass {
            ui.spacing_mut().item_spacing.y = 2.;
            ui.strong(t(msg!("Preview bypass")));
        } else {
            ui.strong(format!("{} · {}", label, edit.ids.len()));
        }
        let mut changed = false;
        if !edit.bypass {
            let hint = t(msg!("Drag a selected segment or enter a shift. Review the blue path before applying."));
            if compact {
                ui.spacing_mut().item_spacing.x = 2.;
                ui.weak("Тяните участок или задайте сдвиг.").on_hover_text(hint);
            } else {
                ui.weak(hint);
            }
            changed = ui.checkbox(&mut edit.avoid, t(msg!("Avoid walls, columns and beams"))).changed();
        } else {
            let hint = t(msg!("Bypass keeps both endpoints. Check the blue path."));
            if compact {
                ui.weak("Концы на месте").on_hover_text(hint);
            } else {
                ui.weak(hint);
            }
        }
        if edit.avoid {
            ui.horizontal(|ui| {
                let gap = ui.label(t(msg!("Clearance (mm)")));
                if edit.bypass
                    && ui.is_enabled()
                    && ui.data_mut(|d| d.remove_temp::<bool>(egui::Id::new("focus-enter-parameters"))).is_some()
                {
                    let field = ui.next_auto_id();
                    ui.memory_mut(|m| m.request_focus(field));
                }
                let field = ui.add(egui::DragValue::new(&mut edit.clearance).range(0.0..=100000.0)).labelled_by(gap.id);
                Self::track_route_field(&field, "focus-clearance");
                changed |= field.changed();
            });
        }
        if !edit.bypass {
            ui.horizontal(|ui| {
                ui.label(t(match edit.end {
                    None => msg!("Shift (mm)"),
                    Some(true) => msg!("Start (mm)"),
                    Some(false) => msg!("End (mm)"),
                }));
                if ui.is_enabled() && ui.data_mut(|d| d.remove_temp::<bool>(egui::Id::new("focus-enter-parameters"))).is_some() {
                    let field = ui.next_auto_id();
                    ui.memory_mut(|m| m.request_focus(field));
                }
                for (axis, value) in [("X", &mut edit.by.0), ("Y", &mut edit.by.1)] {
                    let field = ui.add(egui::DragValue::new(value).prefix(format!("{axis} ")));
                    if field.has_focus() && crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
                        ui.data_mut(|d| d.insert_temp(egui::Id::new("focus-shift-axis"), (field.id, axis)));
                    }
                    changed |= field.changed();
                }
            });
        }
        let m = &self.session.model;
        if carrier && let Some(types) = m.types.runs.get("cablecarrier") {
            let keep = t(msg!("Keep current sections"));
            egui::ComboBox::from_id_salt("edit-carrier-section").selected_text(edit.resize.as_deref().unwrap_or(keep)).show_ui(ui, |ui| {
                changed |= ui.selectable_value(&mut edit.resize, None, keep).changed();
                for name in types.keys() {
                    changed |= ui.selectable_value(&mut edit.resize, Some(name.clone()), name).changed();
                }
            });
        }
        if changed {
            edit.update(m)
        }
        let mut request = None;
        let cancel;
        match &edit.paths {
            Err(err) => {
                ui.colored_label(ui.visuals().warn_fg_color, err);
                cancel = ui.button(t("Cancel")).clicked();
            }
            Ok(paths) => {
                let before: f64 = paths.keys().filter_map(|&id| m.run_of(id)).map(|r| r.start.dist(r.end)).sum();
                let after: f64 = paths.values().flat_map(|path| path.windows(2)).map(|p| p[0].dist(p[1])).sum();
                if edit.bypass {
                    ui.label(format!("{} · {} → {}", t("Plan"), metres(before), metres(after))).on_hover_text(t(msg!("Plan length")));
                    ui.strong(format!("Δ {}", signed_length(after - before)));
                } else {
                    ui.label(format!("{} · {} → {}", t(msg!("Plan length")), metres(before), metres(after)));
                }
                let different = paths.iter().any(|(&id, path)| m.run_of(id).is_some_and(|w| path.as_slice() != [w.start, w.end]));
                let mut p = json!({"ids":edit.ids,"by":edit.by,"expected":paths});
                if edit.bypass {
                    p["bypass"] = json!(true);
                }
                if let Some(start) = edit.end {
                    p["end"] = json!(if start { "start" } else { "end" });
                }
                if edit.avoid {
                    p["clearance"] = json!(edit.clearance);
                }
                if let Some(name) = &edit.resize {
                    p["type"] = json!(name);
                }
                let mut ready = different
                    || edit
                        .resize
                        .as_ref()
                        .is_some_and(|name| edit.ids.iter().any(|&id| m.run_of(id).is_some_and(|r| r.type_name != *name)));
                if carrier {
                    // Keep pointer movement lightweight. Check the finished draft once on a snapshot.
                    if edit.review.is_none() && !ui.input(|i| i.pointer.any_down()) {
                        let mut preview = bimcraft_core::engine::Session::new();
                        preview.model = m.clone();
                        let result = preview.execute("carrier_edit", &p);
                        if !edit.cables.is_empty()
                            && let Ok(value) = &result
                        {
                            // Use the split spans from the checked draft, including partial cable entries.
                            let hosts: Vec<_> = value["ids"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(Value::as_u64)
                                .map(|id| preview.model.guid(id))
                                .collect();
                            edit.proposed = super::carriers::carrier_lengths(&preview.model, &hosts);
                        }
                        edit.review = Some(result);
                    }
                    if edit.bypass {
                        let complete = edit.cables.keys().eq(edit.proposed.keys());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("{} · {}", t(msg!("Cables")), edit.cables.len()));
                            if complete && !edit.cables.is_empty() {
                                let total = |runs: &super::carriers::CarrierLengths| runs.values().map(|(_, len)| len).sum::<f64>();
                                ui.strong(format!("Σ {}", signed_length(total(&edit.proposed) - total(&edit.cables))));
                            }
                        });
                        if !edit.cables.is_empty() {
                            egui::ScrollArea::vertical().id_salt("bypass-cables").max_height(88.).show(ui, |ui| {
                                for (&route, &(_, length)) in &edit.cables {
                                    let name = super::carriers::cable_name(m, route, None);
                                    if let Some(&(_, next)) = edit.proposed.get(&route) {
                                        let delta = signed_length(next - length);
                                        let lengths = format!("{} → {}", metres(length), metres(next));
                                        if compact
                                            && let Some(run) = m.run_of(route)
                                            && let Some(product) = m
                                                .library
                                                .id(&bimcraft_core::library::Kind::Type("wire".into()), &run.type_name)
                                                .and_then(|id| m.library.get(id))
                                                .and_then(|entry| entry.product.as_ref())
                                                .filter(|p| !p.article.trim().is_empty())
                                        {
                                            ui.label(name).on_hover_text(&lengths);
                                            ui.small(format!("{} · {delta}", product.article))
                                                .on_hover_text(format!("{}\n{lengths}", run.type_name));
                                        } else {
                                            ui.label(format!("{name} · {delta}")).on_hover_text(lengths);
                                        }
                                    } else {
                                        ui.label(format!("{name} · {}", metres(length)));
                                    }
                                }
                            });
                        }
                    }
                    match &edit.review {
                        None => ready = false,
                        Some(Err(err)) => {
                            ui.colored_label(ui.visuals().warn_fg_color, err);
                            ready = false;
                        }
                        Some(Ok(value)) => {
                            let peak = value["fill"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|v| v["capacity_used_percent"].as_f64())
                                .fold(0_f64, f64::max);
                            ui.label(format!("{} · {}", t(msg!("Peak capacity used (%)")), super::report_display::number(Some(peak), 2)));
                            if !compact || !edit.bypass {
                                show_parts(ui, value);
                            }
                        }
                    }
                }
                cancel = ui
                    .horizontal_wrapped(|ui| {
                        if ui.add_enabled(ready, egui::Button::new(t(msg!("Apply route edit")))).clicked() {
                            request = Some(p);
                        }
                        ui.button(t("Cancel")).clicked()
                    })
                    .inner;
                if compact
                    && edit.bypass
                    && let Some(Ok(value)) = &edit.review
                {
                    show_parts(ui, value);
                }
            }
        }
        if cancel {
            self.ortho = None;
        }
        if let Some(p) = request
            && let Some(reply) = self.run(if carrier { "carrier_edit" } else { "wire_edit" }, p)
        {
            self.selection = reply["ids"].as_array().into_iter().flatten().filter_map(|v| v.as_u64()).collect();
            self.ortho = None;
        }
        true
    }
}
