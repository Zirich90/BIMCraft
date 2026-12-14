//! Communication fault review and verified isolator placement.
mod isolators;
use crate::{
    BimApp, Sheet,
    lang::{t, tf},
};
use bimcraft_core::{
    low_voltage::systems::System,
    model::{Element, Id, Model},
};
use bimcraft_i18n::msg;
use egui::{Color32, ComboBox, Context, RichText};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Weak},
};

pub(crate) const FAILED: Color32 = Color32::from_rgb(223, 128, 255);
pub(crate) const AVAILABLE: Color32 = Color32::from_rgb(20, 202, 157);
pub(crate) const UNAVAILABLE: Color32 = Color32::from_rgb(255, 99, 102);
pub(crate) const UNKNOWN: Color32 = crate::engineer::directory::HIGHLIGHT;

pub(crate) struct Window {
    model: Weak<Model>,
    line: Id,
    wire: Option<Id>,
    short: bool,
    independent: bool,
    report: Value,
    panel: isolators::Panel,
    inks: BTreeMap<Id, Color32>,
}

fn line_label(id: Id, line: &bimcraft_core::model::ElectricalLine) -> String {
    let shape = t(if line.ring_to.is_some() { msg!("Ring line") } else { msg!("Radial line") });
    let mut label = format!("{shape} #{id}");
    if !line.mark_prefix.is_empty() {
        label.push_str(&format!(" · {}", line.mark_prefix));
    }
    label
}

pub(crate) fn reason(value: &Value) -> &str {
    match value.as_str().unwrap_or_default() {
        "the line needs between 1 and 512 main cable segments" => t(msg!("The line needs 1 to 512 physical cable segments.")),
        "a cable segment could not be resolved" => t(msg!("A cable segment is missing.")),
        "each cable needs two explicit equipment end connections" => t(msg!("Every cable needs two explicit equipment ends.")),
        "a cable returning to the same device needs two distinct ends" => t(msg!("A return cable needs two distinct ends.")),
        "a connected device or terminal is missing from the line" => t(msg!("A connected device or terminal is missing from the line.")),
        "independent source ports require a named terminal on every source cable end" => {
            t(msg!("Name every source cable terminal to check independent ports."))
        }
        "a cable has both ends on the same electrical node" => t(msg!("Both cable ends use the same electrical node.")),
        "the physical cables do not connect every member of the line to the source" => {
            t(msg!("Physical cables do not connect all line members to the source."))
        }
        "select a line with a fire alarm panel as its source" => t(msg!("The line needs a fire alarm panel as its source.")),
        "each declared bidirectional isolator needs exactly two connected cables on the line" => {
            t(msg!("Each bidirectional isolator needs two connected cables."))
        }
        text => text,
    }
}

impl Window {
    fn update_inks(&mut self, model: &Model) {
        let mut inks = BTreeMap::new();
        if let Some(case) = self.case() {
            for (key, ink) in [("available", AVAILABLE), ("unavailable", UNAVAILABLE)] {
                for id in case[key].as_array().into_iter().flatten().filter_map(Value::as_u64) {
                    inks.insert(id, ink);
                }
            }
            if let Some(id) = self.wire {
                inks.insert(id, FAILED);
            }
        } else if let Some(Element::ElectricalLine(line)) = model.elements.get(self.line) {
            inks.extend(
                line.members()
                    .chain(line.isolators.iter().chain(&line.segments).copied())
                    .filter_map(|guid| Some((model.elements.id(guid)?, UNKNOWN))),
            );
        }
        self.inks = inks;
    }

    fn case(&self) -> Option<&Value> {
        let wire = self.wire?;
        let kind = if self.short { "short" } else { "open" };
        self.report["faults"].as_array()?.iter().find(|case| case["wire"].as_u64() == Some(wire) && case["kind"] == kind)
    }
}

impl BimApp {
    pub(crate) fn open_fault_review(&mut self) {
        let m = &self.session.model;
        let is_sps = |id| matches!(m.elements.get(id), Some(Element::ElectricalLine(l)) if l.system_profile() == Some(System::Sps));
        let Some(line) =
            self.selection.iter().copied().find(|&id| is_sps(id)).or_else(|| m.rare("electricalline").into_iter().find(|&id| is_sps(id)))
        else {
            self.status = crate::Status { text: t(msg!("No SPS lines in this project.")).into(), error: false };
            return;
        };
        self.open_fault_case(line, None, false);
    }

    pub(crate) fn open_fault_case(&mut self, line: Id, selected: Option<Id>, short: bool) {
        let m = &self.session.model;
        let wire = selected.or_else(|| match m.elements.get(line) {
            Some(Element::ElectricalLine(l)) => l.segments.iter().find_map(|g| m.elements.id(*g)),
            _ => None,
        });

        let mut w = Window {
            model: Arc::downgrade(&self.session.model),
            line,
            wire,
            short,
            independent: false,
            report: Value::Null,
            panel: Default::default(),
            inks: BTreeMap::new(),
        };
        w.refresh(self);
        self.fault_review = Some(w);
    }

    pub(crate) fn fault_inks(&self) -> Option<&BTreeMap<Id, Color32>> {
        let w = self.fault_review.as_ref()?;
        (self.interface == crate::settings::Interface::Engineer
            && matches!(self.sheet, Sheet::Plan(_) | Sheet::View3D)
            && std::ptr::eq(w.model.as_ptr(), Arc::as_ptr(&self.session.model)))
        .then_some(&w.inks)
    }

    pub(crate) fn paint_fault_devices(
        &self,
        model: &Model,
        key: Id,
        painter: &egui::Painter,
        at: impl Fn(bimcraft_core::geom::P2) -> egui::Pos2,
    ) {
        let Some(inks) = self.fault_inks() else { return };
        let profile = bimcraft_core::graphics::graphics_of(model, key).and_then(|g| g.resolved(model).low_voltage_system);
        if profile.is_some_and(|profile| profile != System::Sps) {
            return;
        }
        let look = bimcraft_core::graphics::Look::of(model, key);
        let level = model.guid(model.plan_level(key).unwrap_or(key));
        let crop = model.shown_crop(key);
        for (&id, &ink) in inks {
            if let Some(Element::Component(c)) = model.elements.get(id)
                && c.is_placed()
                && c.level == level
                && look.shows(id)
                && (profile.is_none() || c.systems.is_empty() || c.systems.contains(&System::Sps))
            {
                let [x, y, _] = model.component_placement(c).origin;
                if crop.is_some_and(|[lo, hi]| x < lo.0 || x > hi.0 || y < lo.1 || y > hi.1) {
                    continue;
                }
                let p = at(bimcraft_core::geom::P2(x, y));
                painter.circle_filled(p, 5.0, crate::style::canvas_pal().surface);
                painter.circle_stroke(p, 5.0, egui::Stroke::new(2.0, ink));
            }
        }
        if let Some(w) = &self.fault_review {
            for &(wire, [x, y, _]) in w.panel.points() {
                if matches!(model.elements.get(wire),Some(Element::Wire(run)) if run.level==level)
                    && look.shows(wire)
                    && !crop.is_some_and(|[lo, hi]| x < lo.0 || x > hi.0 || y < lo.1 || y > hi.1)
                {
                    let center = at(bimcraft_core::geom::P2(x, y));
                    painter.circle_filled(center, 9., crate::style::canvas_pal().surface);
                    painter.circle_stroke(center, 9., egui::Stroke::new(2.5, UNKNOWN));
                    painter.circle_filled(center, 3., UNKNOWN);
                }
            }
        }
    }

    pub(crate) fn fault_review_window(&mut self, ctx: &Context) {
        let Some(mut w) = self.fault_review.take() else { return };
        let model = Arc::clone(&self.session.model);
        if self.interface != crate::settings::Interface::Engineer || !std::ptr::eq(w.model.as_ptr(), Arc::as_ptr(&model)) {
            return;
        }
        let old = (w.line, w.wire, w.short, w.independent);
        let mut open = true;
        let closed = egui::Window::new(t(msg!("Line faults")))
            .id(egui::Id::new("fault-review"))
            .default_pos([(ctx.content_rect().right() - 490.).max(12.), 110.])
            .default_width(365.)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                let label = match model.elements.get(w.line) {
                    Some(Element::ElectricalLine(l)) => line_label(w.line, l),
                    _ => format!("#{}", w.line),
                };
                ComboBox::from_id_salt("line").selected_text(label).show_ui(ui, |ui| {
                    for id in model.rare("electricalline") {
                        if let Some(Element::ElectricalLine(l)) = model.elements.get(id)
                            && l.system_profile() == Some(System::Sps)
                        {
                            ui.selectable_value(&mut w.line, id, line_label(id, l));
                        }
                    }
                });
                if let Some(Element::ElectricalLine(l)) = model.elements.get(w.line) {
                    if w.line != old.0 {
                        w.panel = Default::default();
                        w.independent = false;
                        w.wire = l.segments.iter().find_map(|g| model.elements.id(*g));
                    }
                    ComboBox::from_id_salt("wire")
                        .selected_text(w.wire.map_or_else(
                            || t(msg!("No physical cable segments")).into(),
                            |id| tf(msg!("Cable segment #{}"), &[&id.to_string()]),
                        ))
                        .show_ui(ui, |ui| {
                            for id in l.segments.iter().filter_map(|g| model.elements.id(*g)) {
                                ui.selectable_value(&mut w.wire, Some(id), tf(msg!("Cable segment #{}"), &[&id.to_string()]));
                            }
                        });
                }
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut w.short, false, t(msg!("Open circuit")));
                    ui.selectable_value(&mut w.short, true, t(msg!("Short circuit")));
                });
                ui.checkbox(&mut w.independent, t(msg!("Independent source ports")))
                    .on_hover_text(t(msg!("Enable only if source terminals have independent short-circuit protection.")));
                if w.line != old.0 || w.independent != old.3 {
                    w.refresh(self);
                }
                if w.wire != old.1 {
                    w.panel.reset();
                }
                if old != (w.line, w.wire, w.short, w.independent) {
                    w.update_inks(&model);
                }
                ui.separator();
                if let Some(case) = w.case() {
                    let status = match case["status"].as_str() {
                        Some("pass") => t(msg!("Fault check passed")),
                        Some("fail") => t(msg!("Fault check failed")),
                        _ => t(msg!("Detection zone assignments are missing or ambiguous.")),
                    };
                    ui.label(status);
                    ui.label(tf(
                        msg!("Detectors lost (automatic / manual): {} / {}"),
                        &[&case["automatic_lost"].to_string(), &case["manual_lost"].to_string()],
                    ));
                } else {
                    ui.label(t(msg!("Fault could not be checked")));
                    ui.label(reason(&w.report["reason"]));
                }
                for (ink, label) in [
                    (FAILED, msg!("Faulted segment")),
                    (AVAILABLE, msg!("Still reachable")),
                    (UNAVAILABLE, msg!("Unreachable after fault")),
                    (UNKNOWN, msg!("Not checked")),
                ] {
                    let ids: Vec<_> = w.inks.iter().filter(|(_, c)| **c == ink).map(|(id, _)| format!("#{id}")).collect();
                    if !ids.is_empty() {
                        ui.label(RichText::new(format!("{} · {}", t(label), ids.len())).color(ink)).on_hover_text(ids.join(", "));
                    }
                }
                ui.separator();
                if ui.selectable_label(w.panel.open, t(msg!("Short-circuit isolators"))).clicked() {
                    w.panel.open = !w.panel.open;
                    w.panel.reset();
                }
                if w.panel.open
                    && let Some(Element::ElectricalLine(l)) = model.elements.get(w.line)
                {
                    let height = (ctx.content_rect().bottom() - ui.cursor().top() - 56.).max(180.);
                    egui::ScrollArea::vertical().max_height(height).show(ui, |ui| w.isolators(self, ui, &model, l));
                } else if !w.panel.built_in.is_empty() {
                    ui.label(format!("{} · {}", t(msg!("Built-in isolators for this check")), w.panel.built_in.len()));
                }
                ui.button(t(msg!("End fault preview"))).clicked()
            })
            .and_then(|result| result.inner)
            .unwrap_or(false);
        if open && !closed {
            self.fault_review = Some(w);
        }
    }
}
