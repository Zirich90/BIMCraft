//! Two-click copper connections and their working structural diagram.

#[path = "sks/reports.rs"]
mod reports;
pub(crate) use reports::ReportsWindow;

use bimcraft_core::family::Category;
use bimcraft_core::geom::P2;
use bimcraft_core::ids::{Guid, Id};
use bimcraft_core::low_voltage::rack::Layout;
use bimcraft_core::low_voltage::sks::{self, Device, Endpoint, Link, PortSide, Trace, TraceIssue, TraceStep};
use bimcraft_core::model::{Component, Element, Model};
use bimcraft_i18n::msg;
use egui::{ComboBox, Ui};
use serde_json::{Value, json};

use crate::lang::{t, tf};
use crate::popup;
use crate::{BimApp, Sheet};

pub(crate) struct SksDialog {
    ends: [Option<Id>; 2],
    ports: [Option<usize>; 2],
    route: bool,
    report: bool,
    notice: String,
}

#[cfg(test)]
impl SksDialog {
    pub(crate) fn set_test_ports(&mut self, first: usize, second: usize) {
        self.ports = [Some(first), Some(second)];
    }
}

impl BimApp {
    pub(crate) fn open_sks(&mut self, report: bool) {
        let mut picked = self.selection.iter().copied().filter(|&id| sks::device(&self.session.model, id).is_some());
        self.sks_dialog =
            Some(SksDialog { ends: [picked.next(), picked.next()], ports: [None; 2], route: true, report, notice: String::new() });
    }

    pub(crate) fn sks_window(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.sks_dialog.take() else { return };
        let devices: Vec<Device> =
            self.session.model.elements.keys().copied().filter_map(|id| sks::device(&self.session.model, id)).collect();
        let links = sks::links(&self.session.model);
        let title = if dialog.report { msg!("Structured Cabling Diagram") } else { msg!("Connect Ports") };
        let mut connect = None;
        let mut focus = None;
        let mut disconnect = None;
        let mut export = false;
        let mut close = false;
        let response =
            popup::Modal::new(egui::Id::new("sks-window"), t(title)).width(if dialog.report { 710.0 } else { 510.0 }).show(ctx, |ui| {
                popup::body(ui, |ui| {
                    if dialog.report {
                        let cords = sks::cords(&self.session.model, &links);
                        if !cords.is_empty() {
                            ui.strong(format!(
                                "{} · {}   /   {} · {}",
                                t(msg!("Patch cords")),
                                cords.len(),
                                t(msg!("To connect")),
                                cords.iter().filter(|c| !c.connected).count()
                            ));
                        }
                        let rows = sks::rows(&links);
                        if rows.is_empty() {
                            ui.label(t(msg!("Connect two network devices to start the diagram.")));
                        }
                        egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                            egui::Grid::new("sks-diagram").striped(true).show(ui, |ui| {
                                for title in [msg!("Switch"), msg!("Patch Panel"), msg!("Outlet or Switch"), msg!("Cable")] {
                                    ui.strong(t(title));
                                }
                                ui.end_row();
                                for row in rows {
                                    for end in [row.switch, row.patch, row.outlet] {
                                        if let Some(end) = end
                                            && let Some(info) = devices.iter().find(|d| d.id == end.device)
                                        {
                                            let caption = if end.side == PortSide::Front {
                                                format!("{} · {:02} ↔ {:02}", info.name, end.port, end.port)
                                            } else {
                                                format!("{} · {:02}", info.name, end.port)
                                            };
                                            if ui.link(caption).clicked() {
                                                focus = Some(end.device);
                                            }
                                        } else {
                                            ui.label("—");
                                        }
                                    }
                                    ui.horizontal(|ui| {
                                        for (id, routed) in [(row.front_line, row.front_routed), (row.rear_line, row.rear_routed)] {
                                            if let Some(id) = id {
                                                if routed {
                                                    ui.label(t(msg!("Routed")));
                                                } else if ui.button(t(msg!("Route Cable"))).clicked()
                                                    && let Some(link) = links.iter().find(|link| link.id == id)
                                                {
                                                    connect = Some((link.ends, true));
                                                }
                                                if ui.small_button("×").on_hover_text(t(msg!("Disconnect"))).clicked() {
                                                    disconnect = Some(id);
                                                }
                                            }
                                        }
                                    });
                                    ui.end_row();
                                }
                            });
                        });
                    } else {
                        device_choice(ui, "sks-first", msg!("First Device"), &mut dialog.ends[0], &devices);
                        device_choice(ui, "sks-second", msg!("Second Device"), &mut dialog.ends[1], &devices);
                        if let Some((a, b)) = picked_devices(&devices, dialog.ends) {
                            if let Some([left, right]) = sks::compatible_sides(a.category, b.category) {
                                port_choice(ui, "sks-from", a, left, &links, &mut dialog.ports[0]);
                                port_choice(ui, "sks-to", b, right, &links, &mut dialog.ports[1]);
                            } else {
                                ui.label(t(msg!("These devices have no compatible copper ports.")));
                            }
                        }
                        ui.checkbox(&mut dialog.route, t(msg!("Draw Cable on Plan")));
                    }
                    if !dialog.notice.is_empty() {
                        ui.label(&dialog.notice);
                    }
                });
                ui.horizontal(|ui| {
                    if dialog.report {
                        export = ui.add_enabled(!links.is_empty(), egui::Button::new(t(msg!("Export PDF")))).clicked();
                    } else {
                        let ends = selected_ports(&devices, &links, &dialog);
                        if ui.add_enabled(ends.is_some(), egui::Button::new(t(msg!("Connect")))).clicked()
                            && let Some(ends) = ends
                        {
                            connect = Some((ends, dialog.route));
                        }
                    }
                    close = ui.button(t(msg!("Close"))).clicked();
                });
            });
        if let Some((ends, route)) = connect {
            let [a, b] = ends;
            match self.exec(
                "sks_connect",
                &json!({"from":{"device":a.device,"port":a.port},
                "to":{"device":b.device,"port":b.port},"route":route}),
            ) {
                Ok(_) if !dialog.report => return,
                Ok(_) => dialog.notice.clear(),
                Err(error) => dialog.notice = error,
            }
        }
        if let Some(id) = disconnect {
            match self.exec("delete", &json!({"ids":[id]})) {
                Ok(_) => dialog.notice.clear(),
                Err(error) => dialog.notice = error,
            }
        }
        if let Some(id) = focus {
            self.selection = vec![id];
            return;
        }
        if export {
            let chooser = rfd::AsyncFileDialog::new().add_filter("PDF", &["pdf"]).set_file_name("sks.pdf");
            self.ask_file(ctx, chooser, true, |app, path| {
                app.run("sks_network", json!({"path":path}));
            });
        }
        if !close && !response.should_close() {
            self.sks_dialog = Some(dialog);
        }
    }
}

fn picked_devices(devices: &[Device], ends: [Option<Id>; 2]) -> Option<(&Device, &Device)> {
    let [a, b] = ends;
    let (a, b) = (a?, b?);
    if a == b {
        return None;
    }
    Some((devices.iter().find(|d| d.id == a)?, devices.iter().find(|d| d.id == b)?))
}

fn selected_ports(devices: &[Device], links: &[Link], dialog: &SksDialog) -> Option<[Endpoint; 2]> {
    let (a, b) = picked_devices(devices, dialog.ends)?;
    let [left, right] = sks::compatible_sides(a.category, b.category)?;
    let pick = |info: &Device, side, port: Option<usize>| {
        let port = port?;
        (!sks::occupied(links, info.id, side).contains(&port) && (1..=info.ports).contains(&port)).then_some(Endpoint {
            device: info.id,
            side,
            port,
        })
    };
    Some([pick(a, left, dialog.ports[0])?, pick(b, right, dialog.ports[1])?])
}

fn device_choice(ui: &mut Ui, key: &str, label: &str, current: &mut Option<Id>, devices: &[Device]) {
    let selected = devices.iter().find(|d| Some(d.id) == *current).map_or(t(msg!("Select Device")), |d| d.name.as_str());
    ui.horizontal(|ui| {
        let label = ui.label(t(label));
        ComboBox::from_id_salt(key)
            .selected_text(selected)
            .show_ui(ui, |ui| {
                for d in devices {
                    ui.selectable_value(current, Some(d.id), &d.name);
                }
            })
            .response
            .labelled_by(label.id);
    });
}

fn port_choice(ui: &mut Ui, key: &str, info: &Device, side: PortSide, links: &[Link], port: &mut Option<usize>) {
    let busy = sks::occupied(links, info.id, side);
    let free: Vec<_> = (1..=info.ports).filter(|number| !busy.contains(number)).collect();
    if port.is_some_and(|number| !free.contains(&number)) {
        *port = None;
    }
    if let [number] = free.as_slice() {
        *port = Some(*number);
    }
    let title = match side {
        PortSide::Front => msg!("Front Port"),
        PortSide::Rear => msg!("Rear Port"),
        PortSide::Switch => msg!("Switch Port"),
        PortSide::Outlet => msg!("Outlet Jack"),
    };
    ui.horizontal(|ui| {
        let label = ui.label(t(title));
        ComboBox::from_id_salt(key)
            .selected_text(port.map_or_else(|| t(msg!("Select Port")).to_owned(), |port| format!("{port:02}")))
            .show_ui(ui, |ui| {
                for number in free {
                    ui.selectable_value(port, Some(number), format!("{number:02}"));
                }
            })
            .response
            .labelled_by(label.id);
        ui.label(tf(msg!("{} / {} occupied"), &[&busy.len().to_string(), &info.ports.to_string()]));
    });
}

const TRACE_WINDOW: &str = "sks-trace";

pub(crate) struct TraceWindow {
    project: u64,
    device: Guid,
    port: usize,
    side: PortSide,
    revision: Option<Guid>,
    path: Option<Trace>,
}

impl BimApp {
    pub(crate) fn trace_selected_sks(&mut self) {
        if let [id] = self.selection.as_slice()
            && let Some(info) = sks::device(&self.session.model, *id)
        {
            self.open_sks_trace(Endpoint { device: *id, port: 1, side: info.default_side() });
        }
    }

    pub(crate) fn open_sks_trace(&mut self, end: Endpoint) {
        let model = &self.session.model;
        self.sks_trace = Some(TraceWindow {
            project: model.uid,
            device: model.guid(end.device),
            port: end.port,
            side: end.side,
            revision: None,
            path: None,
        });
    }

    pub(crate) fn sks_trace_path(&mut self) -> Option<&Trace> {
        if self.sks_trace.as_ref()?.project != self.session.model.uid {
            self.sks_trace = None;
            return None;
        }
        let state = self.sks_trace.as_mut()?;
        let revision = self.session.revision();
        if state.revision != Some(revision) {
            let m = &self.session.model;
            state.path = m
                .elements
                .id(state.device)
                .and_then(|device| sks::trace(m, &sks::links(m), Endpoint { device, port: state.port, side: state.side }));
            state.revision = Some(revision);
        }
        state.path.as_ref()
    }

    pub(crate) fn sks_trace_window(&mut self, ctx: &egui::Context) {
        let Some(state) = self.sks_trace.as_ref().filter(|state| state.project == self.session.model.uid) else {
            self.sks_trace = None;
            return;
        };
        let m = self.session.model.clone();
        let info = m.elements.id(state.device).and_then(|id| sks::device(&m, id));
        let (mut port, mut side) = (state.port, state.side);
        let show_cabinet = self.interface == crate::settings::Interface::Engineer;
        let bounds = ctx.content_rect();
        let position = if show_cabinet { bounds.left_top() + egui::vec2(24., 110.) } else { bounds.right_top() + egui::vec2(-425., 95.) };
        let path = self.sks_trace_path();
        let mut open = true;
        let mut plan = None;
        let mut cabinet = None;
        egui::Window::new(t(msg!("Structured Cabling Trace")))
            .id(egui::Id::new(TRACE_WINDOW))
            .open(&mut open)
            .default_width(380.)
            .max_width(400.)
            .default_pos(position)
            .show(ctx, |ui| {
                if let Some(info) = &info
                    && let Some(Element::Component(component)) = m.elements.get(info.id)
                {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(trace_caption(component, info.id));
                        if info.ports > 1 {
                            ComboBox::from_id_salt("sks-trace-port").selected_text(format!("{} {port:02}", t(msg!("Port")))).show_ui(
                                ui,
                                |ui| {
                                    for i in 1..=info.ports {
                                        ui.selectable_value(&mut port, i, format!("{i:02}"));
                                    }
                                },
                            );
                        }
                        if info.category == Category::PatchPanel {
                            ui.selectable_value(&mut side, PortSide::Front, trace_side(PortSide::Front));
                            ui.selectable_value(&mut side, PortSide::Rear, trace_side(PortSide::Rear));
                        }
                    });
                }
                let Some(path) = path else {
                    ui.weak(t(msg!("The starting port is no longer available.")));
                    return;
                };
                ui.separator();
                egui::ScrollArea::vertical().max_height(350.).show(ui, |ui| {
                    let issue = match path.issue {
                        Some(TraceIssue::FreePort) => msg!("Free port"),
                        Some(TraceIssue::MissingFront) => msg!("Break: no patch cord on the front port."),
                        Some(TraceIssue::MissingRear) => msg!("Break: no cable on the rear port."),
                        None => msg!("Channel connected"),
                    };
                    if path.issue.is_some() {
                        ui.colored_label(ui.visuals().warn_fg_color, t(issue));
                    } else {
                        ui.strong(t(issue));
                    }
                    let mut port_row = |ui: &mut Ui, end| {
                        trace_port_row(ui, &m, end, path.start, &mut plan, show_cabinet.then_some(&mut cabinet));
                    };
                    port_row(ui, path.steps.first().map_or(path.start, |step| step.ends()[0]));
                    for (i, step) in path.steps.iter().enumerate() {
                        ui.indent(("sks-trace-cable", i), |ui| match step {
                            TraceStep::Cable { line, routed, .. } => {
                                ui.label(format!(
                                    "↓ {} №{line} · {}",
                                    t(msg!("Cable")),
                                    t(if *routed { msg!("Routed") } else { msg!("Not routed") })
                                ));
                            }
                            TraceStep::Patch { .. } => {
                                ui.weak(format!("↓ {}", t(msg!("Same numbered patch channel"))));
                            }
                        });
                        port_row(ui, step.ends()[1]);
                    }
                });
            });
        if !open {
            self.sks_trace = None;
            return;
        }
        if let Some(info) = info
            && self.sks_trace.as_ref().is_some_and(|state| state.port != port || state.side != side)
        {
            self.open_sks_trace(Endpoint { device: info.id, port, side });
        }
        if let Some(id) = plan {
            self.sks_trace_plan_device(id);
        }
        if let Some(end) = cabinet {
            self.show_rack_port(ctx, end);
        }
    }

    pub(crate) fn show_rack_port(&mut self, ctx: &egui::Context, end: Endpoint) {
        let m = &self.session.model;
        let Some(Element::Component(c)) = m.elements.get(end.device) else { return };
        let Some(Layout::Member { cabinet, .. }) = c.rack else { return };
        let Some(host) = m.elements.id(cabinet) else { return };
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new(("cabinet", m.uid, cabinet)), true);
            d.insert_temp(egui::Id::new(("sks-trace-reveal", m.uid, cabinet)), (m.guid(end.device), end.port));
        });
        self.sks_trace_plan_device(host);
    }

    fn sks_trace_plan_device(&mut self, id: Id) {
        let model = &self.session.model;
        let Some(Element::Component(component)) = model.elements.get(id) else { return };
        let Some(level) = model.elements.id(component.level) else { return };
        let at = component.at;
        let extent = P2(1800., 1800.);
        self.open_sheet(Sheet::Plan(level));
        self.canvas.show(level, at - extent, at + extent);
        self.selection = vec![id];
    }
}

fn trace_caption(component: &Component, id: Id) -> String {
    let label =
        component.params.get("Mark").and_then(Value::as_str).filter(|mark| !mark.trim().is_empty()).unwrap_or_else(|| t(&component.family));
    format!("{label} №{id}")
}

fn trace_side(side: PortSide) -> &'static str {
    match side {
        PortSide::Front => t(msg!("Front face")),
        PortSide::Rear => t(msg!("Rear face")),
        PortSide::Switch | PortSide::Outlet => "RJ45",
    }
}

fn trace_port_row(
    ui: &mut Ui,
    model: &Model,
    end: Endpoint,
    start: Endpoint,
    plan: &mut Option<Id>,
    cabinet: Option<&mut Option<Endpoint>>,
) {
    let Some(Element::Component(component)) = model.elements.get(end.device) else { return };
    ui.horizontal_wrapped(|ui| {
        if ui
            .link(format!("{} · {} {:02}", trace_caption(component, end.device), trace_side(end.side), end.port))
            .on_hover_text(t(msg!("Show device on plan")))
            .clicked()
        {
            *plan = Some(end.device);
        }
        if let Some(cabinet) = cabinet
            && matches!(component.rack, Some(Layout::Member { .. }))
            && ui.small_button(t(msg!("Show on cabinet face"))).clicked()
        {
            *cabinet = Some(end);
        }
        if end == start {
            ui.weak(t(msg!("Trace start")));
        }
    });
}
