//! Two-click copper connections and their working structural diagram.

use bimcraft_core::ids::Id;
use bimcraft_core::low_voltage::sks::{self, Device, Endpoint, Link, PortSide};
use bimcraft_i18n::msg;
use egui::{ComboBox, Ui};
use serde_json::json;

use crate::BimApp;
use crate::lang::{t, tf};
use crate::popup;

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
        let mut export = false;
        let mut close = false;
        let response =
            popup::Modal::new(egui::Id::new("sks-window"), t(title)).width(if dialog.report { 710.0 } else { 510.0 }).show(ctx, |ui| {
                popup::body(ui, |ui| {
                    if dialog.report {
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
