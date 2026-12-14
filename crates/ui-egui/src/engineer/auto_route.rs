//! Preview the actual wire command against a detached model, including port drops and carrier capacity.
use super::{BimApp, Element, Guid, Model, Status, Tool, t};
use crate::{
    Sheet,
    low_voltage_ui::{
        impact::{self, Impact},
        metres,
    },
    settings::Interface,
};
use bimcraft_core::{
    engine::Session,
    low_voltage::{carrier_edit::capacity_used, passages::Passage},
    model::Id,
    view3d::P3,
};
use bimcraft_i18n::msg;
use egui::{Color32, Context, Painter, Pos2, Stroke};
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) struct Preview {
    project: u64,
    revision: Guid,
    level: Id,
    selection: Vec<Id>,
    request: Value,
    refreshed: bool,
    error: Option<String>,
    sheet: Sheet,
    choices: Vec<Route>,
    alternatives: Vec<Route>,
    album: String,
    active: usize,
    details: bool,
    highlight: Option<Id>,
    unavailable: Option<String>,
}
struct Route {
    request: Value,
    impact: Impact,
    legs: Vec<([P3; 2], Option<Id>)>,
    length: f64,
    covered: f64,
    hosts: Vec<Section>,
    skipped: Vec<String>,
    passages: Vec<String>,
    requests: Vec<Passage>,
}
struct Section {
    id: Id,
    length: f64,
    before: f64,
    after: f64,
    rise: f64,
}
fn percent(value: f64) -> String {
    let label = format!("{value:.2} %");
    if crate::lang::get() == crate::lang::Lang::Russian { label.replace('.', ",") } else { label }
}

fn vertical(rise: f64) -> &'static str {
    if rise > bimcraft_core::model::TOL {
        "↑ "
    } else if rise < -bimcraft_core::model::TOL {
        "↓ "
    } else {
        ""
    }
}

fn explain(reason: &str) -> String {
    if let Some((_, detail)) = reason.split_once("СОУЭ 100 В") {
        return format!("СОУЭ 100 В{detail}");
    }
    if reason.contains("проходк") || reason.contains("Проходка") || reason.contains("Препятствие") {
        return reason.rsplit_once(" · #").map_or_else(|| reason.to_owned(), |(_, hint)| format!("#{hint}"));
    }
    let summary = t(if reason.contains("available section") || reason.contains("no longer fits") {
        msg!("Insufficient carrier capacity")
    } else if reason.contains("no carriers in the project") {
        msg!("No carriers in the project")
    } else if reason.contains("no connected carrier path") {
        msg!("No connected carrier path between the devices")
    } else if reason.contains("attach_carrier_wires") {
        msg!("Sharing this carrier is not permitted")
    } else if reason.contains("no compatible unpartitioned") {
        msg!("Check the carrier system and compartments")
    } else {
        msg!("No suitable carrier found")
    });
    if let Some(id) = reason.split_once('#').and_then(|(_, s)| s.split_whitespace().next()) {
        format!("#{id} · {summary}")
    } else {
        summary.to_owned()
    }
}

fn trial(m: &Arc<Model>, request: Value) -> Result<Route, String> {
    let mut session = Session::new();
    session.model = m.clone();
    let result = session.execute("wire_devices", &request)?;
    let model = &session.model;
    let members: Vec<_> = result["ids"].as_array().into_iter().flatten().filter_map(Value::as_u64).map(|id| model.guid(id)).collect();
    let mut route = Route {
        request,
        impact: Impact::default(),
        legs: vec![],
        requests: model
            .passages
            .iter()
            .filter(|p| {
                result["passage_requests"].as_array().is_some_and(|marks| marks.iter().any(|k| k.as_str() == Some(p.mark.as_str())))
            })
            .cloned()
            .collect(),
        passages: result["passages"].as_array().into_iter().flatten().filter_map(|m| m.as_str().map(str::to_owned)).collect(),
        length: 0.,
        covered: 0.,
        hosts: vec![],
        skipped: result["skipped"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| format!("#{} · {}", r["id"], explain(r["reason"].as_str().unwrap_or_default())))
            .collect(),
    };
    for (_, guid, e) in model.elements.with_guids() {
        let Element::Wire(w) = e else { continue };
        if !members.contains(&w.feeder.as_ref().map_or(guid, |f| f.wire)) {
            continue;
        }
        let Some(g) = model.run_geom(e) else { return Err(t(msg!("Invalid cable geometry")).into()) };
        route.legs.push(([g.a, g.b], w.carrier.and_then(|guid| model.elements.id(guid))));
        route.length += g.length();
        if w.carrier.is_some() {
            route.covered += g.length();
        }
    }
    if let Some(ids) = result["carriers"].as_array() {
        let before = m.carrier_sections();
        let after = model.carrier_sections();
        for id in ids.iter().filter_map(Value::as_u64) {
            let Some(Element::CableCarrier(host)) = model.elements.get(id) else { continue };
            let guid = model.guid(id);
            let used = |peak| capacity_used(model, id, peak, &host.type_name);
            let mut length = 0.;
            let mut rise = 0.;
            for ([a, b], _) in route.legs.iter().filter(|(_, h)| *h == Some(id)) {
                length += (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2]);
                rise += b[2] - a[2];
            }
            route.hosts.push(Section {
                id,
                length,
                rise,
                before: used(before.get(&guid).copied().unwrap_or_default())?,
                after: used(after.get(&guid).copied().unwrap_or_default())?,
            });
        }
    }
    if let [Some(a), Some(b)] = ["from_terminal", "to_terminal"].map(|key| route.request[key].as_str().and_then(Guid::parse)) {
        route.impact.ports(m, model, [a, b]);
    }
    route.impact.length(msg!("Length"), Some(0.), Some(route.length));
    Ok(route)
}

fn route_choices(m: &Arc<Model>, p: Value) -> (Vec<Route>, Option<String>, Option<String>) {
    let mut choices = Vec::new();
    let mut network = p.clone();
    network["via_carrier"] = json!("auto");
    let unavailable = match trial(m, network) {
        Ok(route) => {
            let mut shorter = p.clone();
            shorter["via_carrier"] = json!("shortest");
            choices.push(route);
            if let Ok(alt) = trial(m, shorter)
                && alt.length + 1. < choices[0].length
            {
                choices.push(alt);
            }
            None
        }
        Err(reason) => Some(explain(&reason)),
    };
    let free = trial(m, p);
    let error = free.as_ref().err().cloned();
    if let Ok(route) = free {
        choices.push(route);
    }
    (choices, unavailable, error)
}

fn with_passages(m: &Arc<Model>, p: &Value) -> (Vec<Route>, Vec<Route>, Option<String>, Option<String>) {
    let (mut choices, unavailable, error) = route_choices(m, p.clone());
    let mut alternatives = Vec::new();
    if m.elements.values().any(|e| matches!(e, Element::Wall(_) | Element::Floor(_))) {
        let mut p = p.clone();
        p["request_passages"] = json!(true);
        alternatives = route_choices(m, p).0;
        alternatives.retain(|r| !r.requests.is_empty());
        if choices.is_empty() {
            std::mem::swap(&mut choices, &mut alternatives);
        }
    }
    (choices, alternatives, unavailable, error)
}

impl BimApp {
    pub(super) fn preview_ports(&mut self, level: Id, to: Guid, end: Guid) -> bool {
        if !self.auto_ports || !matches!(self.tool, Tool::Run("wire", Some(_))) {
            return false;
        }
        let Some((from, z)) = self.wire_start_connection else { return false };
        let Some(start) = self.wire_ports.get(&from) else { return false };
        let m = &self.session.model;
        let Some(Element::Component(device)) = m.elements.get(to) else { return false };
        let h = crate::structure::mounting_height(m, device).unwrap_or_default();
        let mut p = self.typed(
            "wire",
            json!({"level":level,"from":from,"to":to,"from_point":[0.,0.,z],"to_point":[0.,0.,h],
            "from_terminal":start,"to_terminal":end,"dynamic":true}),
        );
        if let Some(code) = self.tee_source() {
            p["system"] = json!(code);
        }
        p["avoid_obstacles"] = json!(true);
        let (choices, alternatives, unavailable, error) = with_passages(m, &p);
        let error = choices.is_empty().then(|| unavailable.iter().cloned().chain(error).collect::<Vec<_>>().join(" · "));
        self.status = Status::default();
        self.port_route_preview = Some(Preview {
            project: m.uid,
            revision: self.session.revision(),
            level,
            selection: self.selection.clone(),
            request: p,
            refreshed: false,
            error,
            sheet: self.sheet,
            choices,
            alternatives,
            album: "АР".into(),
            active: 0,
            details: false,
            highlight: None,
            unavailable,
        });
        true
    }

    pub(crate) fn route_window(&mut self, ctx: &Context) {
        let Some(mut view) = self.port_route_preview.take() else { return };
        if self.interface != Interface::Engineer
            || self.sheet != view.sheet
            || !matches!(self.tool, Tool::Run("wire", Some(_)))
            || self.session.model.uid != view.project
            || self.selection != view.selection
            || (if self.sheet == Sheet::View3D { self.placement_level() } else { self.plan_level() }) != Some(view.level)
        {
            self.status = Status { text: t(msg!("The project changed. Pick the cable again.")).into(), error: true };
            return;
        }
        let revision = self.session.revision();
        let changed = revision != view.revision;
        if changed {
            let selected = view.choices.get(view.active).map(|r| (r.request["via_carrier"].clone(), !r.requests.is_empty()));
            let (mut choices, mut alternatives, unavailable, error) = with_passages(&self.session.model, &view.request);
            if selected.as_ref().is_some_and(|(_, pending)| *pending)
                && choices.first().is_some_and(|r| r.requests.is_empty())
                && !alternatives.is_empty()
            {
                std::mem::swap(&mut choices, &mut alternatives);
            }
            view.active = selected
                .and_then(|(path, pending)| {
                    choices.iter().position(|r| r.request["via_carrier"] == path && r.requests.is_empty() != pending)
                })
                .unwrap_or(0);
            view.error = choices.is_empty().then(|| unavailable.iter().cloned().chain(error).collect::<Vec<_>>().join(" · "));
            view.choices = choices;
            view.alternatives = alternatives;
            view.unavailable = unavailable;
            view.revision = revision;
            view.refreshed = true;
            ctx.request_repaint();
        }
        let id = egui::Id::new("focus-port-route");
        let rect = ctx.content_rect();
        let extra = if view.choices.iter().chain(&view.alternatives).any(|r| !r.requests.is_empty()) { 124. } else { 0. };
        let panel = egui::vec2(((rect.width() - 1270.) * 0.4).max(0.), (rect.height() - 415. - extra).max(4.));
        let area = egui::Area::new(id).kind(egui::UiKind::Modal).order(egui::Order::Foreground).anchor(egui::Align2::CENTER_TOP, panel);
        let mut apply = false;
        let response = egui::Modal::new(id).area(area).backdrop_color(Color32::TRANSPARENT).show(ctx, |ui| {
            ui.set_width(354.);
            if view.refreshed {
                ui.weak(t(msg!("The project changed. Review the updated preview.")));
            }
            if let Some(error) = &view.error {
                impact::heading(ui);
                impact::blocked(ui, error);
                if ui.button(t(msg!("Cancel"))).clicked() {
                    ui.close();
                }
                return;
            }
            view.highlight = None;
            if !view.alternatives.is_empty() {
                let mut pending = !view.choices[view.active].requests.is_empty();
                if ui.toggle_value(&mut pending, t(msg!("With opening requests"))).changed() {
                    std::mem::swap(&mut view.choices, &mut view.alternatives);
                    view.active = 0;
                    view.details = false;
                }
            }
            ui.columns(view.choices.len(), |cols| {
                for (i, (col, choice)) in cols.iter_mut().zip(&view.choices).enumerate() {
                    let label = match choice.request["via_carrier"].as_str() {
                        Some("shortest") => msg!("Shorter cable"),
                        Some(_) => msg!("Via carrier"),
                        None => msg!("Without carrier"),
                    };
                    col.selectable_value(&mut view.active, i, t(label));
                    col.label(metres(choice.length));
                }
            });
            ui.separator();
            let route = &view.choices[view.active];
            let m = &self.session.model;
            route.impact.show(ui);
            if !route.hosts.is_empty() {
                ui.weak(t(if route.request["via_carrier"] == "shortest" {
                    msg!("Shortest calculated path via carriers")
                } else {
                    msg!("Shortest leads outside carriers")
                }));
                let peak = route.hosts.iter().map(|h| h.after).fold(0., f64::max);
                ui.label(format!(
                    "{} · {}   /   {} · {}",
                    t(msg!("Via carrier")),
                    metres(route.covered),
                    t(msg!("Outside carrier")),
                    metres(route.length - route.covered)
                ));
                ui.horizontal(|ui| {
                    ui.toggle_value(&mut view.details, t(msg!("Carrier sections")));
                    ui.weak(format!("{} · {}", t(msg!("Peak capacity used")), percent(peak)));
                });
                if view.details {
                    ui.weak(t(msg!("Capacity used before and after")));
                    egui::ScrollArea::vertical().max_height(124.).show(ui, |ui| {
                        for host in &route.hosts {
                            let row = ui.selectable_label(
                                false,
                                format!(
                                    "#{}    {}{}    {} → {}",
                                    host.id,
                                    vertical(host.rise),
                                    metres(host.length),
                                    percent(host.before),
                                    percent(host.after)
                                ),
                            );
                            if row.hovered() {
                                view.highlight = Some(host.id);
                            }
                        }
                    });
                }
                if let Some(first) = route.skipped.first() {
                    ui.colored_label(ui.visuals().warn_fg_color, first).on_hover_text(route.skipped.join("\n"));
                }
            } else if route.requests.is_empty()
                && let Some(reason) = &view.unavailable
            {
                ui.weak(reason);
            }
            if !route.passages.is_empty() {
                ui.label(format!("{} · {}", t(msg!("Passages")), route.passages.join(", ")));
            }
            let new_request = route.requests.iter().find(|row| !m.passages.iter().any(|old| old.mark == row.mark));
            if !route.requests.is_empty() {
                ui.separator();
                ui.colored_label(ui.visuals().warn_fg_color, t(msg!("Opening requests only · no cuts")));
                egui::ScrollArea::vertical().id_salt("opening-requests").max_height(64.).show(ui, |ui| {
                    for row in &route.requests {
                        let kind = if matches!(m.elements.get(row.host), Some(Element::Wall(_))) { msg!("Wall") } else { msg!("Floor") };
                        let owner = if m.passages.iter().any(|old| old.mark == row.mark) {
                            format!("{} · {}", t(msg!("Existing")), row.album)
                        } else {
                            view.album.clone()
                        };
                        ui.label(format!(
                            "{} · {} #{} · {} · {}",
                            row.mark,
                            t(kind),
                            m.elements.id(row.host).unwrap_or_default(),
                            row.size(),
                            owner
                        ))
                        .on_hover_text(format!(
                            "Z {:.0} mm · {} · {}",
                            row.at[2],
                            t(msg!("Installation materials")),
                            row.installer
                        ));
                    }
                });
                if let Some(row) = new_request {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t(msg!("Responsible section")));
                        if let Some(name) = self.pick_opening_album(ui, &view.album, &row.installer) {
                            view.album = name;
                        }
                    });
                }
            }
            ui.horizontal(|ui| {
                apply = ui
                    .add_enabled(
                        !changed,
                        egui::Button::new(t(if new_request.is_some() { msg!("Place cable and requests") } else { msg!("Place cable") })),
                    )
                    .clicked();
                if ui.button(t("Cancel")).clicked() {
                    ui.close();
                }
            });
        });
        if apply {
            let route = &view.choices[view.active];
            let mut request = route.request.clone();
            if !route.requests.is_empty() {
                request["passage_album"] = json!(view.album);
            }
            if self.run("wire_devices", request).is_some() {
                self.set_tool(Tool::Run("wire", None));
                self.status = Status { text: format!("{} · {}", t("Connected"), metres(route.length)), error: false };
                return;
            }
            view.error = Some(self.status.text.clone());
            self.port_route_preview = Some(view);
        } else if !response.should_close() {
            self.port_route_preview = Some(view);
        }
    }
}

impl Preview {
    pub(crate) fn paint(&self, p: &Painter, screen: impl Fn(P3) -> Pos2) {
        let Some(route) = self.choices.get(self.active) else { return };
        for &(leg, host) in &route.legs {
            let inside = host.is_some();
            let points = leg.map(&screen);
            if !points.iter().all(|v| v.is_finite()) {
                continue;
            }
            let color = if inside && host == self.highlight {
                Color32::YELLOW
            } else if inside {
                Color32::from_rgb(88, 225, 163)
            } else {
                Color32::from_rgb(80, 193, 255)
            };
            p.line_segment(points, Stroke::new(5., Color32::BLACK.gamma_multiply(0.65)));
            p.line_segment(points, Stroke::new(2.5, color));
            if inside {
                let rise = leg[1][2] - leg[0][2];
                if !vertical(rise).is_empty() && points[0].distance(points[1]) < 8. {
                    let at = points[0] + egui::vec2(10., -10.);
                    let label = format!("{}{}", vertical(rise), metres(rise.abs()));
                    let font = egui::FontId::proportional(13.);
                    let bounds = p.layout_no_wrap(label.clone(), font.clone(), color).size();
                    p.rect_filled(egui::Rect::from_min_size(at, bounds).expand(3.), 3., Color32::from_rgb(26, 30, 35));
                    p.text(at, egui::Align2::LEFT_TOP, label, font, color);
                }
                for (index, q) in points.into_iter().enumerate() {
                    let end = if index == 0 { route.hosts.first() } else { route.hosts.last() };
                    let radius = if end.map(|h| h.id) == host { 5. } else { 2.5 };
                    p.circle_filled(q, radius, color);
                    p.circle_stroke(q, radius, Stroke::new(1., Color32::BLACK));
                }
            }
        }
        for row in &route.requests {
            let q = screen(row.at);
            if !q.is_finite() {
                continue;
            }
            let ink = Color32::from_rgb(255, 190, 76);
            p.circle_filled(q, 6., Color32::from_gray(30));
            p.circle_stroke(q, 6., Stroke::new(2., ink));
            let at = q + egui::vec2(10., 5.);
            let font = egui::FontId::proportional(13.);
            let size = p.layout_no_wrap(row.mark.clone(), font.clone(), ink).size();
            p.rect_filled(egui::Rect::from_min_size(at, size).expand(2.), 2., Color32::from_gray(30));
            p.text(at, egui::Align2::LEFT_TOP, &row.mark, font, ink);
        }
    }
}
