//! Preview and apply electrical routes and carrier layouts.

use crate::lang::{t, tf};
use crate::popup;
use crate::{BimApp, engineer::carriers::system, low_voltage_ui::metres};
use bimcraft_core::ids::Id;
use bimcraft_core::low_voltage::systems::System;
use bimcraft_core::model::Element;
use bimcraft_i18n::msg;
use egui::{ComboBox, Ui};
use serde_json::{Value, json};

pub(crate) struct NetworkDialog {
    job: Job,
    preview: Option<(Value, Value)>,
    notice: String,
}

enum Job {
    Devices { params: Value, height: String, profile: Option<System> },
    Line { id: Option<Id>, height: String, carrier: Option<Id>, closed: bool },
    Layout { route: Option<Id>, level: Option<Id>, spacing: String, kind: &'static str, fill: [String; 3] },
}

impl BimApp {
    pub(crate) fn selected_wire_devices(&self) -> Option<Value> {
        let model = &self.session.model;
        if self.selection.len() < 2 {
            return None;
        }
        let mut level = None;
        let mut points = Vec::new();
        for &id in &self.selection {
            let Element::Component(device) = model.elements.get(id)? else { return None };
            if !device.is_placed() || *level.get_or_insert(device.level) != device.level {
                return None;
            }
            points.push([0.0, 0.0, crate::structure::mounting_height(model, device).unwrap_or_default()]);
        }
        Some(json!({"dynamic":true,"devices":self.selection,"connection_points":points,"type":self.types.get("wire")}))
    }

    pub(crate) fn open_device_route(&mut self, params: Value) {
        self.network_dialog = Some(NetworkDialog {
            job: Job::Devices { params, height: self.session.model.units.with_unit(2400.0), profile: None },
            preview: None,
            notice: String::new(),
        });
    }

    pub(crate) fn open_line_route(&mut self, line: Option<Id>) {
        let id = line.or_else(|| {
            self.selection.iter().copied().find(|id| matches!(self.session.model.elements.get(*id), Some(Element::ElectricalLine(_))))
        });
        self.network_dialog = Some(NetworkDialog {
            job: Job::Line { id, height: self.session.model.units.with_unit(2400.0), carrier: None, closed: false },
            preview: None,
            notice: String::new(),
        });
    }

    pub(crate) fn open_carrier_layout(&mut self) {
        self.network_dialog = Some(NetworkDialog {
            job: Job::Layout {
                route: None,
                level: self.plan_level(),
                spacing: self.session.model.units.with_unit(300.0),
                kind: "auto",
                fill: ["35".into(), "40".into(), "40".into()],
            },
            preview: None,
            notice: String::new(),
        });
    }

    pub(crate) fn open_route_carriers(&mut self, route: Id) {
        self.open_carrier_layout();
        if let Some(NetworkDialog { job: Job::Layout { route: selected, .. }, .. }) = &mut self.network_dialog {
            *selected = Some(route);
        }
    }

    pub(crate) fn network_window(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.network_dialog.take() else { return };
        let direct = matches!(dialog.job, Job::Devices { .. });
        let (title, command) = match dialog.job {
            Job::Devices { .. } => (msg!("Auto-route Wires"), "wire_devices"),
            Job::Line { .. } => (msg!("Route Line"), "electrical_line_route"),
            Job::Layout { .. } => (msg!("Carrier Layout"), "carrier_layout"),
        };
        let mut preview = false;
        let mut apply = false;
        let mut cancel = false;
        let mut params = None;
        let response = popup::Modal::new(egui::Id::new(command), t(title)).width(510.0).show(ctx, |ui| {
            popup::body(ui, |ui| {
                if let Job::Layout { route: Some(id), .. } = dialog.job {
                    self.route_heading(ui, id);
                }
                params = self.network_fields(ui, &mut dialog.job);
                if dialog.preview.as_ref().is_some_and(|(reviewed, _)| Some(reviewed) != params.as_ref()) {
                    dialog.preview = None;
                    dialog.notice.clear();
                }
                if let Some((_, report)) = &dialog.preview {
                    show_report(ui, report, &self.session.model);
                }
                if !dialog.notice.is_empty() {
                    ui.label(&dialog.notice);
                }
            });
            let ready = dialog
                .preview
                .as_ref()
                .is_some_and(|(_, report)| report["status"] == "ready" && !report["corridors"].as_array().is_some_and(Vec::is_empty));
            ui.horizontal(|ui| {
                if !direct {
                    preview = ui.add_enabled(params.is_some(), egui::Button::new(t(msg!("Preview")))).clicked();
                }
                apply = ui.add_enabled(params.is_some() && (direct || ready), egui::Button::new(t(msg!("Apply")))).clicked();
                cancel = ui.button(t(msg!("Cancel"))).clicked();
            });
        });
        if (preview || apply)
            && let Some(params) = params
        {
            let mut request = params.clone();
            if apply && let Some((_, expected)) = &dialog.preview {
                request["apply"] = json!(true);
                request["expected"] = expected.clone();
            }
            match self.exec(command, &request) {
                Ok(report) if direct || report["status"] == "applied" => return,
                Ok(report) if report["status"] == "review_required" => {
                    dialog.preview = Some((params, report["preview"].clone()));
                    dialog.notice = t(msg!("The project changed. Review the updated preview.")).to_owned();
                }
                Ok(report) => {
                    dialog.preview = Some((params, report));
                    dialog.notice.clear();
                }
                Err(error) => {
                    dialog.preview = None;
                    dialog.notice = error;
                }
            }
        }
        if !cancel && !response.should_close() {
            self.network_dialog = Some(dialog);
        }
    }

    fn network_fields(&self, ui: &mut Ui, job: &mut Job) -> Option<Value> {
        let model = &self.session.model;
        match job {
            Job::Devices { params, height, profile } => {
                edit(ui, msg!("Routing Height"), height);
                use crate::low_voltage_ui::profile_label;
                ui.horizontal(|ui| {
                    let label = ui.label(t(msg!("Create Electrical Line")));
                    let current = profile.map_or(msg!("Only Draw Cables"), profile_label);
                    ComboBox::from_id_salt("auto-route-line-profile")
                        .selected_text(t(current))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(profile, None, t(msg!("Only Draw Cables")));
                            for system in System::ALL {
                                ui.selectable_value(profile, Some(system), t(profile_label(system)));
                            }
                        })
                        .response
                        .labelled_by(label.id);
                });
                let mut params = params.clone();
                params["height"] = json!(model.units.parse(height)?);
                params["profile"] = json!(profile);
                Some(params)
            }
            Job::Line { id, height, carrier, closed } => {
                let lines = model
                    .elements
                    .iter()
                    .filter_map(|(&id, element)| {
                        let Element::ElectricalLine(line) = element else { return None };
                        let label = line.system_profile().map_or(line.system.as_str(), |profile| profile.code());
                        Some((id, format!("{id} {label}")))
                    })
                    .collect::<Vec<_>>();
                let carriers = model
                    .elements
                    .iter()
                    .filter_map(|(&id, element)| {
                        let Element::CableCarrier(carrier) = element else { return None };
                        Some((id, format!("{id} {}", carrier.type_name)))
                    })
                    .collect::<Vec<_>>();
                pick(ui, "route-line-id", msg!("Electrical Line"), msg!("Select Line"), id, &lines);
                pick(ui, "route-carrier", msg!("Cable Carrier"), msg!("None"), carrier, &carriers);
                edit(ui, msg!("Routing Height"), height);
                ui.checkbox(closed, t(msg!("Close Ring")));
                Some(json!({"id":(*id)?,"height":model.units.parse(height)?,"carrier":carrier,"closed":closed}))
            }
            Job::Layout { route, level, spacing, kind, fill } => {
                let levels = model.levels().into_iter().map(|(id, level)| (id, level.name.clone())).collect::<Vec<_>>();
                if route.is_none() {
                    pick(ui, "layout-level", msg!("Level"), msg!("Project"), level, &levels);
                }
                edit(ui, msg!("Merge Distance"), spacing);
                let labels = [("auto", msg!("Automatic")), ("box", msg!("Box")), ("tray", msg!("Tray")), ("conduit", msg!("Conduit"))];
                let caption = labels.iter().find(|(key, _)| *key == *kind).map_or(msg!("Automatic"), |(_, label)| *label);
                ui.horizontal(|ui| {
                    let label = ui.label(t(msg!("Carrier Type")));
                    ComboBox::from_id_salt("layout-kind")
                        .selected_text(t(caption))
                        .show_ui(ui, |ui| {
                            for (key, label) in labels {
                                ui.selectable_value(kind, key, t(label));
                            }
                        })
                        .response
                        .labelled_by(label.id);
                });
                let mut ratios = [0.0; 3];
                let mut valid = true;
                for ((text, ratio), label) in
                    fill.iter_mut().zip(&mut ratios).zip([msg!("Box Fill (%)"), msg!("Tray Fill (%)"), msg!("Conduit Fill (%)")])
                {
                    edit(ui, label, text);
                    let value = text.trim().replace(',', ".").parse::<f64>().ok();
                    if let Some(percentage) = value.filter(|value| (0.0 < *value) && (*value <= 100.0)) {
                        *ratio = percentage / 100.0;
                    } else {
                        valid = false;
                    }
                }
                if !valid {
                    return None;
                }
                let mut params = json!({"spacing":model.units.parse(spacing)?,"kind":kind,
                    "fill":{"box":ratios[0],"tray":ratios[1],"conduit":ratios[2]}});
                if let Some(id) = route {
                    params["route"] = json!(id);
                } else if let Some(level) = level {
                    params["level"] = json!(level);
                }
                Some(params)
            }
        }
    }
}

fn edit(ui: &mut Ui, caption: &str, value: &mut String) {
    ui.horizontal(|ui| {
        let label = ui.label(t(caption));
        ui.text_edit_singleline(value).labelled_by(label.id);
    });
}

fn pick(ui: &mut Ui, key: &str, caption: &str, blank: &str, value: &mut Option<Id>, rows: &[(Id, String)]) {
    let selected = rows.iter().find(|(id, _)| Some(*id) == *value).map_or_else(|| t(blank), |(_, name)| name);
    ui.horizontal(|ui| {
        let label = ui.label(t(caption));
        ComboBox::from_id_salt(key)
            .selected_text(selected)
            .show_ui(ui, |ui| {
                ui.selectable_value(value, None, t(blank));
                for (id, name) in rows {
                    ui.selectable_value(value, Some(*id), name);
                }
            })
            .response
            .labelled_by(label.id);
    });
}

fn show_report(ui: &mut Ui, report: &Value, model: &bimcraft_core::model::Model) {
    if let Some(legs) = report["legs"].as_array() {
        ui.label(tf(msg!("Cable runs: {}"), &[&legs.len().to_string()]));
    }
    if let Some(corridors) = report["corridors"].as_array() {
        if let Some(excluded) = report["excluded"].as_array() {
            route_sketch(ui, corridors, excluded, model);
        }
        let missing = report["needs_type"].as_array().map_or(0, Vec::len);
        if missing > 0 {
            ui.label(tf(msg!("Sections without a fitting type: {}"), &[&missing.to_string()]));
        }
        if corridors
            .iter()
            .flat_map(|c| c["sections"].as_array().into_iter().flatten())
            .any(|s| s["wires"].as_array().is_some_and(|w| w.len() > 1))
        {
            ui.label(t(msg!("Shared sections: review circuit compatibility and project rules before applying.")));
        }
        egui::ScrollArea::vertical().max_height(210.0).show(ui, |ui| {
            egui::Grid::new("carrier-layout-table").striped(true).show(ui, |ui| {
                for heading in [msg!("System"), msg!("Length"), msg!("Cables"), msg!("Carrier Type"), msg!("Fill (%)")] {
                    ui.strong(t(heading));
                }
                ui.end_row();
                for corridor in corridors {
                    for section in corridor["sections"].as_array().into_iter().flatten() {
                        ui.label(system(corridor["system"].as_str().unwrap_or_default()));
                        if let Some(length) = section["length"].as_f64() {
                            ui.label(model.units.with_unit(length));
                        } else {
                            ui.label("—");
                        }
                        let ids = section["wires"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_u64)
                            .map(|id| id.to_string())
                            .collect::<Vec<_>>();
                        ui.label(ids.len().to_string()).on_hover_text(ids.join(", "));
                        ui.label(section["type"].as_str().unwrap_or(t(msg!("No Fitting Type"))));
                        if let Some(fill) = section["fill_percent"].as_f64() {
                            ui.label(format!("{fill:.1}"));
                        } else {
                            ui.label("—");
                        }
                        ui.end_row();
                    }
                }
            });
            for blocked in report["blocked"].as_array().into_iter().flatten() {
                let reason = blocked["reason"].as_str().unwrap_or_default();
                if let Some(wires) = blocked["wires"].as_array() {
                    let ids = wires.iter().map(Value::to_string).collect::<Vec<_>>().join(", ");
                    ui.label(format!("{} · {ids}", t(reason)));
                } else {
                    ui.label(reason);
                }
            }
        });
    }
}

/// Oblique projection keeps vertical risers visible alongside the floor plan.
fn route_sketch(ui: &mut Ui, corridors: &[Value], excluded: &[Value], model: &bimcraft_core::model::Model) {
    let project = |[x, y, z]: [f64; 3]| egui::pos2((x + 0.35 * y) as f32, (-y - 0.45 * z) as f32);
    let colors = [ui.visuals().selection.stroke.color, ui.visuals().weak_text_color(), ui.visuals().warn_fg_color];
    let mut lengths = [0.; 3];
    let mut lines = Vec::new();
    for section in corridors.iter().flat_map(|c| c["sections"].as_array().into_iter().flatten()) {
        let point = |p: &Value| Some(project([p[0].as_f64()?, p[1].as_f64()?, p[2].as_f64()?]));
        if let (Some(a), Some(b)) = (point(&section["from"]), point(&section["to"])) {
            lines.push(([a, b], 0));
            lengths[0] += section["length"].as_f64().unwrap_or_default();
        }
    }
    if lines.is_empty() {
        ui.label(t(msg!("No uncarried segments on this route")));
    }
    for id in excluded.iter().filter_map(Value::as_u64) {
        if let Some(e @ Element::Wire(w)) = model.elements.get(id)
            && let Some(g) = model.run_geom(e)
        {
            let kind = if w.carrier.is_some() { 1 } else { 2 };
            lengths[kind] += g.length();
            lines.push(([project(g.a), project(g.b)], kind));
        }
    }
    if lines.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for (i, label) in [msg!("Proposed carriers"), msg!("Already in carriers"), msg!("Device leads")].iter().enumerate() {
            if lengths[i] > 0. {
                ui.colored_label(colors[i], format!("{} · {}", t(label), metres(lengths[i])));
            }
        }
    });
    let mut bounds = egui::Rect::NOTHING;
    for &p in lines.iter().flat_map(|(points, _)| points) {
        bounds.extend_with(p);
    }
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 96.0), egui::Sense::hover());
    let scale = ((r.width() - 12.0) / bounds.width().max(1.0)).min((r.height() - 12.0) / bounds.height().max(1.0));
    for (line, i) in lines {
        let pts = line.map(|p| r.center() + (p - bounds.center()) * scale);
        ui.painter().line_segment(pts, egui::Stroke::new(2.0, colors[i]));
    }
}
