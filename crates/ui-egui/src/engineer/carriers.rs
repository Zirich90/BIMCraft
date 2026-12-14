//! Focus route inspector. Selection changes never create project elements.
use super::{BimApp, Element, Model, Status, Tool, Ui, pick, route_head, t};
use crate::engineer::PanelFocus;
use crate::{
    context::Action,
    low_voltage_ui::{metres, network_status},
};
use bimcraft_core::{
    ids::{Guid, Id},
    low_voltage::network,
};
use bimcraft_i18n::msg;
use std::sync::Arc;

fn carrier_span(m: &Model, host: Id, id: Id) -> Option<String> {
    use bimcraft_core::view3d::{dot, sub};
    let axis = m.run_geom(m.elements.get(host)?)?;
    let element = m.elements.get(id)?;
    let wire = m.run_geom(element)?;
    let compartment = &element.run()?.compartment;
    let station = |p| metres(dot(sub(p, axis.a), axis.frame().0));
    let mut rows = Vec::new();
    if !compartment.is_empty() {
        rows.push(format!("{} · {compartment}", t(msg!("Compartment"))));
    }
    rows.push(format!("{} · {}", t(msg!("Entry from carrier start")), station(wire.a)));
    rows.push(format!("{} · {}", t(msg!("Exit from carrier start")), station(wire.b)));
    Some(rows.join("\n"))
}

fn head(m: &Model, id: Id) -> Option<Id> {
    let Element::Wire(w) = m.elements.get(id)? else { return None };
    m.elements.id(route_head(m, w.feeder.as_ref().map_or_else(|| m.guid(id), |f| f.wire)))
}

pub(crate) fn cable_mark(m: &Model, route: Guid) -> Option<&str> {
    let w = m.elements.get(route)?.run()?;
    ["Марка", "Mark"].iter().find_map(|k| w.params.get(*k)?.as_str().map(str::trim).filter(|s| !s.is_empty()))
}

pub(super) fn cable_name(m: &Model, id: Id, line: Option<&str>) -> String {
    let Some(w) = m.elements.get(id).and_then(Element::run) else { return format!("#{id}") };
    let mark = cable_mark(m, m.guid(id)).or_else(|| line.filter(|mark| !mark.is_empty())).unwrap_or(t(msg!("Cable")));
    format!("{mark} #{id} · {}", system(&w.system))
}

pub(crate) fn system(code: &str) -> &str {
    if code.is_empty() { t(msg!("No system")) } else { pick::system_label(code) }
}

#[derive(Default)]
struct Details {
    status: String,
    mark: Option<String>,
    length: f64,
    contents: Vec<(Id, String)>,
    lines: Vec<Id>,
    fill: Option<f64>,
    missing: usize,
    loads: Vec<bimcraft_core::low_voltage::support_catalogue::Load>,
    hardware: Vec<bimcraft_core::low_voltage::hardware::Row>,
    parts: Vec<bimcraft_core::low_voltage::carrier_edit::Part>,
    can_attach: bool,
}

// Route head → representative segment and total length within the selected carriers.
pub(super) type CarrierLengths = std::collections::BTreeMap<Id, (Id, f64)>;

pub(super) fn carrier_lengths(m: &Model, hosts: &[Guid]) -> CarrierLengths {
    let mut runs = std::collections::BTreeMap::new();
    for (wire, element) in m.elements.iter() {
        if matches!(element,Element::Wire(w) if w.carrier.is_some_and(|g| hosts.contains(&g)))
            && let Some(route) = head(m, *wire)
        {
            let entry = runs.entry(route).or_insert((*wire, 0.));
            entry.1 += m.run_geom(element).map_or(0., |g| g.length());
        }
    }

    runs
}

fn details(m: &Model, id: Id) -> Details {
    let mut info = Details::default();
    match m.elements.get(id) {
        Some(Element::Wire(_)) => {
            let segment = m.guid(id);
            info.lines = bimcraft_core::low_voltage::marking::routes(m, &[])
                .into_iter()
                .filter_map(|route| route.line)
                .filter(|&line| matches!(m.elements.get(line), Some(Element::ElectricalLine(l)) if l.segments.contains(&segment)))
                .collect();
            let report = network::report(m);
            if let Some(row) = report["rows"].as_array().and_then(|rows| rows.iter().find(|r| r["wire"] == id)) {
                info.mark = row["mark"].as_str().map(str::to_owned);
                info.status = row["status"].as_str().unwrap_or_default().to_owned();
                info.length = row["length_mm"].as_f64().unwrap_or_default();
            }
        }
        Some(e @ Element::CableCarrier(host)) => {
            info.length = m.run_geom(e).map_or(0., |g| g.length());
            let guid = m.guid(id);
            info.contents = carrier_lengths(m, &[guid])
                .into_iter()
                .map(|(route, (wire, len))| (wire, format!("{} · {}", cable_name(m, route, None), metres(len))))
                .collect();
            info.can_attach = m.carrier_wire_candidates(id).is_ok_and(|v| !v.is_empty());
            let peak = m.carrier_sections().get(&guid).copied().unwrap_or_default();
            info.fill = bimcraft_core::low_voltage::carrier_edit::capacity_used(m, id, peak, &host.type_name).ok();
            let (rows, missing, loads) = bimcraft_core::low_voltage::hardware::takeoff(m, &[id]);
            info.loads = loads;
            info.hardware = rows;
            info.missing = missing.len();
            info.parts = bimcraft_core::low_voltage::carrier_edit::parts(m, &[id]);
        }
        _ => {}
    }
    info
}

impl BimApp {
    fn selected_route(&self) -> Option<Id> {
        let m = &self.session.model;
        let first = head(m, *self.selection.first()?)?;
        self.selection.iter().all(|&id| head(m, id) == Some(first)).then_some(first)
    }

    pub(super) fn focus_layout(&mut self) {
        if let Some(id) = self.selected_route() {
            self.open_route_carriers(id)
        } else if self.selection.iter().any(|&id| head(&self.session.model, id).is_some()) {
            self.status =
                Status { text: t(msg!("Select one cable route or clear the selection for the entire project.")).into(), error: true };
        } else {
            self.open_carrier_layout()
        }
    }

    // A terminal may belong to the last segment of a routed cable.
    pub(super) fn connection_ends(&self, ui: &mut Ui, id: Id, revision: Guid) {
        let m = &self.session.model;
        let slot = egui::Id::new("focus-connection-ends");
        let key = (revision, id);
        type Cache = ((Guid, Id), Arc<Vec<Guid>>);
        let ends = ui.data(|d| d.get_temp::<Cache>(slot)).filter(|v| v.0 == key).map(|v| v.1).unwrap_or_else(|| {
            let terminals = match m.elements.get(id) {
                Some(Element::ElectricalLine(line)) => line.terminals.clone(),
                _ => super::route_members(m, m.guid(id))
                    .into_iter()
                    .filter_map(|g| m.elements.get(g)?.run())
                    .flat_map(|w| w.connections.iter().filter_map(|c| c.terminal))
                    .collect(),
            };
            let ends = Arc::new(terminals);
            ui.data_mut(|d| d.insert_temp(slot, (key, ends.clone())));
            ends
        });
        if ends.is_empty() {
            return;
        }
        let kind = if matches!(m.elements.get(id), Some(Element::ElectricalLine(_))) { msg!("Line") } else { msg!("Cable") };
        ui.strong(format!("{} #{id}", t(kind)));
        for &guid in ends.iter() {
            if let Some(Element::ElectricalTerminal(port)) = m.elements.get(guid)
                && let Some(device) = m.elements.id(port.device)
                && let Some(Element::Component(c)) = m.elements.get(device)
            {
                ui.label(format!("{} #{device} · {}", t(&c.family), port.name));
            }
        }
    }

    pub(super) fn selected_cable_ends(&mut self, ui: &mut Ui, id: Id) {
        if let Some(route) = head(&self.session.model, id) {
            let revision = self.session.revision();
            self.connection_ends(ui, route, revision);
        }
    }

    fn route_details(&mut self, ui: &Ui, target: Id) -> Arc<Details> {
        let key = (self.session.revision(), target);
        let slot = egui::Id::new("focus-carrier-details");
        type Cache = ((Guid, Id), Arc<Details>);
        let m = &self.session.model;
        ui.data(|d| d.get_temp::<Cache>(slot)).filter(|v| v.0 == key).map(|v| v.1).unwrap_or_else(|| {
            let info = Arc::new(details(m, target));
            ui.data_mut(|d| d.insert_temp(slot, (key, info.clone())));
            info
        })
    }

    pub(crate) fn route_heading(&mut self, ui: &mut Ui, id: Id) {
        let route = head(&self.session.model, id).unwrap_or(id);
        let info = self.route_details(ui, route);
        ui.strong(format!("{} · {}", cable_name(&self.session.model, route, info.mark.as_deref()), metres(info.length)));
    }

    fn compact_segment(&self, ui: &Ui) -> bool {
        crate::style::dark_focus()
            && crate::lang::get() == crate::lang::Lang::Russian
            && egui::TextStyle::Body.resolve(ui.style()).size > 14.
            && self.selection.len() == 1
    }
    fn compact_wire(&self, ui: &Ui, id: Id) -> bool {
        self.compact_segment(ui) && matches!(self.session.model.elements.get(id), Some(Element::Wire(_)))
    }
    pub(super) fn selected_line_buttons(&mut self, ui: &mut Ui, id: Id) {
        if self.compact_wire(ui, id)
            && let Some(route) = head(&self.session.model, id)
        {
            let info = self.route_details(ui, route);
            self.line_buttons(ui, &info.lines);
        }
    }
    fn line_buttons(&mut self, ui: &mut Ui, lines: &[Id]) {
        for &line in lines {
            let mut label = t(msg!("Line calculation")).to_owned();
            if lines.len() > 1 {
                label.push_str(&format!(" №{line}"));
            }
            let action = ui.button(label);
            Self::enter_parameters(&action);
            if action.clicked() {
                Self::pass_panel_focus(&action, PanelFocus::Line);
                self.open_issue_calculation(line);
                self.show_calculation_page();
            }
        }
    }
    pub(super) fn compact_carrier(&self, ui: &Ui, id: Id) -> bool {
        self.compact_segment(ui) && matches!(self.session.model.elements.get(id), Some(Element::CableCarrier(_)))
    }
    pub(super) fn carrier_service_panel(&mut self, ui: &mut Ui, id: Id, compact: bool) {
        let info = self.route_details(ui, id);
        let Some(Element::CableCarrier(host)) = self.session.model.elements.get(id) else { return };
        use bimcraft_core::low_voltage::hardware::Mode;
        let smart = host.mount.is_none()
            && host.start.dist(host.end) > 0.01
            && host.section_roll.abs() < 1e-9
            && (host.end_offset.unwrap_or(host.offset) - host.offset).abs() < 0.01;
        if info.missing > 0 {
            ui.colored_label(ui.visuals().warn_fg_color, format!("{} · {}", t(msg!("Supports without a base")), info.missing));
        }
        let initial = host.supports.unwrap_or_default();
        let has_supports = info.hardware.iter().any(|row| matches!(row.kind, "rail" | "clamp" | "console"));
        let key = egui::Id::new(("carrier-supports", id, self.session.revision()));
        let mut cfg = ui.data(|d| d.get_temp(key)).unwrap_or(initial);
        let mut pitch_focused = false;
        let section = ui.collapsing(t(msg!("Carrier hardware")), |ui| {
            ui.strong(format!("{} №{id}", t(msg!("Only this segment"))));
            ui.horizontal_wrapped(|ui| {
                let label = ui.label(t(msg!("Support pitch (mm)")));
                let field = ui.add(egui::DragValue::new(&mut cfg.pitch).range(100.0..=20000.0)).labelled_by(label.id);
                Self::track_route_field(&field, "focus-pitch");
                pitch_focused = field.gained_focus();
            });
            if smart {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut cfg.mode, Mode::Fixed, t(msg!("Fixed reach")));
                    ui.selectable_value(&mut cfg.mode, Mode::Auto, t(msg!("Automatic")));
                    ui.selectable_value(&mut cfg.mode, Mode::Wall, t(msg!("Wall bracket")));
                });
                if cfg.mode == Mode::Auto {
                    ui.weak(t(msg!("Hang from a slab, beam or roof, otherwise use a wall bracket.")));
                }
            }
            if cfg.mode == Mode::Fixed {
                let reach = |ui: &mut Ui| {
                    let label = ui.label(t(msg!("Support reach (mm)")));
                    let field = ui.add(egui::DragValue::new(&mut cfg.drop).range(50.0..=10000.0)).labelled_by(label.id);
                    Self::track_route_field(&field, "focus-reach");
                };
                if compact {
                    ui.horizontal_wrapped(reach);
                } else {
                    ui.horizontal(reach);
                }
            }
            ui.data_mut(|d| d.insert_temp(key, cfg));
            let apply = egui::Button::new(t(msg!("Apply supports")));
            if ui.add_enabled(!has_supports || cfg != initial, if compact { apply.wrap() } else { apply }).clicked() {
                self.run("modify", serde_json::json!({"id":id,"supports":cfg}));
            }
            for row in &info.hardware {
                ui.label(format!("{} · {}", row.name, row.quantity));
            }
        });
        if compact && section.body_response.is_some() {
            let key = section.header_response.id.with("open-in-3d");
            let in_3d = self.sheet == crate::Sheet::View3D;
            let changed = ui.data_mut(|d| {
                let old = d.get_temp::<bool>(key);
                d.insert_temp(key, in_3d);
                old.is_some_and(|was| was != in_3d)
            });
            if changed || pitch_focused || section.header_response.clicked() {
                section.header_response.scroll_to_me(Some(egui::Align::Min));
            }
        }
        self.carrier_clash_panel(ui, id);
    }

    pub(super) fn focus_route_actions(&mut self, ui: &mut Ui) -> bool {
        if self.tool != Tool::Modify {
            return false;
        }
        if self.ortho_panel(ui) {
            return true;
        }
        let Some(&id) = self.selection.first() else { return false };
        self.elevation_panel(ui);
        let route = self.selected_route();
        let m = &self.session.model;
        if route.is_none() && (self.selection.len() != 1 || !matches!(m.elements.get(id), Some(Element::CableCarrier(_)))) {
            return false;
        }
        let target = route.unwrap_or(id);
        if let Some(route) = route {
            if self.selection.len() == 1
                && let Some(host) = m.run_of(id).and_then(|w| w.carrier).and_then(|g| m.elements.id(g))
            {
                if let Some(text) = carrier_span(m, host, id) {
                    ui.label(text);
                }
                if ui.button(t(msg!("Select host carrier"))).clicked() {
                    self.selection = vec![host];
                    return true;
                }
            }
            if self.selection.len() == 1
                && matches!(m.elements.get(id),Some(Element::Wire(w)) if w.feeder.is_none())
                && ui.button(t(Action::SelectWireRoute.label())).clicked()
            {
                self.act(Action::SelectWireRoute);
                return true;
            }
            if ui.button(t(Action::PreviewRouteCarriers.label())).clicked() {
                self.open_route_carriers(route);
            }
        }
        let info = self.route_details(ui, target);
        if !self.compact_wire(ui, id) {
            self.line_buttons(ui, &info.lines);
        }
        if self.sheet == crate::Sheet::View3D && self.selection.len() == 1 {
            if self.session.model.run_of(id).is_some_and(|r| r.carrier.is_some()) {
                ui.weak(t(msg!("Move the carrier to move this cable.")));
            } else if !super::grips3d::grips(&self.session.model, id).is_empty() {
                ui.weak(t(msg!(
                    "Drag the middle to move, ends to reshape, arrow for height. Hold Ctrl to snap to a wall, slab or carrier."
                )));
            }
        }
        self.passage_panel(ui);
        self.route_edit_buttons(ui);
        let m = &self.session.model;
        let action = |ui: &mut Ui, a: Action| ui.button(t(a.label())).clicked();
        if let Some(route) = route {
            ui.strong(cable_name(m, route, info.mark.as_deref()));
            ui.label(format!("{} · {}", t(msg!("Entire route")), metres(info.length)));
            if !info.status.is_empty() {
                ui.label(format!("{} · {}", t(msg!("Status")), network_status(&info.status)));
                if !matches!(info.status.as_str(), "automatic" | "manual" | "multiple")
                    && ui.button(t(msg!("Outside cable journal"))).clicked()
                {
                    self.cable_network = Some(Default::default());
                }
            }
            let single = self.selection.len() == 1;
            let host = m.elements.get(id).and_then(Element::run).and_then(|w| w.carrier).and_then(|g| m.elements.id(g));
            let main = single && matches!(m.elements.get(id),Some(Element::Wire(w)) if w.feeder.is_none());
            if main && host.is_none() && action(ui, Action::CreateCarrierFromWire) {
                self.act(Action::CreateCarrierFromWire);
            }
        } else if let Some(Element::CableCarrier(host)) = m.elements.get(id) {
            ui.strong(format!("{} · {}", t(&host.type_name), metres(info.length)));
            ui.label(system(&host.system));
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{} · {}", t(msg!("Cables")), info.contents.len()));
                if let Some(fill) = info.fill {
                    ui.add(
                        egui::Label::new(format!("{} · {}", t(msg!("Capacity used (%)")), super::report_display::number(Some(fill), 2)))
                            .wrap_mode(egui::TextWrapMode::Extend),
                    );
                }
            });
            if !info.parts.is_empty() {
                part_counts(ui, info.parts.iter().map(|p| p.kind));
            }
            if !self.compact_carrier(ui, id) {
                self.carrier_service_panel(ui, id, false);
            }
            self.load_panel(ui, id, &info.loads, &info.contents);
            if ui
                .add_enabled(info.can_attach, egui::Button::new(t(Action::AttachExistingWire.label())))
                .on_disabled_hover_text(t(msg!("No overlapping free cable segments")))
                .clicked()
            {
                self.act(Action::AttachExistingWire);
            }
            for (wire, name) in &info.contents {
                if ui
                    .link(name)
                    .on_hover_ui(|ui| {
                        if let Some(text) = carrier_span(&self.session.model, id, *wire) {
                            ui.label(text);
                        }
                    })
                    .clicked()
                {
                    self.selection = vec![*wire];
                }
            }
        }
        ui.separator();
        true
    }
}

pub(super) fn part_counts<'a>(ui: &mut Ui, parts: impl Iterator<Item = &'a str>) {
    let mut counts = [0; 3];
    for part in parts {
        match part {
            "bend" => counts[0] += 1,
            "tee" => counts[1] += 1,
            "reducer" => counts[2] += 1,
            _ => {}
        }
    }
    ui.horizontal_wrapped(|ui| {
        for (label, n) in [msg!("Elbows"), msg!("Tees"), msg!("Reducers")].into_iter().zip(counts) {
            ui.add(egui::Label::new(format!("{} · {n}", t(label))).wrap_mode(egui::TextWrapMode::Extend));
        }
    });
}
