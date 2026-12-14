pub(crate) mod acoustics;
mod addresses;
mod appearance;
mod assemblies;
mod diagram;
pub(crate) mod fault_review;
pub(crate) mod group;
pub(crate) mod impact;
pub(crate) mod marking;
pub(crate) mod network;
mod notification_matrix;
mod sheets;
pub(crate) use sheets::PLAN_FORMATS;
pub(crate) mod zone_review;
pub(crate) use appearance::{Appearance, combo as system_combo};
pub(crate) use network::{NetworkPanel, metres, status as network_status};
pub(crate) mod nodes;
pub(crate) use diagram::DiagramWindow;
pub(crate) use nodes::NodePanel;

use crate::icons::Icon;
use crate::ribbon::panel;
use crate::{BimApp, Tool};
use bimcraft_core::model::Element;
use bimcraft_i18n::msg;
use egui::Ui;

impl BimApp {
    /// The Low Voltage tab (fire alarm, voice evacuation, security): its panel, its detectors and alarm appliances, its
    /// security devices, and the circuit that runs between them.
    pub(crate) fn low_voltage_tab(&mut self, ui: &mut Ui) {
        self.tools(ui, "Select", &[(Icon::Modify, "Modify", "Modify (MD): select elements", Tool::Modify)]);
        panel(ui, msg!("Fire Alarm"), |ui| {
            self.buttons(
                ui,
                &[
                    Self::fixture_button("alarmpanel"),
                    Self::fixture_button("smokedetector"),
                    Self::fixture_button("heatdetector"),
                    Self::fixture_button("callpoint"),
                ],
            );
            // Laying and adapting detectors, and their coverage: rows in the panel's list, so the families keep the ribbon's
            // room (a row of their own would fold the tools of every panel after this one).
            if crate::ribbon::listing() {
                if self.session.has_detector_planner() {
                    if ui.button(crate::lang::t(msg!("Lay Detectors"))).clicked() {
                        self.open_detector_dialog(false);
                    }
                    let can_adapt = self.selection.iter().any(|id| match self.session.model.elements.get(*id) {
                        Some(Element::Component(c)) => is_fire_detector(&self.session.model, c),
                        Some(Element::Room(_)) => true,
                        _ => false,
                    });
                    if ui.add_enabled(can_adapt, egui::Button::new(crate::lang::t(msg!("Adapt Devices")))).clicked() {
                        self.open_detector_dialog(true);
                    }
                }
                let coverage = self.graphics_shown().detector_coverage;
                if ui
                    .add_enabled(
                        self.graphic_view().is_some(),
                        egui::Button::new(crate::lang::t(msg!("Equipment Coverage"))).selected(coverage),
                    )
                    .clicked()
                {
                    self.toggle_detector_coverage();
                }
            }
        });
        panel(ui, msg!("Alarm & Voice"), |ui| {
            self.buttons(ui, &[Self::fixture_button("sounder"), Self::fixture_button("exitsign"), Self::fixture_button("speaker")]);
        });
        panel(ui, msg!("Fire Zones"), |ui| {
            use bimcraft_core::model::FireZoneKind;
            let level = self.plan_level();
            ui.add_enabled_ui(level.is_some(), |ui| {
                for (label, kind) in
                    [(msg!("Detection Zone"), FireZoneKind::Detection), (msg!("Notification Zone"), FireZoneKind::Notification)]
                {
                    if ui.button(crate::lang::t(label)).clicked()
                        && let Some(level) = level
                    {
                        self.start_sketch(crate::sketch::Of::FireZone(level, kind), Vec::new());
                    }
                }
            });
        });
        panel(ui, msg!("Security"), |ui| {
            self.buttons(ui, &[Self::fixture_button("motiondetector"), Self::fixture_button("camera")]);
            if crate::ribbon::listing() {
                self.low_voltage_equipment(ui);
            }
        });
        panel(ui, msg!("Wires"), |ui| {
            self.buttons(
                ui,
                &[(
                    Icon::Wire,
                    "Wire",
                    msg!("Wire (EW): click its start and its end; a chain of clicks makes a wire for each step"),
                    Tool::Run("wire", None),
                )],
            );
            if crate::ribbon::listing() {
                let params = self.selected_wire_devices();
                let route_button = ui
                    .add_enabled(params.is_some(), egui::Button::new(crate::lang::t(msg!("Auto-route Wires"))))
                    .on_disabled_hover_text(crate::lang::t(msg!("Select at least two devices on one level in route order.")));
                if route_button.clicked()
                    && let Some(params) = params
                {
                    self.open_device_route(params);
                }
                if ui.button(crate::lang::t(msg!("Carrier Layout"))).clicked() {
                    self.open_carrier_layout();
                }
            }
            if self.interface == crate::settings::Interface::Minimal {
                return;
            }
            crate::ribbon::command_group(ui, crate::lang::t(msg!("Route Carriers")), |ui| {
                let level = self.plan_level();
                for (label, enabled, scope) in [
                    (msg!("Route Carriers on Level"), level.is_some(), serde_json::json!({"level":level})),
                    (msg!("Route Carriers in Project"), true, serde_json::json!({})),
                ] {
                    let picked = ui
                        .add_enabled_ui(enabled, |ui| {
                            crate::ribbon::command_group(ui, crate::lang::t(label), |ui| {
                                let types = self.session.model.types.runs.get("cablecarrier");
                                if ui.button(crate::lang::t(msg!("Default"))).clicked() {
                                    return Some(None);
                                }
                                egui::ScrollArea::vertical()
                                    .max_height(220.0)
                                    .show(ui, |ui| {
                                        types
                                            .into_iter()
                                            .flat_map(|types| types.keys())
                                            .find_map(|name| ui.button(name).clicked().then(|| Some(name.clone())))
                                    })
                                    .inner
                            })
                            .inner
                            .flatten()
                        })
                        .inner;
                    if let Some(type_name) = picked {
                        self.run("cable_carrier", serde_json::json!({"from_wires":scope,"type":type_name}));
                        ui.close();
                    }
                }
            });
        });
        if self.interface != crate::settings::Interface::Minimal {
            panel(ui, msg!("Electrical Lines"), |ui| self.electrical_lines(ui));
        }
    }

    /// Show or hide the automatic detector coverage overlay in the active view (plan or 3D), through its graphics flag.
    pub(crate) fn toggle_detector_coverage(&mut self) {
        let shown = self.graphics_shown().detector_coverage;
        if let Some(view) = self.graphic_view() {
            self.run("modify", serde_json::json!({"id": view, "graphics": {"detector_coverage": !shown}}));
        }
    }

    fn low_voltage_equipment(&mut self, ui: &mut Ui) {
        use bimcraft_core::low_voltage::{equipment, systems::System};

        crate::ribbon::command_group(ui, crate::lang::t(msg!("Low Voltage Equipment")), |ui| {
            for profile in System::ALL {
                let templates = equipment::families(profile);
                if templates.is_empty() {
                    continue;
                }
                crate::ribbon::command_group(ui, crate::lang::t(profile_label(profile)), |ui| {
                    for &template in templates {
                        if ui.button(crate::lang::t(template)).clicked() {
                            let language = self.session.model.language;
                            let name = language.word(template).to_owned();
                            if !self.session.model.families.contains_key(&name)
                                && let Some(definition) = equipment::definition(language, template)
                            {
                                self.run("family", definition);
                            }
                            if let Some(kind) = self.session.model.families.get(&name).and_then(|family| family.types.keys().next()) {
                                self.component = Some((name, kind.clone()));
                                self.set_tool(Tool::Component);
                                ui.close();
                            }
                        }
                    }
                });
            }
        });
    }

    fn electrical_lines(&mut self, ui: &mut Ui) {
        use bimcraft_core::model::Element;
        use serde_json::json;

        crate::ribbon::command_group(ui, crate::lang::t(msg!("Electrical Lines")), |ui| {
            if ui.button(crate::lang::t(msg!("Low Voltage Appearance"))).clicked() {
                self.open_low_voltage_appearance();
                ui.close();
            }
            if ui.button(crate::lang::t(msg!("Electrical Line Diagram"))).clicked() {
                self.open_electrical_diagram();
                ui.close();
            }
            if ui.button(crate::lang::t(msg!("Electrical Equipment Nodes"))).clicked() {
                self.electrical_nodes.get_or_insert_with(Default::default);
                ui.close();
            }
            if ui.button(crate::lang::t(msg!("Route Line"))).clicked() {
                self.open_line_route(None);
                ui.close();
                return;
            }
            let model = &self.session.model;
            let devices: Vec<_> = self
                .selection
                .iter()
                .copied()
                .filter(|id| matches!(model.elements.get(*id), Some(Element::Component(c)) if c.is_placed()))
                .collect();
            let segments: Vec<_> = self
                .selection
                .iter()
                .copied()
                .filter(|id| matches!(model.elements.get(*id), Some(Element::Wire(w)) if w.feeder.is_none()))
                .collect();
            if let Some((source, rest)) = devices.split_first()
                && ui.button(crate::lang::t(msg!("Create Line from Selection"))).clicked()
            {
                self.run("electrical_line", json!({"source":source,"devices":rest,"segments":segments}));
                ui.close();
                return;
            }
            if let Some((source, rest)) = devices.split_first() {
                crate::ribbon::command_group(ui, crate::lang::t(msg!("Create Classified Line")), |ui| {
                    use bimcraft_core::low_voltage::systems::System;
                    for profile in System::ALL {
                        if ui.button(crate::lang::t(profile_label(profile))).clicked() {
                            self.run(
                                "electrical_line",
                                json!({"source":source,"devices":rest,
                                "segments":segments,"profile":profile,"system":profile.code()}),
                            );
                            ui.close();
                        }
                    }
                });
            }
            if let [device] = devices.as_slice() {
                self.electrical_terminals(ui, *device);
            }
            let lines: Vec<_> = self
                .session
                .model
                .elements
                .iter()
                .filter_map(|(&id, element)| {
                    let Element::ElectricalLine(line) = element else { return None };
                    Some((id, line.system.clone()))
                })
                .collect();
            for (id, system) in lines {
                crate::ribbon::command_group(ui, format!("{id} {system}"), |ui| {
                    if ui.button(crate::lang::t(msg!("Route Line"))).clicked() {
                        self.open_line_route(Some(id));
                        ui.close();
                        return;
                    }
                    let model = &self.session.model;
                    let Some(Element::ElectricalLine(line)) = model.elements.get(id) else { return };
                    let rows: Vec<_> = line
                        .order(model)
                        .into_iter()
                        .zip(line.marks(model))
                        .map(|(guid, mark)| {
                            let locked = line.locked_marks.iter().any(|entry| entry.device == guid);
                            (guid, model.elements.id(guid), mark, locked)
                        })
                        .collect();
                    for (guid, device, mark, locked) in rows {
                        ui.horizontal(|ui| {
                            ui.label(format!("{}  {mark}", device.map_or_else(String::new, |id| id.to_string())));
                            let label = if locked { msg!("Unlock Mark") } else { msg!("Lock Mark") };
                            if ui.button(crate::lang::t(label)).clicked() {
                                self.run("electrical_line_mark", json!({"id":id,"device":guid,"mark":(!locked).then_some(mark)}));
                            }
                        });
                    }
                    if ui.button(crate::lang::t(msg!("Renumber Electrical Line"))).clicked() {
                        self.run("electrical_line_renumber", json!({"id":id}));
                    }
                });
            }
        });
    }

    pub(crate) fn electrical_terminals(&mut self, ui: &mut Ui, device: bimcraft_core::ids::Id) {
        use bimcraft_core::model::Element;

        crate::ribbon::command_group(ui, crate::lang::t(msg!("Electrical Terminals")), |ui| {
            let model = &self.session.model;
            let owner = model.guid(device);
            let terminals: Vec<_> = model
                .elements
                .iter()
                .filter_map(|(&id, element)| {
                    let Element::ElectricalTerminal(terminal) = element else { return None };
                    (terminal.device == owner).then(|| {
                        (
                            id,
                            model.guid(id),
                            terminal.clone(),
                            bimcraft_core::low_voltage::ports::terminal_occupied(model, model.guid(id), None),
                        )
                    })
                })
                .collect();
            if self.wire_ports.contains_key(&owner) && ui.button(crate::lang::t(msg!("Automatic"))).clicked() {
                self.wire_ports.remove(&owner);
            }
            for (id, guid, port, occupied) in terminals {
                ui.horizontal(|ui| {
                    ui.label(&port.name);
                    ui.label(if port.system.is_empty() {
                        crate::lang::t(msg!("Infer from Model")).to_string()
                    } else {
                        port.system.clone()
                    });
                    if occupied {
                        ui.label(crate::lang::t(msg!("Port in use")));
                    } else if port.network_port.is_none()
                        && ui.selectable_label(self.wire_ports.get(&owner) == Some(&guid), crate::lang::t(msg!("Use cable port"))).clicked()
                    {
                        if self.wire_ports.get(&owner) == Some(&guid) {
                            self.wire_ports.remove(&owner);
                        } else {
                            self.wire_ports.insert(owner, guid);
                        }
                    }
                });
                if port.network_port.is_some() {
                    continue;
                }
                if !occupied
                    && ui.small_button(crate::lang::t(msg!("Draw cable from port"))).clicked()
                    && let Some(level) = self.placement_level()
                {
                    self.wire_ports.insert(owner, guid);
                    self.tool = crate::Tool::Run("wire", None);
                    self.free_run_start = None;
                    if self.start_wire_at_device(level, Some(device))
                        && let crate::Tool::Run(_, Some(at)) = self.tool
                        && let Some(height) = self.session.model.units.parse(&self.beam_offset)
                    {
                        self.free_run_start = Some(([at.0, at.1, self.session.model.elevation(level) + height], None));
                    }
                    ui.close();
                }
                self.edit_terminal(ui, device, id, port, occupied);
            }
            self.electrical_terminal_name(ui, device, None, String::new());
        });
    }

    pub(crate) fn edit_terminal(
        &mut self,
        ui: &mut Ui,
        device: bimcraft_core::ids::Id,
        id: bimcraft_core::ids::Id,
        port: bimcraft_core::model::ElectricalTerminal,
        occupied: bool,
    ) {
        let guid = self.session.model.guid(id);
        egui::ComboBox::from_id_salt(("terminal-system", guid))
            .selected_text(if port.system.is_empty() { crate::lang::t(msg!("Infer from Model")).to_string() } else { port.system.clone() })
            .show_ui(ui, |ui| {
                let choices = std::iter::once(("", crate::lang::t(msg!("Infer from Model"))))
                    .chain(std::iter::once(("power", crate::lang::t(msg!("Power supply")))))
                    .chain(
                        bimcraft_core::low_voltage::systems::System::GRAPHIC_SYSTEMS
                            .into_iter()
                            .map(|s| (s.code(), crate::lang::t(profile_label(s)))),
                    );
                for (key, label) in choices {
                    if ui.add_enabled(!occupied, egui::Button::selectable(port.system == key, label)).clicked() {
                        self.run("electrical_terminal", serde_json::json!({"id":id,"system":key}));
                    }
                }
            });
        self.electrical_terminal_name(ui, device, Some(id), port.name);
    }

    pub(crate) fn electrical_terminal_name(
        &mut self,
        ui: &mut Ui,
        device: bimcraft_core::ids::Id,
        id: Option<bimcraft_core::ids::Id>,
        name: String,
    ) {
        use serde_json::json;

        let key = ui.make_persistent_id(("electrical-terminal-name", device, id));
        let mut draft = ui.data_mut(|data| data.get_temp::<String>(key)).unwrap_or(name);
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut draft).desired_width(104.0));
            let label = if id.is_some() { msg!("Rename Terminal") } else { msg!("Add Terminal") };
            if ui.add_enabled(!draft.trim().is_empty(), egui::Button::new(crate::lang::t(label))).clicked() {
                let params = id.map_or_else(|| json!({"device":device,"name":draft}), |id| json!({"id":id,"name":draft}));
                if self.run("electrical_terminal", params).is_some() {
                    ui.data_mut(|data| data.remove::<String>(key));
                    return;
                }
            }
            ui.data_mut(|data| data.insert_temp(key, draft));
        });
    }

    /// Open the Lay Detectors / Adapt Devices dialog over a room: the selected room, else the first on the plan's level.
    pub(crate) fn open_detector_dialog(&mut self, adapt: bool) {
        use bimcraft_core::family::Category;
        let m = &self.session.model;
        let level = self.plan_level();
        let rooms: Vec<bimcraft_core::ids::Id> = m
            .elements
            .iter()
            .filter_map(|(&id, e)| {
                let Element::Room(r) = e else { return None };
                level.is_none_or(|l| r.level == m.guid(l)).then_some(id)
            })
            .collect();
        let selected_room = self.selection.iter().copied().find(|id| matches!(m.elements.get(*id), Some(Element::Room(_))));
        let Some(room) = selected_room.or_else(|| rooms.first().copied()) else {
            self.status = crate::Status { text: crate::lang::t(msg!("Place a room before laying detectors.")).into(), error: true };
            return;
        };
        let ids: Vec<bimcraft_core::ids::Id> = if adapt {
            self.selection
                .iter()
                .copied()
                .filter(|id| matches!(m.elements.get(*id), Some(Element::Component(c)) if is_fire_detector(m, c)))
                .collect()
        } else {
            Vec::new()
        };
        let kind = ids
            .first()
            .and_then(|id| match m.elements.get(*id) {
                Some(Element::Component(c)) => m.families.get(&c.family).map(|f| f.category),
                _ => None,
            })
            .map_or("smoke", |c| if c == Category::HeatDetector { "heat" } else { "smoke" });
        self.detector_dialog = Some(DetectorDialog {
            adapt,
            room,
            kind,
            family: String::new(),
            type_name: String::new(),
            radius: String::new(),
            margin: String::new(),
            ids,
            preview: None,
            notice: String::new(),
        });
    }

    /// The Lay Detectors / Adapt Devices dialog: preview the coverage grid, then place or reposition through the core.
    pub(crate) fn detector_window(&mut self, ctx: &egui::Context) {
        use crate::lang::{t, tf};
        use crate::popup;
        use bimcraft_core::family::Category;
        use serde_json::json;

        let Some(mut d) = self.detector_dialog.take() else { return };
        let (mut apply, mut preview, mut cancel) = (false, false, false);
        let title = if d.adapt { msg!("Adapt Devices") } else { msg!("Lay Detectors") };
        let response = popup::Modal::new(egui::Id::new("detector-dialog"), t(title)).width(420.0).show(ctx, |ui| {
            popup::body(ui, |ui| {
                let m = &self.session.model;
                let level = self.plan_level();
                let rooms: Vec<(bimcraft_core::ids::Id, String)> = m
                    .elements
                    .iter()
                    .filter_map(|(&id, e)| {
                        let Element::Room(r) = e else { return None };
                        level.is_none_or(|l| r.level == m.guid(l)).then(|| (id, format!("{} {}", r.number, r.name).trim().to_string()))
                    })
                    .collect();
                let room_text = rooms.iter().find(|(id, _)| *id == d.room).map(|(_, n)| n.clone()).unwrap_or_default();
                let label = ui.label(t(msg!("Room:")));
                let combo = egui::ComboBox::from_id_salt("detector-room").selected_text(room_text).show_ui(ui, |ui| {
                    for (id, name) in &rooms {
                        if ui.selectable_value(&mut d.room, *id, name).clicked() {
                            d.preview = None;
                        }
                    }
                });
                combo.response.labelled_by(label.id);
                ui.horizontal(|ui| {
                    ui.label(t(msg!("Kind:")));
                    for (value, label) in [("smoke", msg!("Smoke")), ("heat", msg!("Heat"))] {
                        if ui.radio_value(&mut d.kind, value, t(label)).clicked() {
                            d.family.clear();
                            d.type_name.clear();
                            d.preview = None;
                        }
                    }
                });
                let category = if d.kind == "heat" { Category::HeatDetector } else { Category::SmokeDetector };
                let families: Vec<String> = m.families.iter().filter(|(_, f)| f.category == category).map(|(n, _)| n.clone()).collect();
                if !d.adapt {
                    let label = ui.label(t(msg!("Family:")));
                    let selected = if d.family.is_empty() { t(msg!("Default")) } else { d.family.as_str() };
                    let combo = egui::ComboBox::from_id_salt("detector-family").selected_text(selected).show_ui(ui, |ui| {
                        if ui.selectable_value(&mut d.family, String::new(), t(msg!("Default"))).clicked() {
                            d.type_name.clear();
                            d.preview = None;
                        }
                        for name in &families {
                            if ui.selectable_value(&mut d.family, name.clone(), name).clicked() {
                                d.type_name.clear();
                                d.preview = None;
                            }
                        }
                    });
                    combo.response.labelled_by(label.id);
                    let effective = if d.family.is_empty() { families.first() } else { Some(&d.family) };
                    let types: Vec<String> =
                        effective.and_then(|f| m.families.get(f)).map(|f| f.types.keys().cloned().collect()).unwrap_or_default();
                    let label = ui.label(t(msg!("Type:")));
                    let selected = if d.type_name.is_empty() { t(msg!("Default")) } else { d.type_name.as_str() };
                    let combo = egui::ComboBox::from_id_salt("detector-type").selected_text(selected).show_ui(ui, |ui| {
                        if ui.selectable_value(&mut d.type_name, String::new(), t(msg!("Default"))).clicked() {
                            d.preview = None;
                        }
                        for name in &types {
                            if ui.selectable_value(&mut d.type_name, name.clone(), name).clicked() {
                                d.preview = None;
                            }
                        }
                    });
                    combo.response.labelled_by(label.id);
                }
                let label = ui.label(t(msg!("Radius (mm):")));
                if ui.add(egui::TextEdit::singleline(&mut d.radius).desired_width(100.0)).labelled_by(label.id).changed() {
                    d.preview = None;
                }
                let label = ui.label(t(msg!("Margin (mm):")));
                if ui.add(egui::TextEdit::singleline(&mut d.margin).desired_width(100.0)).labelled_by(label.id).changed() {
                    d.preview = None;
                }
                if let Some(report) = &d.preview {
                    let count = report["targets"].as_array().map(Vec::len).unwrap_or(0);
                    let text = if d.adapt {
                        tf(msg!("{} grid positions ({})."), &[&count.to_string(), report["status"].as_str().unwrap_or("")])
                    } else {
                        tf(msg!("{} detectors will be placed."), &[&count.to_string()])
                    };
                    ui.label(text);
                }
                if !d.notice.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &d.notice);
                }
            });
            popup::footer(ui, |ui| {
                preview = ui.button(t(msg!("Preview Coverage"))).clicked();
                let apply_label = if d.adapt { msg!("Apply Adaptation") } else { msg!("Place Detectors") };
                apply = ui.button(t(apply_label)).clicked();
                cancel = ui.button(t("Cancel")).clicked();
            });
        });
        let parsed = {
            let units = &self.session.model.units;
            let number = |text: &str| -> Result<Option<f64>, String> {
                if text.trim().is_empty() {
                    Ok(None)
                } else {
                    units.parse(text).map(Some).ok_or_else(|| t(msg!("Enter a valid number.")).to_string())
                }
            };
            (number(&d.radius), number(&d.margin))
        };
        if preview || apply {
            match parsed {
                (Ok(radius), Ok(margin)) => {
                    let mut params = json!({"room": d.room, "kind": d.kind});
                    if let Some(r) = radius {
                        params["radius"] = json!(r);
                    }
                    if let Some(mg) = margin {
                        params["margin"] = json!(mg);
                    }
                    if d.adapt && !d.ids.is_empty() {
                        params["ids"] = json!(d.ids);
                    }
                    if preview {
                        params["preview"] = json!(true);
                        match self.exec("resat", &params) {
                            Ok(report) => {
                                d.preview = Some(report);
                                d.notice.clear();
                            }
                            Err(e) => d.notice = e,
                        }
                    } else if d.adapt {
                        if self.run("resat", params).is_some() {
                            return;
                        }
                        d.notice = self.status.text.clone();
                    } else {
                        if !d.family.is_empty() {
                            params["family"] = json!(d.family);
                        }
                        if !d.type_name.is_empty() {
                            params["type"] = json!(d.type_name);
                        }
                        if self.run("detectors", params).is_some() {
                            return;
                        }
                        d.notice = self.status.text.clone();
                    }
                }
                (Err(e), _) | (_, Err(e)) => d.notice = e,
            }
        }
        if !cancel && !response.should_close() {
            self.detector_dialog = Some(d);
        }
    }
}

/// The Lay Detectors / Adapt Devices dialog's draft, while it is open.
pub(crate) struct DetectorDialog {
    adapt: bool,
    room: bimcraft_core::ids::Id,
    kind: &'static str,
    family: String,
    type_name: String,
    radius: String,
    margin: String,
    ids: Vec<bimcraft_core::ids::Id>,
    preview: Option<serde_json::Value>,
    notice: String,
}

fn is_fire_detector(m: &bimcraft_core::model::Model, c: &bimcraft_core::model::Component) -> bool {
    use bimcraft_core::family::Category;
    m.families.get(&c.family).is_some_and(|f| matches!(f.category, Category::SmokeDetector | Category::HeatDetector))
}

pub(crate) fn profile_label(profile: bimcraft_core::low_voltage::systems::System) -> &'static str {
    use bimcraft_core::low_voltage::systems::System;
    match profile {
        System::Sps => msg!("Fire Alarm"),
        System::SoueLight => msg!("Visual Evacuation Alert"),
        System::SoueSound => msg!("Sound Evacuation Alert Below 100 V"),
        System::SoueVoice => msg!("Voice Evacuation Alert 100 V and Above"),
        System::Sot => msg!("CCTV"),
        System::Skud => msg!("Access Control"),
        System::Ots => msg!("Intrusion Alarm"),
        System::Mgn => msg!("Accessible Emergency Communication"),
        System::Sks => msg!("Structured Cabling"),
        System::Suppression => msg!("Fire Suppression"),
        System::Lan => msg!("Local Area Network"),
        System::Intercom => msg!("Two-Way Communication"),
    }
}
