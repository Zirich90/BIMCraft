//! The Structure tab: Revit's Structure ribbon tab on the engine's beams, structural columns, isolated and wall footings and
//! structural floors. A tool that makes a run takes its category (`Tool::Run`), and one that makes a column or a footing
//! takes its (`Tool::Stand`), so a tab that draws pipes or conduits adds a button and a row to the tables here, not a tool.

use bimcraft_i18n::msg;

use bimcraft_core::geom::P2;
use bimcraft_core::model::{Component, Element, Guid, Id, Justify, Model, TOL};
use bimcraft_core::{runs_of, stood_of};
use egui::{ComboBox, TextEdit, Ui};
use serde_json::{Value, json};

use crate::DimMode;
use crate::icons::Icon;
use crate::lang::{t, tf};
use crate::{BimApp, Status, Tool, big_button, panel, top_params};

/// The command that makes elements of `category`.
pub(crate) fn command(category: &str) -> &'static str {
    bimcraft_core::command_of(category)
}

/// The cable axis under the pointer, limited to the visible hit and a narrow screen-space snap.
pub(crate) fn tee_snap(
    m: &Model,
    level: Id,
    picked: Option<Id>,
    cursor: egui::Pos2,
    screen: impl Fn([f64; 3]) -> egui::Pos2,
) -> Option<(Id, [f64; 3])> {
    let id = picked?;
    let e @ Element::Wire(w) = m.elements.get(id)? else { return None };
    if w.feeder.is_some() || w.level != m.guid(level) || m.is_pinned(id) {
        return None;
    }
    let g = m.run_geom(e)?;
    let a = screen(g.a);
    let d = screen(g.b) - a;
    if d.length_sq() < 1.0 {
        return None;
    }
    let fraction = ((cursor - a).dot(d) / d.length_sq()).clamp(0.0, 1.0);
    let t = f64::from(fraction);
    let xyz = std::array::from_fn(|i| g.a[i] + (g.b[i] - g.a[i]) * t);
    if screen(xyz).distance(cursor) > 3.0 || t.min(1.0 - t) * g.length() <= TOL {
        return None;
    }
    Some((id, xyz))
}

pub(crate) fn cable_hint(m: &Model, main: Id, from: Option<(Id, [f64; 3])>, source: Option<&str>) -> Result<String, String> {
    let branch =
        from.and_then(|(level, start)| bimcraft_core::low_voltage::wire_ending_at(m, m.guid(level), P2(start[0], start[1]), start[2]));
    bimcraft_core::low_voltage::ports::tee_hint(m, main, branch, source)
}
pub(crate) fn tee_marker(p: &egui::Painter, at: egui::Pos2, hint: Result<String, String>) {
    let (ink, label) = match hint {
        Ok(name) => (crate::pal().accent, format!("{} · {name}", t(msg!("Tee snap point")))),
        Err(reason) => (egui::Color32::from_rgb(191, 75, 25), reason),
    };
    p.circle_filled(at, 4.0, ink);
    p.circle_stroke(at, 7.0, egui::Stroke::new(1.5, ink));
    crate::canvas::tag(p, at + egui::vec2(10.0, -10.0), egui::Align2::LEFT_BOTTOM, label);
}

/// The family's normative mounting height of a device, when it has one.
pub(crate) fn mounting_height(m: &Model, device: &Component) -> Option<f64> {
    m.families.get(&device.family).and_then(|family| {
        if let Some([lo, hi]) = family.device_bounds(&device.type_name) {
            return Some(lo[2].midpoint(hi[2]));
        }
        let values = family.values(&device.type_name, &device.params).ok()?;
        match values.get(m.language.word(msg!("Mounting Height"))) {
            Some(bimcraft_core::family::Val::Number(height)) => Some(*height),
            _ => None,
        }
    })
}

/// The title of the contextual tab while the tool is on.
pub(crate) fn title(tool: &Tool) -> Option<&'static str> {
    match tool {
        Tool::Run("beam", _) => Some(msg!("Place Beam")),
        Tool::Run("pipe", _) => Some(msg!("Place Pipe")),
        Tool::Run("cablecarrier", _) => Some(msg!("Place Cable Carrier")),
        Tool::Run("duct", _) => Some(msg!("Place Duct")),
        Tool::Run("conduit", _) => Some(msg!("Place Conduit")),
        Tool::Run("cabletray", _) => Some(msg!("Place Cable Tray")),
        Tool::Run("wire", _) => Some(msg!("Place Wire")),
        Tool::Run("downconductor", _) => Some(msg!("Place Down Conductor")),
        Tool::Run("groundconductor", _) => Some(msg!("Place Earthing Conductor")),
        Tool::Run("cable", _) => Some(msg!("Place Cabling")),
        Tool::Run(_, _) => Some(msg!("Place Wall Footing")),
        Tool::Stand("structuralcolumn") => Some(msg!("Place Structural Column")),
        Tool::Stand(_) => Some(msg!("Place Isolated Footing")),
        _ => None,
    }
}

/// What the status bar says to do next with a structure tool on.
pub(crate) fn hint(tool: &Tool) -> Option<&'static str> {
    match tool {
        Tool::Run(_, None) => Some(msg!("Click the start of the run: a chain of clicks makes one for each step, Esc ends it.")),
        Tool::Run(_, Some(_)) => Some(msg!("Click the end of the run. Esc stops the chain.")),
        Tool::Stand("structuralcolumn") => Some(msg!("Click to place a structural column, as high as the Options Bar says.")),
        Tool::Stand(_) => Some(msg!("Click to place an isolated footing: its top at the Options Bar's offset, as thick as it says.")),
        _ => None,
    }
}

/// Whether two tools are the same button's: the same kind, and of runs and standing things, the same category.
pub(crate) fn same_tool(a: &Tool, b: &Tool) -> bool {
    match (a, b) {
        (Tool::Run(x, _), Tool::Run(y, _)) | (Tool::Stand(x), Tool::Stand(y)) | (Tool::Fixture(x), Tool::Fixture(y)) => x == y,
        // Aligned is its own tool; Linear lays the others.
        (Tool::Dimension(x, _), Tool::Dimension(y, _)) => (*x == DimMode::Aligned) == (*y == DimMode::Aligned),
        (Tool::Round(x, _), Tool::Round(y, _)) => x == y,
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

impl BimApp {
    /// Switching to the run tool of `category`: the justification and the offset on the Options Bar are the last that tool had,
    /// or its usual.
    pub(crate) fn keep_run_options(&mut self, category: &'static str) {
        if self.run_loaded == category {
            return;
        }
        let was = (self.run_justify, std::mem::take(&mut self.beam_offset), std::mem::take(&mut self.run_end_offset), self.run_vertical);
        self.run_kept.insert(self.run_loaded, was);
        let zero = self.session.model.units.length(0.0);
        (self.run_justify, self.beam_offset, self.run_end_offset, self.run_vertical) =
            self.run_kept.remove(category).unwrap_or_else(|| (bimcraft_core::runs::default_justify(category), zero, String::new(), false));
        self.run_loaded = category;
    }

    /// The Structure tab: Revit's Structure panel (a column, a beam, a structural floor) and its Foundation panel.
    pub(crate) fn structure_tab(&mut self, ui: &mut Ui) {
        self.tools(ui, "Select", &[(Icon::Modify, "Modify", "Modify (MD): select elements", Tool::Modify)]);
        panel(ui, "Structure", |ui| {
            let tools: [(Icon, &str, &str, Tool); 2] = [
                (Icon::Column, "Column", msg!("Structural Column (CL): click where it stands"), Tool::Stand("structuralcolumn")),
                (
                    Icon::Beam,
                    "Beam",
                    msg!("Beam (BM): click its start and its end; a chain of clicks makes a beam for each step"),
                    Tool::Run("beam", None),
                ),
            ];
            for (icon, label, tip, tool) in tools {
                if big_button(ui, icon, label, same_tool(&self.tool, &tool), tip).clicked() {
                    self.set_tool(tool);
                }
            }
            let tip = msg!("Floor: Structural (SB): click inside the walls to floor them with a slab that carries load");
            if big_button(ui, Icon::Floor, "Floor: Structural", self.tool == Tool::Floor && self.floor_structural, tip).clicked() {
                self.structural_floor();
            }
        });
        panel(ui, msg!("Reinforcement"), |ui| {
            let tip = msg!("Reinforce (RF): bars by rules for the selected beam, column, footing or floor");
            if big_button(ui, Icon::Rebar, "Reinforce", self.reinforce_dialog.is_some(), tip).clicked() {
                self.open_reinforce();
            }
        });
        panel(ui, msg!("Foundation"), |ui| {
            let tools: [(Icon, &str, &str, Tool); 2] = [
                (Icon::Footing, "Isolated Footing", msg!("Isolated Footing (FI): click where the footing goes"), Tool::Stand("footing")),
                (
                    Icon::WallFooting,
                    "Wall Footing",
                    msg!("Wall Footing (FW): click its start and its end, or a chain of clicks, under a wall"),
                    Tool::Run("stripfooting", None),
                ),
            ];
            for (icon, label, tip, tool) in tools {
                if big_button(ui, icon, label, same_tool(&self.tool, &tool), tip).clicked() {
                    self.set_tool(tool);
                }
            }
        });
    }

    /// The Floor tool, making structural floors (SB).
    pub(crate) fn structural_floor(&mut self) {
        self.set_tool(Tool::Floor);
        self.floor_structural = true;
    }

    /// The Options Bar of a run's tool: its justification and its height over the level, a wall footing's top; Chain.
    pub(crate) fn run_options(&mut self, ui: &mut Ui, category: &'static str) {
        let hint = self.session.model.units.name();
        if category != "stripfooting" {
            let l = ui.label(t("Justification:"));
            let now = self.run_justify;
            let c = ComboBox::from_id_salt("run-justify").selected_text(t(justify_name(now))).width(90.0).show_ui(ui, |ui| {
                for j in [Justify::Top, Justify::Centre, Justify::Bottom] {
                    if ui.selectable_label(j == now, t(justify_name(j))).clicked() {
                        self.run_justify = j;
                    }
                }
            });
            c.response.labelled_by(l.id);
            let l = ui.label(t("Offset:"));
            ui.add(TextEdit::singleline(&mut self.beam_offset).desired_width(64.0).hint_text(hint)).labelled_by(l.id);
        } else {
            let l = ui.label(t("Top Offset:"));
            ui.add(TextEdit::singleline(&mut self.footing_top).desired_width(64.0).hint_text(hint)).labelled_by(l.id);
        }
        ui.checkbox(&mut self.chain, t("Chain"));
        if category == "wire" {
            ui.label(t(msg!("System")));
            if self.interface == crate::Interface::Engineer
                && crate::style::dark_focus()
                && crate::lang::get() == crate::lang::Lang::Russian
                && self.options_rect.width() < 260.
                && egui::TextStyle::Body.resolve(ui.style()).size > 14.
            {
                ui.end_row();
            }
            crate::low_voltage_ui::system_combo(ui, "new-wire-system", &mut self.wire_system, msg!("Infer from Model"));
        }
        if matches!(category, "wire" | "cablecarrier") {
            let l = ui.label(t(msg!("End Offset:")));
            ui.add(TextEdit::singleline(&mut self.run_end_offset).desired_width(64.0).hint_text(hint)).labelled_by(l.id);
            ui.checkbox(&mut self.run_vertical, t(msg!("Vertical")));
        }
    }

    /// The Options Bar of a standing tool: a structural column's height; a footing's thickness and where its top is.
    pub(crate) fn stand_options(&mut self, ui: &mut Ui, category: &'static str) {
        if category == "structuralcolumn" {
            if let Some(level) = self.plan_level() {
                crate::height_options(
                    ui,
                    &self.session.model,
                    level,
                    &mut self.column_top,
                    &mut self.column_height,
                    "structural-column-top",
                );
            }
            return;
        }
        let hint = self.session.model.units.name();
        let l = ui.label(t("Thickness:"));
        ui.add(TextEdit::singleline(&mut self.footing_thickness).desired_width(64.0).hint_text(hint)).labelled_by(l.id);
        let l = ui.label(t("Top Offset:"));
        ui.add(TextEdit::singleline(&mut self.footing_top).desired_width(64.0).hint_text(hint)).labelled_by(l.id);
    }

    /// The parameters a run made between `a` and `b` on `level` has, from the Options Bar: its heights as typed, and the type
    /// picked for the tool.
    pub(crate) fn run_params(&self, m: &Model, category: &str, level: Id, a: P2, b: P2) -> Result<Value, String> {
        let command = command(category);
        let height = |text: &str| m.units.parse(text).ok_or_else(|| tf("{}: `{}` is not a height", &[command, text]));
        let b = if matches!(category, "wire" | "cablecarrier") && self.run_vertical { a } else { b };
        let mut p = json!({"points": [[a.0, a.1], [b.0, b.1]], "level": level});
        if category != "stripfooting" {
            p["justify"] = json!(self.run_justify);
            p["offset"] = json!(height(&self.beam_offset)?);
            if matches!(category, "wire" | "cablecarrier") && !self.run_end_offset.trim().is_empty() {
                p["end_offset"] = json!(height(&self.run_end_offset)?);
            }
        } else {
            p["offset"] = json!(height(&self.footing_top)?);
        }
        Ok(self.typed(category, p))
    }

    /// The parameters a standing thing made at `at` on `level` has, from the Options Bar; `lift` mm over the level, where it
    /// stands on a face higher than the level (in the 3D view).
    pub(crate) fn stand_params(&self, m: &Model, category: &str, level: Id, at: P2, lift: f64) -> Result<Value, String> {
        let command = command(category);
        let mut p = if category == "structuralcolumn" {
            let mut p = top_params(m, level, self.column_top, &self.column_height).map_err(|e| tf("{}: {}", &[command, &e]))?;
            if lift != 0.0 {
                p["base_offset"] = json!(lift);
            }
            p
        } else {
            let height = |text: &str| m.units.parse(text).ok_or_else(|| tf("{}: `{}` is not a height", &[command, text]));
            json!({"thickness": height(&self.footing_thickness)?, "offset": height(&self.footing_top)? + lift})
        };
        p["at"] = json!([at.0, at.1]);
        p["level"] = json!(level);
        Ok(self.typed(category, p))
    }

    pub(crate) fn tee_source(&self) -> Option<&str> {
        let m = &self.session.model;
        self.wire_start_connection
            .and_then(|(g, _)| {
                self.wire_ports
                    .get(&g)
                    .and_then(|t| m.elements.get(*t))
                    .and_then(
                        |e| if let Element::ElectricalTerminal(t) = e { Some(t.system.as_str()).filter(|v| !v.is_empty()) } else { None },
                    )
                    .or_else(|| {
                        m.elements.get(g).and_then(|e| {
                            if let Element::Component(c) = e { bimcraft_core::low_voltage::ports::device_system(m, c) } else { None }
                        })
                    })
            })
            .or_else(|| self.wire_system.map(|s| s.code()))
    }
    pub(crate) fn wire_port_connection(&self, device: Guid, height: f64) -> Value {
        // Legacy fixtures without electrical terminals retain the mounting-height contact.
        let m = &self.session.model;
        let dynamic = matches!(m.elements.get(device),Some(Element::Component(c)) if m.families.get(&c.family).is_some_and(|f|f.device_passports.contains_key(&c.type_name)))
            || m.elements
                .values()
                .any(|e| matches!(e,Element::ElectricalTerminal(port) if port.device==device && port.network_port.is_none()));
        json!({"dynamic":dynamic,"free_port":true,"device":device,"point":[0,0,height],"terminal":self.wire_ports.get(&device)})
    }

    pub(crate) fn finish_wire_at_tee(&mut self, level: Id, start: [f64; 3], (main, end): (Id, [f64; 3])) {
        let m = &self.session.model;
        let base = m.elevation(level);
        let mut params = self.typed(
            "wire",
            json!({"level":level,"points":[[start[0],start[1]],[end[0],end[1]]],
            "offset":start[2]-base,"end_offset":end[2]-base,"justify":"centre","end_tee":main}),
        );
        if let Some((device, z)) = self.wire_start_connection {
            params["start_connection"] = self.wire_port_connection(device, z);
        } else if let Some(previous) = bimcraft_core::low_voltage::wire_ending_at(m, m.guid(level), P2(start[0], start[1]), start[2]) {
            params["route"] = json!(previous);
            if let Some(obj) = params.as_object_mut() {
                obj.remove("type");
            }
        }
        if self.run("wire", params).is_some() {
            self.wire_start_connection = None;
            self.free_run_start = None;
            self.tool = Tool::Run("wire", None);
        }
    }

    /// Start a manually drawn wire at a device and seed the editable routing offset.
    pub(crate) fn start_wire_at_device(&mut self, level: Id, picked: Option<Id>) -> bool {
        if !matches!(self.tool, Tool::Run("wire", None)) {
            return false;
        }
        let m = &self.session.model;
        let Some(id) = picked else { return false };
        let Some(Element::Component(device)) = m.elements.get(id).filter(|e| matches!(e, Element::Component(c) if c.is_placed())) else {
            return false;
        };
        let mounting = mounting_height(m, device);
        let offset = m.elevation(device.level) + device.offset + mounting.unwrap_or_default() - m.elevation(m.guid(level));
        self.beam_offset = format!("{offset:.3} mm");
        self.wire_start_connection = Some((m.guid(id), mounting.unwrap_or_default()));
        self.tool = Tool::Run("wire", Some(device.at));
        true
    }

    pub(crate) fn continue_wire_from_device(&mut self, level: Id, to: Id, free_3d: bool) {
        self.wire_start_connection = None;
        self.free_run_start = None;
        self.tool = Tool::Run("wire", None);
        if self.chain
            && self.start_wire_at_device(level, Some(to))
            && free_3d
            && let Tool::Run("wire", Some(at)) = self.tool
            && let Some(offset) = self.session.model.units.parse(&self.beam_offset)
        {
            let z = self.session.model.elevation(level) + offset;
            self.free_run_start = Some(([at.0, at.1, z], None));
        }
    }

    /// Finish the wire being drawn at a device: the segment ends over it at the routing height, and the connection drops
    /// (or rises) to its terminal.
    pub(crate) fn end_wire_at_device(&mut self, level: Id, picked: Option<Id>) -> bool {
        let Tool::Run("wire", Some(a)) = self.tool else { return false };
        let Some(id) = picked else { return false };
        let m = &self.session.model;
        let Some(Element::Component(device)) = m.elements.get(id) else { return false };
        if !device.is_placed() || a.dist(device.at) <= TOL {
            return false;
        }
        self.wire_end_connection = Some((m.guid(id), mounting_height(m, device).unwrap_or_default()));
        let at = device.at;
        self.place_run(level, at);
        true
    }

    /// Start a wire at a point on an existing cable: split the cable there and begin the chain at the cut's vertex, so a
    /// continuation or a branch shares it without a gap. `hit` is the clicked 3D point of free routing; without it the
    /// plan point is projected onto the cable's axis.
    pub(crate) fn start_wire_at_wire(&mut self, level: Id, picked: Option<Id>, at: P2, hit: Option<[f64; 3]>) -> bool {
        if !matches!(self.tool, Tool::Run("wire", None)) {
            return false;
        }
        let Some(id) = picked else { return false };
        let m = &self.session.model;
        let Some(Element::Wire(wire)) = m.elements.get(id) else { return false };
        if wire.feeder.is_some() {
            return false;
        }
        let (joint, height, joint3d, params) = if let Some(point) = hit {
            let Some(g) = m.elements.get(id).and_then(|element| m.run_geom(element)) else { return false };
            let axis = bimcraft_core::view3d::sub(g.b, g.a);
            let len2 = bimcraft_core::view3d::dot(axis, axis);
            if len2 <= TOL * TOL {
                return false;
            }
            let fraction = (bimcraft_core::view3d::dot(bimcraft_core::view3d::sub(point, g.a), axis) / len2).clamp(0.0, 1.0);
            let joint: [f64; 3] = std::array::from_fn(|i| g.a[i] + axis[i] * fraction);
            (P2(joint[0], joint[1]), joint[2], Some(joint), json!({"id":id,"fraction":fraction}))
        } else {
            let axis = wire.end - wire.start;
            if axis.length() <= TOL {
                return false;
            }
            let fraction = ((at - wire.start).dot(axis) / axis.dot(axis)).clamp(0.0, 1.0);
            let joint = wire.start + axis * fraction;
            let end_offset = wire.end_offset.unwrap_or(wire.offset);
            let height = m.elevation(wire.level) + wire.offset + (end_offset - wire.offset) * fraction;
            (joint, height, None, json!({"id":id,"at":[joint.0,joint.1]}))
        };
        let offset = height - m.elevation(m.guid(level));
        if self.run("split", params).is_none() {
            return true;
        }
        self.beam_offset = format!("{offset:.3} mm");
        self.tool = Tool::Run("wire", Some(joint));
        if let Some(point) = joint3d {
            self.free_run_start = Some((point, None));
        }
        true
    }

    /// The lowest local piece of the equipment being placed, at offset 0: what a bottom-edge height stands on.
    pub(crate) fn placing_bottom(&self, m: &Model, level: Guid) -> f64 {
        let Some((family, type_name)) = self.placing() else { return 0.0 };
        let component = Component {
            family,
            type_name,
            level,
            at: P2(0.0, 0.0),
            angle: self.component_angle,
            offset: 0.0,
            mirrored: false,
            params: Default::default(),
            provision: None,
            mount: None,
            detector_space: None,
            automatic_junction: false,
            rack: None,
            rack_rating: None,
            patch_cord_mm: None,
            connection_sides: Vec::new(),
            systems: Vec::new(),
            adaptive: None,
            host: None,
            panel: None,
        };
        m.component_local_pieces(&component).iter().map(|piece| piece.bottom).min_by(f64::total_cmp).unwrap_or(0.0)
    }

    /// Shift at placement: the family's normative position (offset 0) when it has a Mounting Height, else its bottom 1500 mm
    /// over the level.
    pub(crate) fn normative_placement_offset(&self, m: &Model, level: Guid) -> Option<f64> {
        let (family, type_name) = self.placing()?;
        let mounting = m.families.get(&family).and_then(|family| {
            let values = family.values(&type_name, &Default::default()).ok()?;
            match values.get(m.language.word(msg!("Mounting Height"))) {
                Some(bimcraft_core::family::Val::Number(_)) => Some(()),
                _ => None,
            }
        });
        Some(if mounting.is_some() { 0.0 } else { 1500.0 - self.placing_bottom(m, level) })
    }

    /// The offset a placement stands at, shared by the click and its preview: Shift takes the family's normative height,
    /// bottom-height mode measures the typed height down to the equipment's bottom, else the typed offset. `None` when the
    /// typed offset is no number.
    pub(crate) fn placement_offset(&self, m: &Model, level: Guid, shift: bool) -> Option<f64> {
        let mut offset = m.units.parse(&self.component_offset)?;
        if shift {
            if let Some(normative) = self.normative_placement_offset(m, level) {
                offset = normative;
            }
        } else if self.height_by_bottom {
            offset -= self.placing_bottom(m, level);
        }
        Some(offset)
    }

    /// A click of a run's tool at `p`: the start, then the end, which makes it, and with Chain starts the next there.
    pub(crate) fn place_run(&mut self, level: Id, p: P2) {
        self.place_run_lifted(level, p, (0.0, 0.0));
    }

    /// A click of a run's tool at `p`, its start `lift.0` mm over `level` and its end `lift.1` (in the 3D view, the faces they
    /// were clicked on): the Options Bar's offset over each; where they differ, the run climbs from one to the other (a
    /// brace), and over one point, it stands (a riser).
    pub(crate) fn place_run_lifted(&mut self, level: Id, p: P2, lift: (f64, f64)) {
        let Tool::Run(category, start) = self.tool.clone() else { return };
        let Some(a) = start else {
            self.tool = Tool::Run(category, Some(p));
            return;
        };
        let end_connection = if category == "wire" { self.wire_end_connection.take() } else { None };
        let vertical = matches!(category, "wire" | "cablecarrier") && self.run_vertical;
        let p = if vertical { a } else { p };
        let climbs = (lift.1 - lift.0).abs() > TOL;
        if a.dist(p) <= TOL && !climbs && !vertical {
            return;
        }
        let m = std::sync::Arc::clone(&self.session.model);
        match self.run_params(&m, category, level, a, p) {
            Ok(mut params) => {
                let offset = params["offset"].as_f64().unwrap_or(0.0);
                if lift.0 != 0.0 {
                    params["offset"] = json!(offset + lift.0);
                }
                if climbs {
                    params["end_offset"] = json!(offset + lift.1);
                }
                // A chain click continues the cable that ends here: one route, no gap.
                if category == "wire"
                    && self.wire_start_connection.is_none()
                    && let Some(route) =
                        bimcraft_core::low_voltage::wire_ending_at(&m, m.guid(level), a, m.elevation(level) + offset + lift.0)
                {
                    params["route"] = json!(route);
                    if let Some(fields) = params.as_object_mut() {
                        fields.remove("type");
                    }
                }
                if category == "wire"
                    && let Some((device, height)) = self.wire_start_connection
                {
                    params["start_connection"] = self.wire_port_connection(device, height);
                }
                if let Some((device, height)) = end_connection {
                    params["end_connection"] = self.wire_port_connection(device, height);
                }
                if self.interface == crate::settings::Interface::Engineer
                    && !params["start_connection"]["terminal"].is_null()
                    && !params["end_connection"]["terminal"].is_null()
                    && let Some(end) = end_connection
                {
                    self.review_connection(params, end, p);
                    return;
                }
                if let Some(result) = self.run(command(category), params) {
                    self.wire_start_connection = end_connection.filter(|_| self.chain);
                    self.tool = Tool::Run(category, self.chain.then_some(p));
                    if matches!(category, "wire" | "cablecarrier") && !self.run_end_offset.trim().is_empty() && self.chain {
                        self.beam_offset = self.run_end_offset.clone();
                    }
                    if category == "cablecarrier"
                        && let Some(id) = result["ids"].as_array().and_then(|ids| ids.first()).and_then(Value::as_u64)
                    {
                        self.offer_carrier_attachment(id);
                    }
                }
            }
            Err(e) => self.status = Status { text: e, error: true },
        }
    }

    pub(crate) fn advance_connected_run(&mut self, end: (Guid, f64), at: P2) {
        self.wire_start_connection = self.chain.then_some(end);
        self.tool = Tool::Run("wire", self.chain.then_some(at));
        if self.sheet == crate::Sheet::View3D && self.free_run_3d {
            self.free_run_start = None;
        } else if self.chain && !self.run_end_offset.trim().is_empty() {
            self.beam_offset = self.run_end_offset.clone();
        }
    }

    /// A click of a standing tool at `at`.
    pub(crate) fn place_stand(&mut self, level: Id, at: P2, category: &'static str) {
        self.place_stand_lifted(level, at, category, 0.0);
    }

    /// A click of a standing tool at `at`, on a face `lift` mm over `level`.
    pub(crate) fn place_stand_lifted(&mut self, level: Id, at: P2, category: &'static str, lift: f64) {
        let m = std::sync::Arc::clone(&self.session.model);
        match self.stand_params(&m, category, level, at, lift) {
            Ok(params) => {
                self.run(command(category), params);
            }
            Err(e) => self.status = Status { text: e, error: true },
        }
    }

    /// A click of the Column tool at `at`: an architectural column on `level`, its base `base` mm over it (on a face in the 3D
    /// view), as high as the Options Bar says.
    pub(crate) fn place_column(&mut self, level: Id, at: P2, base: f64) {
        match top_params(&self.session.model, level, self.column_top, &self.column_height) {
            Ok(mut p) => {
                p["at"] = json!([at.0, at.1]);
                p["level"] = json!(level);
                if base != 0.0 {
                    p["base_offset"] = json!(base);
                }
                let p = self.typed("column", p);
                self.run("column", p);
            }
            Err(e) => self.status = Status { text: tf("column: {}", &[&e]), error: true },
        }
    }

    /// What a click would make with the run's tool, its start picked, the end at `b`; none while the Options Bar says what
    /// isn't a height.
    pub(crate) fn run_sketch(&self, m: &Model, category: &str, level: Id, a: P2, b: P2) -> Vec<Element> {
        self.run_params(m, category, level, a, b).ok().and_then(|p| runs_of(m, &p, category).ok()).unwrap_or_default()
    }

    /// What a click would make with a standing tool at `at`.
    pub(crate) fn stand_sketch(&self, m: &Model, category: &str, level: Id, at: P2) -> Option<Element> {
        self.stand_params(m, category, level, at, 0.0).ok().and_then(|p| stood_of(m, &p, category).ok())
    }
}

fn justify_name(j: Justify) -> &'static str {
    match j {
        Justify::Top => "Top",
        Justify::Centre => "Centre",
        Justify::Bottom => "Bottom",
    }
}
