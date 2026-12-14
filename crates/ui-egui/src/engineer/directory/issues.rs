//! A revision-bound view of existing engineering checks, not a second network model.

use super::{BimApp, Element, Guid, Id, Kind, Model, Node, Tool, directory, pick, t};
use crate::{Sheet, Status, lang::tf};
use bimcraft_core::{
    geom::P2,
    low_voltage::{
        addresses, carrier_clashes, load, marking, network, quantity,
        rack::{self, power},
        sks::{self, Endpoint, PortSide},
        sks_reports::port_mark,
        systems::System,
    },
    view3d::P3,
};
use bimcraft_i18n::msg;
use egui::{ComboBox, Context, Ui};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

mod fire;
use crate::low_voltage_ui::acoustics::Panel;
use Severity::{Error, Inapplicable, Skipped, Warning};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Severity {
    Error,
    Warning,
    Skipped,
    Inapplicable,
}

const TYPES: [&str; 12] = [
    msg!("Model"),
    msg!("Marking"),
    msg!("Addressing"),
    msg!("Connections"),
    msg!("Electrical loads"),
    msg!("Rack power"),
    msg!("Clashes"),
    msg!("Documentation"),
    msg!("Zone coverage"),
    msg!("Zone composition"),
    msg!("Notification matrix"),
    msg!("Sound coverage"),
];

#[derive(Clone, Copy)]
enum Detail {
    Addresses(Id),
    Calculation(Id),
    Position(usize),
    Fault(Id, Option<Id>, bool),
    Zone(Id, Id),
    Matrix,
    Sound(Guid),
    Sks(Endpoint),
}

struct Issue {
    kind: usize,
    severity: Severity,
    label: &'static str,
    info: String,
    targets: Vec<Guid>,
    systems: BTreeSet<String>,
    detail: Option<Detail>,
    point: Option<P3>,
    field: Option<marking::Field>,
}

#[derive(Clone, Copy, Default)]
enum Check {
    #[default]
    Checked,
    Missing,
    Unchecked,
}

#[derive(Default)]
struct Report {
    rows: Vec<Issue>,
    model: Check,
    calculations: Check,
    documentation: Check,
}

impl Report {
    fn summary(&self, ui: &mut Ui) {
        ui.strong(t(msg!("Project totals · all systems and branches")));
        let mut counts = [[0usize; 4]; 3];
        for row in &self.rows {
            let group = match row.kind {
                4 | 5 | 11 => 1,
                7 => 2,
                _ => 0,
            };
            counts[group][row.severity as usize] += 1;
        }
        for ((label, status), [errors, warnings, skipped, na]) in
            [(msg!("Network model"), self.model), (msg!("Calculations"), self.calculations), (msg!("Documentation"), self.documentation)]
                .into_iter()
                .zip(counts)
        {
            ui.horizontal_wrapped(|ui| {
                ui.strong(t(label));
                match status {
                    Check::Checked => ui.label(t(msg!("Checked"))),
                    Check::Missing => ui.colored_label(ui.visuals().warn_fg_color, t(msg!("No input data"))),
                    Check::Unchecked => ui.colored_label(ui.visuals().warn_fg_color, t(msg!("Not checked"))),
                };
                ui.label(tf(msg!("Errors: {}"), &[&errors.to_string()]));
                ui.label(tf(msg!("Warnings: {}"), &[&warnings.to_string()]));
                ui.label(tf(msg!("Skipped: {}"), &[&skipped.to_string()]));
                if na > 0 {
                    ui.label(tf(msg!("Not applicable: {}"), &[&na.to_string()]));
                }
            });
        }
    }
}

struct Collect<'a> {
    model: &'a Model,
    systems: BTreeMap<Id, BTreeSet<String>>,
    report: Report,
    has_calculations: bool,
}

fn memberships(node: &Node, system: &str, result: &mut BTreeMap<Id, BTreeSet<String>>) {
    let system = if let Kind::System(code) = &node.kind { code } else { system };
    if let Some(id) = node.object().or(match node.kind {
        Kind::Line(id) => Some(id),
        _ => None,
    }) {
        result.entry(id).or_default().insert(system.to_owned());
    }
    for child in &node.children {
        memberships(child, system, result);
    }
}

impl Collect<'_> {
    fn add(&mut self, kind: usize, severity: Severity, label: &'static str, info: impl Into<String>, ids: &[Id]) -> &mut Issue {
        let systems = ids.iter().flat_map(|id| self.systems.get(id).into_iter().flatten().cloned()).collect();
        let targets = ids.iter().filter_map(|&id| self.model.elements.guid(id)).collect();
        self.report.rows.push(Issue { kind, severity, label, info: info.into(), targets, systems, detail: None, point: None, field: None });
        let index = self.report.rows.len() - 1;
        &mut self.report.rows[index]
    }

    fn missing_inputs(&mut self) {
        if !matches!(self.report.calculations, Check::Unchecked) {
            self.report.calculations = Check::Missing;
        }
    }

    fn lines(&mut self, ctx: &Context, document: u64) {
        let m = self.model;
        let mut seen = BTreeSet::new();
        for (id, g, e) in m.elements.with_guids() {
            let Element::ElectricalLine(line) = e else { continue };
            if addresses::is_sps(line) {
                self.faults(id, line);
                let settings = line.addressing.as_ref().map(|d| d.settings.clone()).unwrap_or_default();
                match addresses::plan(m, id, settings) {
                    Err(_) => {
                        self.report.model = Check::Unchecked;
                        self.add(2, Skipped, msg!("SPS Line Addresses"), t(msg!("Not checked")), &[id]).detail =
                            Some(Detail::Addresses(id));
                    }
                    Ok(plan) if plan.capacity.deficit > 0 => {
                        self.add(2, Error, msg!("SPS address shortage"), plan.capacity.deficit.to_string(), &[id]).detail =
                            Some(Detail::Addresses(id));
                    }
                    _ => {}
                }
            }
            if line.profile == Some(System::Sks) {
                continue;
            }
            self.has_calculations = true;
            let Some(r) = load::line_report(m, id) else {
                self.report.calculations = Check::Unchecked;
                self.add(4, Skipped, msg!("Not checked"), "", &[id]).detail = Some(Detail::Calculation(id));
                continue;
            };
            if r.modes["limit_ma"].is_null() {
                self.add(4, Skipped, msg!("Port limit"), t(msg!("No input data")), &[id]).detail = Some(Detail::Calculation(id));
                self.missing_inputs();
            }
            if r.points.iter().any(|p| p.ma.contains(&None)) {
                self.missing_inputs();
            }
            for p in &r.points {
                if p.ma.contains(&None) {
                    let issue = (p.device, p.port);
                    if seen.insert(issue) {
                        let row = self.add(
                            4,
                            Skipped,
                            msg!("Missing input current"),
                            p.port.map_or_else(String::new, |id| format!("#{id}")),
                            &[p.device],
                        );
                        row.detail = Some(Detail::Calculation(id));
                    }
                }
            }
            let dc = super::calculations::parsed_fields(ctx, egui::Id::new(("dc", document, g)));
            let mut voltage_missing = false;
            for (i, (mode, title)) in [("standby", msg!("Standby")), ("fire", msg!("Fire"))].into_iter().enumerate() {
                let value = &r.modes[mode];
                if value["over_limit"] == true {
                    let text = format!("{} · {} > {} {}", t(title), value["total_ma"], r.modes["limit_ma"], t(msg!("mA")));
                    self.add(4, Error, msg!("Line overload"), text, &[id]).detail = Some(Detail::Calculation(id));
                }
                if r.topology != load::Topology::Radial {
                    continue;
                }
                if let [Some(v), Some(ohm), Some(min)] = dc
                    && v > 0.
                    && v <= 100000.
                    && ohm > 0.
                    && let Ok(result) = r.voltage(i, v, ohm, min)
                    && let Some(point) = result["segments"].as_array().and_then(|s| s.last())
                    && let Some(volts) = point["voltage_v"].as_f64()
                {
                    if point["below_minimum"] != true {
                        continue;
                    }
                    let text = format!("{} · {volts:.3} < {min} {}", t(title), t(msg!("V")));
                    self.add(4, Error, msg!("Below minimum"), text, &[id]).detail = Some(Detail::Calculation(id));
                } else {
                    voltage_missing = true;
                }
            }
            if voltage_missing {
                self.missing_inputs();
                self.add(4, Skipped, msg!("Voltage drop"), t(msg!("No input data")), &[id]).detail = Some(Detail::Calculation(id));
            }
            if matches!(r.topology, load::Topology::Ring | load::Topology::Branched) {
                self.add(4, Inapplicable, msg!("Voltage drop"), t(msg!("Radial lines only")), &[id]).detail = Some(Detail::Calculation(id));
            }
            if r.topology == load::Topology::Unverified {
                self.report.calculations = Check::Unchecked;
                self.add(4, Skipped, msg!("No verified cable route between consecutive devices."), "", &[id]).detail =
                    Some(Detail::Calculation(id));
            }
            if r.source_lines.first() != Some(&id) {
                continue;
            }
            if let [Some(a), Some(end), Some(k), Some(ah)] =
                super::calculations::parsed_fields(ctx, egui::Id::new(("battery", document, m.guid(r.source))))
                && let Ok(result) = r.battery(a, end, k, ah)
                && let Some(required) = result["required_ah"].as_f64()
            {
                if result["status"] != "insufficient_capacity" {
                    continue;
                }
                self.add(4, Error, msg!("Insufficient capacity"), format!("{ah} < {required:.3} {}", t(msg!("Ah"))), &[r.source]).detail =
                    Some(Detail::Calculation(id));
            } else {
                self.missing_inputs();
                self.add(4, Skipped, msg!("Battery capacity"), t(msg!("No input data")), &[r.source]).detail =
                    Some(Detail::Calculation(id));
            }
        }
    }

    fn racks(&mut self) {
        let m = self.model;
        let hosts = m
            .elements
            .with_guids()
            .filter_map(|(id, g, e)| {
                matches!(e, Element::Component(c) if rack::grid(m, c).is_some_and(|grid| grid.kind == rack::Kind::Rack)).then_some((id, g))
            })
            .collect::<Vec<_>>();
        if hosts.is_empty() {
            return;
        }
        let circuit = power::Circuit::read(m);
        let mut seen_unmatched = BTreeSet::new();
        for (host, g) in hosts {
            let result = power::loads::report(m, g, &circuit);
            self.has_calculations = true;
            if !result.missing.is_empty()
                || result.ups.iter().any(|u| !u.missing.is_empty() || u.minutes.is_none())
                || result.poe.switches.values().any(|s| s.base_w.is_none() || s.budget_w.is_none())
            {
                self.missing_inputs();
            }
            let mut add = |error, label, info, id| {
                let row = self.add(5, if error { Error } else { Warning }, label, info, &[id]);
                row.systems.insert("sks".into());
                row.detail = Some(Detail::Calculation(host));
            };
            for (id, switch) in result.poe.switches {
                if switch.overload {
                    let info =
                        switch.budget_w.map_or_else(String::new, |budget| format!("{:.3} > {budget} {}", switch.required_w, t(msg!("W"))));
                    add(true, msg!("PoE budget exceeded"), info, id);
                }
                for (port, p) in switch.ports {
                    use power::poe::Issue::*;
                    let Some(issue) = p.issue else { continue };
                    let (error, label, target) = match issue {
                        PortOverload => (true, msg!("PoE port limit exceeded"), id),
                        PortDisabled => (true, msg!("PoE disabled on this port"), id),
                        SwitchUnconfigured => (false, msg!("Configure switch PoE"), id),
                        MissingCameraWatts => (false, msg!("Missing camera demand"), p.camera),
                    };
                    let watts =
                        p.required_w.zip(p.limit_w).map_or_else(String::new, |(w, max)| format!(" · {w:.3} > {max} {}", t(msg!("W"))));
                    let info = format!("{} {port:02} · #{}{watts}", t(msg!("Port")), if target == id { p.camera } else { id });
                    add(error, label, info, target);
                }
            }
            for u in result.ups {
                if u.overload {
                    add(true, msg!("UPS overload"), format!("{:.3} {}", u.watts, t(msg!("W"))), u.device);
                } else if u.meets_requirement == Some(false) {
                    add(
                        true,
                        msg!("UPS runtime below requirement"),
                        u.minutes.map_or_else(String::new, |n| format!("{n:.2} {}", t(msg!("min")))),
                        u.device,
                    );
                } else if u.outside_curve {
                    add(false, msg!("UPS load outside the runtime curve"), format!("{:.3} {}", u.watts, t(msg!("W"))), u.device);
                }
            }
            for u in result.poe.unmatched {
                if seen_unmatched.insert((u.camera, u.panel.device, u.panel.port)) {
                    add(false, msg!("No patch cord to a switch"), format!("#{} · {:02}", u.panel.device, u.panel.port), u.camera);
                }
            }
        }
    }
}

fn collect(m: &Model, ctx: &Context, document: u64, sound: &Panel) -> Report {
    let mut c = Collect { model: m, systems: BTreeMap::new(), report: Report::default(), has_calculations: false };
    memberships(&directory(m), "", &mut c.systems);
    if let Err(error) = m.check() {
        c.add(0, Error, msg!("Model check failed"), error, &[]);
    }
    for (field, label) in [(marking::Field::Mark, msg!("Duplicate mark")), (marking::Field::Address, msg!("Duplicate equipment address"))] {
        for duplicate in marking::duplicate_values(m, field) {
            c.add(1, Error, label, duplicate.value, &duplicate.ids).field = Some(field);
        }
    }
    for row in network::report(m)["rows"].as_array().into_iter().flatten() {
        if let (Some(id), Some(status)) = (row["wire"].as_u64(), row["status"].as_str())
            && !matches!(status, "manual" | "automatic" | "ready")
        {
            // Use the shared label's source-independent value, already localized by the cable journal.
            c.add(3, Warning, "", crate::low_voltage_ui::network::status(status), &[id]);
        }
    }
    for channel in sks::rows(&sks::links(m)) {
        let Some(mut port) = channel.patch else { continue };
        let label = match (channel.rear_line, channel.front_line) {
            (None, Some(_)) => {
                port.side = PortSide::Rear;
                msg!("Break: no cable on the rear port.")
            }
            (Some(_), None)
                if channel
                    .outlet
                    .and_then(|end| sks::device(m, end.device))
                    .is_some_and(|device| device.category == bimcraft_core::family::Category::DataOutlet) =>
            {
                msg!("Break: no patch cord on the front port.")
            }
            _ => continue,
        };
        let row = c.add(3, Warning, label, port_mark(m, port), &[port.device]);
        row.systems.insert("sks".into());
        row.detail = Some(Detail::Sks(port));
    }
    c.lines(ctx, document);
    c.racks();
    c.fire_zones(sound);
    let carriers = m.elements.iter().filter_map(|(&id, e)| matches!(e, Element::CableCarrier(_)).then_some(id)).collect::<Vec<_>>();
    match carrier_clashes::check(m, &carriers) {
        Ok(hits) => {
            for h in hits {
                c.add(6, Error, msg!("Structural clash"), format!("#{}", h.obstacle), &[h.carrier]).point = Some(h.at);
            }
        }
        Err(error) => {
            c.report.model = Check::Unchecked;
            c.add(6, Skipped, msg!("Clash check failed"), error, &[]);
        }
    }
    if !c.has_calculations {
        c.report.calculations = Check::Missing;
    }
    match quantity::review(m) {
        Ok((has_rows, warnings)) => {
            if !has_rows {
                c.report.documentation = Check::Missing;
            }
            for warning in warnings {
                let info = warning
                    .product
                    .as_ref()
                    .and_then(crate::engineer::report_display::product_warning)
                    .unwrap_or_else(|| crate::engineer::report_display::specification_warning(&warning.message));
                let row = c.add(7, Warning, "", info, &warning.ids);
                if let quantity::Cause::Position(n) = warning.cause {
                    row.targets.clear();
                    row.detail = Some(Detail::Position(n));
                }
            }
        }
        Err(error) => {
            c.report.documentation = Check::Unchecked;
            c.add(7, Skipped, msg!("Specification"), error, &[]);
        }
    }
    c.report.rows.sort_by_key(|row| (row.severity, row.kind));
    c.report
}

#[derive(Default)]
pub(crate) struct Review {
    stamp: Option<(Guid, u64, u64, crate::lang::Lang)>,
    report: Arc<Report>,
    system: Option<String>,
    severity: Option<Severity>,
    kind: Option<usize>,
}

fn slot() -> egui::Id {
    egui::Id::new("network-issues")
}

fn filter<T: Clone + PartialEq>(ui: &mut Ui, name: &str, value: &mut Option<T>, options: impl IntoIterator<Item = (T, String)>) {
    let options = options.into_iter().collect::<Vec<_>>();
    let title = value.as_ref().and_then(|v| options.iter().find(|(key, _)| v == key)).map_or(name, |(_, text)| text);
    ComboBox::from_id_salt(name).height(360.).selected_text(title).show_ui(ui, |ui| {
        ui.selectable_value(value, None, t(msg!("All")));
        for (key, text) in options {
            ui.selectable_value(value, Some(key), text);
        }
    });
}

enum Jump {
    Target(Guid, Option<P3>, Option<marking::Field>),
    Detail(Detail),
}

fn severity(value: Severity) -> &'static str {
    t(match value {
        Error => msg!("Error"),
        Warning => msg!("Warning"),
        Skipped => msg!("Skipped"),
        Inapplicable => msg!("Not applicable"),
    })
}

impl BimApp {
    pub(super) fn open_network_issues(&mut self) {
        self.network_review.get_or_insert_with(Default::default);
    }

    pub(in crate::engineer) fn show_calculation_page(&mut self) {
        self.focus_layout.review_calculations = true;
    }

    pub(crate) fn close_network_review(&mut self) {
        self.network_review = None;
        self.calculations = None;
    }

    pub(crate) fn dismiss_calculation(&mut self) {
        if self.focus_layout.navigator.is_none() && self.calculations.as_ref().is_some_and(|state| state.deferred_systems) {
            self.focus_layout.navigator = Some(crate::engineer::layout::Navigator::Systems);
        }
        self.close_network_review();
    }

    pub(crate) fn network_review_window(&mut self, ctx: &Context) {
        let mut review = self.network_review.take();
        let calculations = self.active_calculations();
        if review.is_none() && !calculations {
            return;
        }
        let mut open = true;
        let mut jump = None;
        let mut show_calculations = self.focus_layout.review_calculations;
        let paired = review.is_some() && calculations;
        let (rect, side_by_side) = self.focus_layout.review_rect(ctx.content_rect(), paired);
        let m = self.session.model.clone();
        let stamp = (self.session.revision(), super::calculations::inputs_version(ctx), self.acoustics.version, crate::lang::get());
        if let Some(state) = &mut review
            && state.stamp != Some(stamp)
        {
            state.report = Arc::new(collect(&m, ctx, self.focus_document, &self.acoustics));
            state.stamp = Some(stamp);
        }
        let mut refresh = false;
        let title = if review.is_some() { msg!("Network issues") } else { msg!("Live calculations") };
        egui::Window::new(t(title)).id(slot()).open(&mut open).fixed_pos(rect.min).fixed_size(rect.size()).collapsible(false).show(
            ctx,
            |ui| {
                if paired && !side_by_side {
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut show_calculations, false, t(msg!("Issues")));
                        ui.selectable_value(&mut show_calculations, true, t(msg!("Calculations")));
                    });
                    ui.separator();
                }
                let mut issues = |ui: &mut Ui, state: &mut Review, jump: &mut Option<Jump>| {
                    egui::ScrollArea::vertical().id_salt("issues").auto_shrink([false, false]).show(ui, |ui| {
                        Self::issue_panel(ui, &m, state, jump, &mut refresh);
                    });
                };
                let calc = |ui: &mut Ui, app: &mut Self| {
                    egui::ScrollArea::vertical().id_salt("calculations").auto_shrink([false, false]).show(ui, |ui| {
                        app.calculation_panel(ui);
                    });
                };
                if side_by_side {
                    ui.columns(2, |cols| {
                        if let Some(state) = &mut review {
                            issues(&mut cols[0], state, &mut jump);
                        }
                        cols[1].strong(t(msg!("Calculations")));
                        calc(&mut cols[1], self);
                    });
                } else if calculations && (review.is_none() || show_calculations) {
                    calc(ui, self);
                } else if let Some(state) = &mut review {
                    issues(ui, state, &mut jump);
                }
            },
        );
        if !open {
            self.dismiss_calculation();
            return;
        }
        if refresh && let Some(state) = &mut review {
            state.stamp = None;
            ctx.request_repaint();
        }
        self.network_review = review;
        self.focus_layout.review_calculations = show_calculations;
        match jump {
            Some(Jump::Target(g, point, field)) => self.go_to_issue(ctx, g, point, field),
            Some(Jump::Detail(Detail::Fault(id, wire, short))) => self.open_fault_case(id, wire, short),
            Some(Jump::Detail(Detail::Zone(id, level))) => {
                self.open_sheet(Sheet::Plan(level));
                self.open_zone_review(id);
            }
            Some(Jump::Detail(Detail::Matrix)) => self.notification_matrix = true,
            Some(Jump::Detail(Detail::Sound(zone))) => self.acoustics.open_zone(zone),
            Some(Jump::Detail(Detail::Sks(port))) => self.open_sks_trace(port),
            Some(Jump::Detail(Detail::Position(n))) => self.show_specification_row(ctx, n),
            Some(Jump::Detail(Detail::Addresses(id))) => self.open_line_address_settings(id),
            Some(Jump::Detail(Detail::Calculation(id))) => {
                self.open_issue_calculation(id);
                self.show_calculation_page();
            }
            None => {}
        }
    }

    fn issue_panel(ui: &mut Ui, m: &Model, state: &mut Review, jump: &mut Option<Jump>, refresh: &mut bool) {
        state.report.summary(ui);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let systems =
                state.report.rows.iter().flat_map(|r| r.systems.iter()).chain(state.system.iter()).cloned().collect::<BTreeSet<_>>();
            filter(
                ui,
                t(msg!("All systems")),
                &mut state.system,
                systems.into_iter().map(|code| {
                    let name = if code == "soue" {
                        t(msg!("Notification system"))
                    } else if code.is_empty() {
                        t(msg!("No system"))
                    } else {
                        pick::system_label(&code)
                    };
                    let name = name.to_owned();
                    (code, name)
                }),
            );
            filter(
                ui,
                t(msg!("All severities")),
                &mut state.severity,
                [
                    (Error, t(msg!("Errors only")).into()),
                    (Warning, t(msg!("Warnings only")).into()),
                    (Skipped, severity(Skipped).into()),
                    (Inapplicable, severity(Inapplicable).into()),
                ],
            );
            filter(ui, t(msg!("All issue types")), &mut state.kind, TYPES.iter().enumerate().map(|(i, label)| (i, t(label).into())));
            if ui.button(t(msg!("Run checks again"))).clicked() {
                *refresh = true;
            }
        });
        let shown = state
            .report
            .rows
            .iter()
            .filter(|r| {
                state.kind.is_none_or(|k| k == r.kind)
                    && state.severity.is_none_or(|e| e == r.severity)
                    && state.system.as_ref().is_none_or(|s| r.systems.contains(s))
            })
            .collect::<Vec<_>>();
        ui.label(tf(
            msg!("Filtered list: {} of {} · independent of branch selection"),
            &[&shown.len().to_string(), &state.report.rows.len().to_string()],
        ));
        ui.separator();
        if shown.is_empty() {
            ui.weak(t(msg!("No matching issues")));
        }
        for (i, row) in shown.iter().enumerate() {
            ui.push_id(i, |ui| {
                let color = match row.severity {
                    Error => ui.visuals().error_fg_color,
                    Warning => ui.visuals().warn_fg_color,
                    _ => ui.visuals().weak_text_color(),
                };
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(color, severity(row.severity));
                    let title = if row.label.is_empty() {
                        row.info.clone()
                    } else if row.info.is_empty() {
                        t(row.label).into()
                    } else {
                        format!("{} · {}", t(row.label), row.info)
                    };
                    ui.strong(title);
                });
                ui.horizontal_wrapped(|ui| {
                    ui.weak(t(TYPES[row.kind]));
                    for &g in &row.targets {
                        let Some(id) = m.elements.id(g) else { continue };
                        let label = if matches!(m.elements.get(g), Some(Element::ElectricalLine(_))) {
                            msg!("Open branch #{}")
                        } else {
                            msg!("Go to #{}")
                        };
                        if ui.button(tf(label, &[&id.to_string()])).clicked() {
                            *jump = Some(Jump::Target(g, row.point, row.field));
                        }
                    }
                    if let Some(detail) = row.detail {
                        let label = match detail {
                            Detail::Fault(..) => t(msg!("Line faults")).to_owned(),
                            Detail::Zone(..) => t(TYPES[row.kind]).to_owned(),
                            Detail::Matrix => t(msg!("Notification matrix")).to_owned(),
                            Detail::Sound(_) => t(msg!("Sound coverage")).to_owned(),
                            Detail::Sks(_) => t(msg!("Structured Cabling Trace")).to_owned(),
                            Detail::Position(n) => tf(msg!("Specification row {}"), &[&n.to_string()]),
                            Detail::Addresses(_) => t(msg!("SPS Line Addresses")).to_owned(),
                            Detail::Calculation(_) => t(msg!("Live calculations")).to_owned(),
                        };
                        if ui.button(label).clicked() {
                            *jump = Some(Jump::Detail(detail));
                        }
                    }
                });
                ui.separator();
            });
        }
    }

    pub(crate) fn go_to_issue(&mut self, ctx: &Context, g: Guid, point: Option<P3>, field: Option<marking::Field>) {
        let m = &self.session.model;
        let (Some(id), Some(e)) = (m.elements.id(g), m.elements.get(g)) else { return };
        let mut object = Some(id);
        let mut branch = None;
        if let Element::ElectricalLine(line) = e {
            object = m.elements.id(line.source);
            fn find(node: &Node, id: Id) -> Option<&Node> {
                if node.kind == Kind::Line(id) { Some(node) } else { node.children.iter().find_map(|n| find(n, id)) }
            }
            branch = find(&directory(m), id).map(Node::ids);
        }
        let plan = object.and_then(|id| m.elements.get(id)).and_then(|e| m.level_of(e)).and_then(|g| m.elements.id(g));
        let focus = point.or_else(|| match object.and_then(|id| m.elements.get(id))? {
            Element::Component(c) => Some(m.component_room_point(c)),
            e => m.run_geom(e).map(|r| std::array::from_fn(|i| f64::midpoint(r.a[i], r.b[i]))),
        });
        self.focus_layout.navigator = Some(crate::engineer::layout::Navigator::Systems);
        self.network_search = format!("#{id}");
        self.set_tool(Tool::Modify);
        if self.sheet != Sheet::View3D
            && let Some(level) = plan
            && self.sheet != Sheet::Plan(level)
        {
            self.open_sheet(Sheet::Plan(level));
        }
        if let Some(id) = object {
            self.reveal_issue_target(id);
            self.selection = vec![id];
            self.focus_show_properties = Some(id);
            ctx.data_mut(|d| {
                d.remove::<(Id, &'static str)>(crate::properties::locate_property());
                if let Some(field) = field {
                    d.insert_temp(crate::properties::locate_property(), (id, field.parameter()));
                }
            });
        }
        if self.sheet == Sheet::View3D {
            if let Some(at) = focus {
                self.frame_point(at, 3200.);
            }
        } else if let Some(level) = plan
            && let Some(at) = focus
        {
            let at = P2(at[0], at[1]);
            let extent = P2(2200., 1600.);
            self.canvas.show(level, at - extent, at + extent);
        }
        self.network_view.source = Arc::downgrade(&self.session.model);
        self.network_view.line = branch.as_ref().map(|_| id);
        self.network_view.preview = Some((format!("#{id}"), Arc::new(branch.unwrap_or_else(|| BTreeSet::from([id])))));
    }

    pub(crate) fn reveal_issue_target(&mut self, id: Id) {
        let g = self.session.model.guid(id);
        if self.network_view.visibility.as_ref().is_some_and(|v| v.hides(id)) {
            self.network_view.visibility = None;
        }
        if self.issue_target_temporarily_hidden(id) {
            self.temp_reset();
        }
        let Some(e) = self.session.model.elements.get(id) else { return };
        let category = bimcraft_core::graphics::category_of(&self.session.model, e);
        let graphics = self.graphics_shown();
        if graphics.hidden_by(category).is_some() || graphics.elements.get(&g).is_some_and(|o| o.hidden) {
            self.reveal_issue_hidden();
            self.status = Status { text: t(msg!("Hidden object temporarily revealed")).into(), error: false };
        }
    }
}
