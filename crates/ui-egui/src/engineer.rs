//! Focus uses the ordinary component tool, cable routes and named terminals.
pub(crate) mod auto_route;
mod carrier_clashes;
pub(crate) mod carriers;
mod chrome;
pub(crate) mod directory;
mod installation;
pub(crate) mod layout;
pub(crate) mod library;
mod passages;
pub(crate) mod passport;
pub(crate) mod pick;
mod placement;
pub(crate) use placement::{TypeChange, display_height as display_length, localized_length, parse_length};
pub(crate) mod report_display;

pub(crate) mod grips3d;
pub(crate) mod orthogonal;
pub(crate) mod precision;
mod rack;
mod route_edit;
pub(crate) mod routing3d;
mod schedule_row;
mod shape;
pub(crate) mod sheet_review;
pub(crate) mod space;
mod symbols;
pub(crate) mod workflow;
use crate::{BimApp, Status, Tool, icons::Icon, lang::t};
pub(crate) use bimcraft_core::low_voltage::load::connected_load;
use bimcraft_core::{
    low_voltage::{equipment, route_head, route_members},
    model::{Element, Guid, Model},
};
use bimcraft_i18n::msg;
use egui::Ui;
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PanelFocus {
    Sheets,
    Line,
    Nodes,
    Spec,
}

struct Device {
    family: &'static str,
    icon: Icon,
    system: &'static str,
    ports: &'static [(&'static str, &'static str, &'static str)],
}
// Starter terminal sets, editable in the project. No manufacturer's electrical ratings are inferred.
// Palette rows: security and fire, communications, electrical equipment.
const DEVICES: &[&[Device]] = &[
    &[
        Device { family: msg!("Camera"), icon: Icon::Cctv, system: "sot", ports: &[("Ethernet", "sot", "data"), ("DC", "dc", "dc")] },
        Device { family: msg!("Video Recorder"), icon: Icon::Recorder, system: "sot", ports: &[("Ethernet", "sot", "data")] },
        Device {
            family: msg!("Card Reader"),
            icon: Icon::CardReader,
            system: "skud",
            ports: &[("Data", "skud", "data"), ("DC", "dc", "dc")],
        },
        Device { family: msg!("Smoke Detector"), icon: Icon::SmokeDetector, system: "sps", ports: &[("АЛС", "sps", "als")] },
        Device {
            family: msg!("Fire Alarm Panel"),
            icon: Icon::FirePanel,
            system: "sps",
            ports: &[("АЛС 1", "sps", "als"), ("АЛС 2", "sps", "als"), ("L/N", "power", "ac"), ("24 V", "dc", "dc")],
        },
    ],
    &[
        Device { family: msg!("Rack"), icon: Icon::Rack, system: "", ports: &[] },
        Device { family: msg!("Patch Panel"), icon: Icon::PatchPanel, system: "sks", ports: &[] },
        Device { family: msg!("Network Switch"), icon: Icon::NetworkSwitch, system: "lan", ports: &[] },
        Device { family: msg!("Master clock"), icon: Icon::Clock, system: "", ports: &[] },
    ],
    &[
        Device { family: msg!("Outlet"), icon: Icon::Device, system: "power", ports: &[("L/N", "power", "ac")] },
        Device { family: msg!("DIN module"), icon: Icon::DinModule, system: "", ports: &[] },
        Device { family: msg!("Distribution Board"), icon: Icon::Equipment, system: "power", ports: &[("L/N", "power", "ac")] },
    ],
];

#[test]
fn focus_device_palette_has_distinct_icons() {
    let mut icons = std::collections::HashSet::new();
    for row in DEVICES {
        assert!(row.len() <= 5);
        for device in *row {
            assert!(icons.insert(device.icon), "{}", device.family);
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PortCheck {
    Current,
    CableLength,
    ApparentPower,
}
impl BimApp {
    fn pick_engineer_device(&mut self, d: &Device) {
        let lang = self.session.model.language;
        let name = if self.session.model.families.contains_key(d.family) { d.family } else { lang.word(d.family) };
        if !self.session.model.families.contains_key(name)
            && let Some(definition) = equipment::definition(lang, d.family)
            && self.run("family", definition).is_none()
        {
            return;
        }
        if let Some(ty) = self
            .session
            .model
            .families
            .get(name)
            .and_then(|f| f.types.keys().find(|k| d.family == "Outlet" && *k == "Low 300").or_else(|| f.types.keys().next()))
            .cloned()
        {
            self.choose_device(name.to_owned(), ty);
        } else {
            self.status = Status { text: format!("{} · {}", t(msg!("Missing family")), name), error: true };
        }
    }

    pub(crate) fn engineer_place(&mut self, params: Value) -> Option<Value> {
        let name = params["family"].as_str()?;
        let Some(device) = symbols::starter(&self.session.model, name) else {
            return self.run("component", params);
        };
        let mut script = format!("@device = component {params}\n");
        let custom = self.session.model.families.get(name).is_some_and(|f| {
            params["type"]
                .as_str()
                .or_else(|| f.types.keys().next().map(String::as_str))
                .is_some_and(|ty| f.device_passports.contains_key(ty))
        });
        if !custom {
            if bimcraft_core::low_voltage::systems::System::named(device.system).is_some() {
                script.push_str(&format!("modify {}\n", json!({"id":"@device","systems":[device.system]})));
            }
            for &(name, system, purpose) in device.ports {
                script.push_str(&format!(
                    "electrical_terminal {}\n",
                    json!({"device":"@device","name":name,"purpose":purpose,"system":system})
                ));
            }
        }
        if !self.session.model.families.get(name).is_some_and(|f| f.device_symbol(params["type"].as_str().unwrap_or_default()).is_some())
            && let Some(definition) = symbols::missing_symbol(&self.session.model, name)
        {
            script.push_str(&format!("family {definition}\n"));
        }
        // Opt-in only. Keep placement, ports and the existing fill-only command in one undo step.
        if self.mark_camera_series && device.family == "Camera" {
            let mark = json!({"ids":["@device.id"], "mark":self.marking_templates.mark, "start":self.marking_templates.start,
                "address":null, "mode":"fill", "apply":true});
            script.push_str(&format!("equipment_marking {mark}\n"));
        }
        match self.exec_script(&script) {
            Ok(results) => {
                self.status = Status::default();
                results.into_iter().next()
            }
            Err(text) => {
                self.status = Status { text, error: true };
                None
            }
        }
    }

    pub(crate) fn engineer_port_check(&self, guid: Guid) -> Option<PortCheck> {
        let Element::ElectricalTerminal(port) = self.session.model.elements.get(guid)? else { return None };
        match port.purpose.as_str() {
            "als" | "dc" => Some(PortCheck::Current),
            "data" => Some(PortCheck::CableLength),
            "ac" => Some(PortCheck::ApparentPower),
            _ => None,
        }
    }

    fn focus_parameters(&mut self, ui: &mut Ui) {
        if self.inspector_tabs(ui) {
            return;
        }
        if let Some((owner, _)) = self.wire_start_connection
            && let Some(port) = self.wire_ports.get(&owner)
            && let Some(Element::ElectricalTerminal(terminal)) = self.session.model.elements.get(*port)
        {
            ui.strong(format!("{} · {}", terminal.name, pick::system_label(&terminal.system)));
            ui.separator();
        }
        if let [id] = self.selection.as_slice()
            && let Some(Element::Component(c)) = self.session.model.elements.get(*id)
        {
            let owner = self.session.model.guid(*id);
            let name = &c.family;
            ui.strong(symbols::starter(&self.session.model, name).map_or(name.as_str(), |d| t(d.family)));
            ui.weak(placement::type_label(&c.type_name));
            let edit = ui.button(t(msg!("Type passport"))).clicked().then(|| (name.clone(), c.type_name.clone()));
            if !self.session.model.families.get(name).is_some_and(|f| f.device_symbol(&c.type_name).is_some())
                && let Some(definition) = symbols::missing_symbol(&self.session.model, name)
                && ui.button(t(msg!("Add plan symbol to family"))).clicked()
            {
                self.run("family", definition);
            }
            if let Some((family, ty)) = edit {
                self.edit_passport(family, ty, Some(owner));
            }
            self.camera_poe(ui, owner);
            self.cabinet_panel(ui, owner);
            ui.separator();
        } else if self.tool == Tool::Component
            && let Some((name, ty)) = self.placing()
        {
            if ui.button(t(msg!("Choose device type"))).clicked() {
                self.open_device_library();
            }
            if ui.button(t(msg!("Type passport"))).clicked() {
                self.edit_passport(name, ty, None);
            }
            ui.separator();
        }
        let device = self.tool == Tool::Component
            || matches!(self.selection.as_slice(), [id] if matches!(self.session.model.elements.get(*id),Some(Element::Component(_))));
        if device && self.tool == Tool::Modify {
            self.passage_panel(ui);
        }
        if device || self.focus_route_actions(ui) {
            // CollapsingHeader always extends to its text width, even off screen in a scroll area.
            let title = t(msg!("Additional properties"));
            let font = egui::TextStyle::Button.resolve(ui.style());
            let text_width = ui.painter().layout_no_wrap(title.into(), font, ui.visuals().text_color()).size().x;
            let compact = text_width + ui.spacing().indent + ui.spacing().button_padding.x > ui.available_width();
            let response = egui::CollapsingHeader::new(if compact { t("Properties") } else { title })
                .id_salt(title)
                .show(ui, |ui| self.properties(ui));
            if compact {
                response.header_response.on_hover_text(title);
            }
        } else {
            self.properties(ui);
        }
    }

    fn engineer_connections(&mut self, ui: &mut Ui, owner: Guid) {
        let model = self.session.model.clone();
        let Some(device) = model.elements.id(owner) else { return };
        let ports: Vec<_> = model
            .elements
            .with_guids()
            .filter_map(|(_, g, e)| match e {
                Element::ElectricalTerminal(port) if port.device == owner => {
                    Some((g, port.name.clone(), port.system.clone(), port.network_port.is_some()))
                }
                _ => None,
            })
            .collect();
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong(t(msg!("Electrical Terminals")));
            ui.weak(format!("{} #{device}", t(msg!("Instance"))));
        });
        let mut used: BTreeSet<_> = model
            .elements
            .values()
            .filter_map(|e| match e {
                Element::Wire(w) if w.feeder.is_none() => Some(&w.connections),
                _ => None,
            })
            .flatten()
            .filter_map(|c| c.terminal)
            .collect();
        if let Some((alias, ..)) = ports.iter().find(|(g, ..)| {
            matches!(model.elements.get(*g), Some(Element::ElectricalTerminal(p)) if bimcraft_core::low_voltage::sks::camera_ethernet(&model, p))
        }) && let Some(link) = bimcraft_core::low_voltage::sks::camera_link(&model, owner)
            && let Some(Element::ElectricalLine(line)) = model.elements.get(link.id)
        {
            used.insert(*alias);
            used.extend(&line.terminals);
        }
        for (guid, name, system, network) in ports {
            let selected = self.wire_ports.get(&owner) == Some(&guid);
            let profile = bimcraft_core::low_voltage::systems::System::named(&system);
            let label = pick::system_label(&system);
            let compact = crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian && ui.available_width() < 260.;
            let row = |ui: &mut Ui| {
                if compact {
                    ui.spacing_mut().item_spacing.x = 3.;
                }
                let color = profile.map_or(crate::style::pal().muted, |p| {
                    let [r, g, b] = p.color(&model);
                    egui::Color32::from_rgb(r, g, b)
                });
                let (rect, _) = ui.allocate_exact_size(egui::vec2(9.0, 16.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 4.0, color);
                let port = ui.selectable_label(selected, format!("{name}   ·   {label}"));
                Self::enter_parameters(&port);
                if port.clicked() {
                    if selected {
                        self.wire_ports.remove(&owner);
                    } else {
                        self.wire_ports.insert(owner, guid);
                        if port.has_focus()
                            && !used.contains(&guid)
                            && !network
                            && crate::style::dark_focus()
                            && crate::lang::get() == crate::lang::Lang::Russian
                        {
                            ui.data_mut(|d| d.insert_temp(egui::Id::new(("focus-connect-port", owner)), true));
                            ui.ctx().request_repaint();
                        }
                    }
                }
                let status = t(if used.contains(&guid) {
                    msg!("Connected")
                } else if network {
                    msg!("Network port")
                } else {
                    msg!("Free port")
                });
                if compact {
                    ui.small(status);
                } else {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.weak(status));
                }
            };
            if compact {
                ui.horizontal_wrapped(row);
            } else {
                ui.horizontal(row);
            }
        }
        let selected = self.wire_ports.get(&owner).copied();
        ui.collapsing(t(msg!("Edit terminals")), |ui| {
            if let Some(guid) = selected
                && let Some(id) = model.elements.id(guid)
                && let Some(Element::ElectricalTerminal(port)) = model.elements.get(guid)
                && port.device == owner
                && port.network_port.is_none()
            {
                self.edit_terminal(ui, device, id, port.clone(), used.contains(&guid));
            }
            self.electrical_terminal_name(ui, device, None, String::new());
        });
        let Some(guid) = selected else { return };
        let Some(Element::ElectricalTerminal(port)) = model.elements.get(guid) else { return };
        if port.device != owner {
            return;
        }
        let purpose = passport::PURPOSES.iter().find(|(key, _)| *key == port.purpose).map_or(port.purpose.as_str(), |(_, label)| t(label));
        ui.strong(format!("{} · {purpose}", t(msg!("Purpose"))));
        self.port_connections(ui, guid);
        if let Some(Element::ElectricalTerminal(port)) = self.session.model.elements.get(guid)
            && port.network_port.is_none()
            && bimcraft_core::low_voltage::systems::System::named(&port.system).is_some()
        {
            let mut role = port.output;
            let labels = [(None, msg!("Automatic")), (Some(true), msg!("Source port")), (Some(false), msg!("Receiving port"))];
            egui::ComboBox::from_id_salt(("port-role", guid))
                .selected_text(t(labels[match role {
                    None => 0,
                    Some(true) => 1,
                    Some(false) => 2,
                }]
                .1))
                .show_ui(ui, |ui| {
                    for (value, label) in labels {
                        ui.selectable_value(&mut role, value, t(label));
                    }
                });
            if role != port.output {
                self.run("electrical_terminal", json!({"id":guid,"output":role}));
            }
        }
        if let Some(check) = self.engineer_port_check(guid) {
            ui.push_id((guid, self.session.revision()), |ui| self.port_calculation(ui, guid, check));
        }
    }

    fn port_calculation(&mut self, ui: &mut Ui, guid: Guid, check: PortCheck) {
        let m = &self.session.model;
        let Some(Element::ElectricalTerminal(port)) = m.elements.get(guid) else { return };
        match check {
            PortCheck::Current => {
                let output = bimcraft_core::low_voltage::network::is_output(m, port)
                    || m.elements
                        .values()
                        .any(|e| matches!(e,Element::ElectricalLine(l) if l.source==port.device && l.terminals.contains(&guid)));
                ui.separator();
                if !output {
                    ui.strong(t(msg!("Input current")));
                    let load = input(ui, msg!("Load (mA)"), port.load_ma);
                    let standby = input(ui, msg!("Standby (mA)"), port.standby_ma);
                    let fire = input(ui, msg!("Alarm (mA)"), port.fire_ma);
                    if ui.button(t(msg!("Apply"))).clicked() {
                        let mut params = json!({"id":guid});
                        for (key, value) in [("load_ma", load), ("standby_ma", standby), ("fire_ma", fire)] {
                            if let Some(v) = value {
                                params[key] = json!(v);
                            }
                        }
                        self.run("electrical_terminal", params);
                    }
                    return;
                }
                let loads = connected_load(m, guid);
                ui.strong(t(msg!("Port current budget")));
                ui.label(format!("{}: {}", t(msg!("Connected devices")), loads.devices.len()));
                ui.label(format!("{}: {:.2} {}", t(msg!("Known load")), loads.known, t(msg!("mA"))));
                for device in &loads.missing {
                    if let Some(id) = m.elements.id(*device)
                        && let Some(Element::Component(c)) = m.elements.get(*device)
                    {
                        let label = format!("{} · {} #{}", t(msg!("Missing current")), t(&c.family), id);
                        if ui.link(label).clicked() {
                            self.selection = vec![id];
                        }
                    }
                }
                let limit = input(ui, msg!("Limit (mA)"), port.limit_ma);
                if let Some(limit) = limit {
                    if loads.missing.is_empty() || loads.known > limit {
                        let spare = limit - loads.known;
                        let label = if spare < 0.0 { msg!("Overload") } else { msg!("Available current") };
                        let text = format!("{}: {:.1} {}", t(label), spare.abs(), t(msg!("mA")));
                        if spare < 0.0 {
                            ui.colored_label(crate::style::pal().error, text);
                        } else {
                            ui.label(text);
                        }
                    }
                    if ui.button(t(msg!("Apply"))).clicked() {
                        self.run("electrical_terminal", json!({"id":guid,"limit_ma":limit}));
                    }
                }
            }
            PortCheck::ApparentPower => {
                ui.label(t(msg!("Single-phase input current")));
                let va = input(ui, msg!("Apparent power (VA)"), None);
                let volts = input(ui, msg!("Voltage (V)"), None);
                if let (Some(va), Some(v)) = (va, volts)
                    && v > 0.0
                {
                    ui.label(format!("I = {:.3} A", va / v));
                }
            }
            PortCheck::CableLength => {
                ui.label(t(msg!("Connected cable length")));
                if let Some(mm) = connected_length(m, guid) {
                    ui.label(format!("{:.2} m", mm / 1000.0));
                    if let Some(limit) = input(ui, msg!("Maximum length (m)"), None) {
                        ui.label(format!("{}: {:.2} m", t(msg!("Length margin")), limit - mm / 1000.0));
                    }
                } else {
                    ui.label(t(msg!("Connect a cable to this port")));
                }
            }
        }
    }
}
fn input(ui: &mut Ui, label: &str, initial: Option<f64>) -> Option<f64> {
    let id = ui.make_persistent_id((label, initial.map(f64::to_bits)));
    let mut value = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| initial.map(|v| v.to_string()).unwrap_or_default());
    ui.horizontal(|ui| {
        let l = ui.label(t(label));
        ui.add(egui::TextEdit::singleline(&mut value).desired_width(60.0)).labelled_by(l.id);
    });
    let result = value.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0);
    ui.data_mut(|d| d.insert_temp(id, value));
    result
}
fn connected_length(m: &Model, guid: Guid) -> Option<f64> {
    let wire = m.elements.with_guids().find_map(|(_, g, e)| {
        matches!(e,Element::Wire(w) if w.feeder.is_none() && w.connections.iter().any(|c|c.terminal==Some(guid))).then_some(g)
    })?;
    let members: BTreeSet<_> = route_members(m, route_head(m, wire)).into_iter().collect();
    let mut length = 0.0;
    for (_, segment, element) in m.elements.with_guids() {
        let Element::Wire(wire) = element else { continue };
        let owner = wire.feeder.as_ref().map_or(segment, |feeder| feeder.wire);
        if members.contains(&owner) {
            length += m.run_geom(element)?.length();
        }
    }
    Some(length)
}
