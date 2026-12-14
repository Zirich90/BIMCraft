//! The right-click menu every view has (plans, ceiling plans, sections, elevations, the 3D view,
//! sheets and schedules), as Revit's: what the open view and the selection can do. A menu is groups
//! of [`Item`]s, drawn with separators between them; [`BimApp::context_items`] says which items the
//! moment offers, and [`BimApp::act`] does what one says. A new item is an [`Action`] variant, its
//! label (a row in `lang::WORDS`), the group it joins in `context_items`, and its arm in `act`.

use bimcraft_i18n::msg;

use egui::{Button, Response};

use crate::lang::t;
use crate::{BimApp, Sheet, Tool};

type CarrierPreview<T = serde_json::Value> = Option<(T, Result<crate::low_voltage_ui::impact::Impact, String>)>;

pub(crate) struct WireInTray {
    carrier: bimcraft_core::model::Guid,
    entry: String,
    exit: String,
    compartment: String,
    system: Option<bimcraft_core::low_voltage::systems::System>,
    continue_at_entry: bool,
    incoming: Option<bimcraft_core::model::Guid>,
    picking: bool,
    picked_entry: Option<f64>,
    selection: Vec<bimcraft_core::model::Id>,
    revision: bimcraft_core::model::Guid,
    preview: CarrierPreview,
    refreshed: bool,
    error: String,
}

fn wire_span(model: &bimcraft_core::model::Model, dialog: &WireInTray, length: f64) -> Option<(f64, f64)> {
    let parse = |text: &str| {
        crate::engineer::parse_length(model, text).filter(|value| *value >= 0.0 && *value <= length + 0.0005).map(|value| value.min(length))
    };
    let entry = parse(&dialog.entry)?;
    let exit = if dialog.exit.trim().is_empty() { length } else { parse(&dialog.exit)? };
    ((entry - exit).abs() > bimcraft_core::model::TOL).then_some((entry, exit))
}

pub(crate) struct WireConnectionDialog {
    wire: bimcraft_core::model::Guid,
    device: bimcraft_core::model::Guid,
    end: u8,
    carrier: Option<bimcraft_core::model::Guid>,
    wall: Option<bimcraft_core::model::Guid>,
    frozen_surface: bool,
    exterior: bool,
    bend_radius: String,
    bend_radius_edited: bool,
    point: [String; 3],
    in_carrier: bool,
}

pub(crate) struct CarrierAttachmentDialog {
    carrier: bimcraft_core::model::Guid,
    wires: Vec<bimcraft_core::model::Guid>,
    selected: std::collections::BTreeSet<bimcraft_core::model::Guid>,
    selection: Vec<bimcraft_core::model::Id>,
    revision: bimcraft_core::model::Guid,
    compartments: std::collections::BTreeMap<bimcraft_core::model::Guid, String>,
    preview: CarrierPreview<Vec<(&'static str, serde_json::Value)>>,
    refreshed: bool,
    error: String,
}

pub(crate) struct CarrierFromWireDialog {
    wire: bimcraft_core::model::Guid,
    type_name: String,
    placement: &'static str,
    lateral: String,
}

/// What an item of the menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    SelectWireRoute,
    TraceSks,
    PreviewRouteCarriers,
    ConnectWireTee,
    AddRoutePoint,
    Move,
    MountToSurface,
    /// Esc: the tool's points, else the tool, else the selection.
    Cancel,
    /// Enter: a spline or a polyline made of the points clicked so far.
    Finish,
    /// Enter: the detail lines selected are a custom fill pattern's (Fill Patterns' New Pattern > Custom).
    FinishPick,
    ZoomToFit,
    ZoomIn,
    ZoomOut,
    /// The 3D view's default orientation.
    HomeView,
    /// The Family Editor on the family of what is selected.
    EditFamily,
    EditType,
    SelectAllInstances,
    HideElement,
    HideCategory,
    OverrideGraphics,
    CreateGroup,
    Ungroup,
    Delete,
    /// The linked CAD drawings selected, read again from their files.
    ReloadCad,
    CreateCarrierFromWire,
    ConnectEquipmentToWire,
    DrawWireInCarrier,
    AttachExistingWire,
    /// The camera selected in a plan: open its 3D view.
    OpenView,
    /// The 3D view's Work Plane dialog.
    WorkPlane,
    /// The selected walls' and runs' joins refused (Revit's Disallow Join), or taken up again.
    DisallowJoin,
    AllowJoin,
    /// The selected elements pinned where they are, or unpinned.
    Pin,
    Unpin,
    /// Edit Dimension References: the selected dimension's references picked again.
    EditDimensionReferences,
}

impl Action {
    /// Its label, in English: the menu translates it.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Action::ConnectWireTee => msg!("Connect First Cable to Second (Tee)"),
            Action::PreviewRouteCarriers => msg!("Preview Carriers for Entire Route"),
            Action::SelectWireRoute => msg!("Select Entire Cable Route"),
            Action::TraceSks => msg!("Trace Structured Cabling"),
            Action::AddRoutePoint => msg!("Add Route Point"),
            Action::Move => "Move",
            Action::Cancel => "Cancel",
            Action::Finish => msg!("Finish Drawing"),
            Action::FinishPick => "Finish",
            Action::ZoomToFit => "Zoom to Fit",
            Action::ZoomIn => "Zoom In",
            Action::ZoomOut => "Zoom Out",
            Action::HomeView => "Home View",
            Action::EditFamily => "Edit Family",
            Action::EditType => "Edit Type",
            Action::SelectAllInstances => msg!("Select All Instances"),
            Action::HideElement => "Hide Element",
            Action::HideCategory => "Hide Category",
            Action::OverrideGraphics => "Override Graphics",
            Action::CreateGroup => msg!("Create Group"),
            Action::Ungroup => msg!("Ungroup"),
            Action::Delete => "Delete",
            Action::ReloadCad => msg!("Reload CAD"),
            Action::MountToSurface => msg!("Mount to Surface"),
            Action::CreateCarrierFromWire => msg!("Create Carrier from Wire"),
            Action::ConnectEquipmentToWire => msg!("Connect Equipment to Wire"),
            Action::DrawWireInCarrier => msg!("Draw Cable in Carrier"),
            Action::AttachExistingWire => msg!("Attach Existing Wire"),
            Action::OpenView => msg!("Open Camera View"),
            Action::WorkPlane => msg!("Set Work Plane…"),
            Action::DisallowJoin => msg!("Disallow Join"),
            Action::AllowJoin => msg!("Allow Join"),
            Action::Pin => msg!("Pin"),
            Action::Unpin => msg!("Unpin"),
            Action::EditDimensionReferences => msg!("Edit Dimension References"),
        }
    }

    /// The keys that do the same, shown beside it.
    pub(crate) fn shortcut(self) -> Option<&'static str> {
        match self {
            Action::Cancel => Some("Esc"),
            Action::Finish | Action::FinishPick => Some("Enter"),
            Action::Move => Some("MV"),
            Action::ZoomToFit => Some("ZF"),
            Action::SelectAllInstances => Some("SA"),
            Action::HideElement => Some("EH"),
            Action::HideCategory => Some("VH"),
            Action::CreateGroup => Some("GP"),
            Action::Ungroup => Some("UG"),
            Action::Delete => Some("Del"),
            Action::Pin => Some("PN"),
            Action::Unpin => Some("UP"),
            _ => None,
        }
    }
}

/// An item of the menu: what it does, and whether it can now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub action: Action,
    pub enabled: bool,
}

impl Item {
    fn new(action: Action, enabled: bool) -> Item {
        Item { action, enabled }
    }
}

/// The menu of `groups` on `response`'s right click; the item clicked goes to `chosen`. Free of the
/// app, so a view drawing in a closure that holds it can still offer the menu.
pub(crate) fn menu(response: &Response, groups: &[Vec<Item>], chosen: &mut Option<Action>) {
    response.context_menu(|ui| {
        for (i, group) in groups.iter().filter(|g| !g.is_empty()).enumerate() {
            if i > 0 {
                ui.separator();
            }
            for item in group {
                let mut button = Button::new(t(item.action.label()));
                if let Some(keys) = item.action.shortcut() {
                    button = button.shortcut_text(keys);
                }
                if ui.add_enabled(item.enabled, button).clicked() {
                    *chosen = Some(item.action);
                    ui.close();
                }
            }
        }
    });
}

impl BimApp {
    /// What the menu offers now, in groups: cancelling; what the selection can do; what the view
    /// can (zooming, but not in a schedule).
    pub(crate) fn context_items(&self) -> Vec<Vec<Item>> {
        let some = !self.selection.is_empty();
        let mut first = vec![Item::new(Action::Cancel, some || self.tool != Tool::Modify)];
        if self.finishable() {
            first.insert(0, Item::new(Action::Finish, true));
        }
        if self.picking_pattern_lines() {
            first.insert(0, Item::new(Action::FinishPick, true));
        }
        let mut groups = vec![first];
        if self.wire_and_equipment().is_some() {
            groups.push(vec![Item::new(Action::ConnectEquipmentToWire, true)]);
        }
        if some {
            if self.sheet == Sheet::View3D {
                groups.push(vec![Item::new(Action::Move, true)]);
            }
            let m = &self.session.model;
            if let Some(&first) = self.selection.first()
                && self
                    .selection
                    .iter()
                    .all(|&id| matches!(m.elements.get(id),Some(bimcraft_core::model::Element::Wire(w)) if w.feeder.is_none()))
            {
                let head = bimcraft_core::low_voltage::route_head(m, m.guid(first));
                if self.selection.iter().all(|&id| bimcraft_core::low_voltage::route_head(m, m.guid(id)) == head) {
                    groups.push(vec![Item::new(Action::PreviewRouteCarriers, true)]);
                } else if self.selection.len() == 2 {
                    groups.push(vec![Item::new(Action::ConnectWireTee, true)]);
                }
            }
            if let [id] = self.selection.as_slice() {
                if matches!(self.sheet, Sheet::Plan(_) | Sheet::Ceiling(_)) && bimcraft_core::low_voltage::sks::device(m, *id).is_some() {
                    groups.push(vec![Item::new(Action::TraceSks, true)]);
                }
                if matches!(self.sheet, Sheet::Plan(_) | Sheet::Ceiling(_) | Sheet::View3D)
                    && matches!(
                        m.elements.get(*id),
                        Some(bimcraft_core::model::Element::Wire(_) | bimcraft_core::model::Element::CableCarrier(_))
                    )
                {
                    groups.push(vec![Item::new(Action::AddRoutePoint, true)]);
                }
                if m.elements.get(*id).is_some_and(|element| m.run_geom(element).is_some()) {
                    groups.push(vec![Item::new(Action::MountToSurface, true)]);
                }
                if let Some(bimcraft_core::model::Element::Wire(wire)) = m.elements.get(*id) {
                    if wire.route.is_some() {
                        groups.push(vec![Item::new(Action::SelectWireRoute, true)]);
                    }
                    groups.push(vec![Item::new(Action::CreateCarrierFromWire, wire.carrier.is_none() && wire.feeder.is_none())]);
                }
                if matches!(m.elements.get(*id), Some(bimcraft_core::model::Element::CableCarrier(_))) {
                    groups.push(vec![
                        Item::new(Action::DrawWireInCarrier, true),
                        Item::new(Action::AttachExistingWire, m.carrier_wire_candidates(*id).is_ok_and(|v| !v.is_empty())),
                    ]);
                }
            }
            // A camera picked in a plan: open its 3D view, or delete it.
            let camera =
                matches!(self.selection.as_slice(), [id] if matches!(m.elements.get(id), Some(bimcraft_core::model::Element::View3D(_))));
            if camera {
                groups.push(vec![Item::new(Action::OpenView, true), Item::new(Action::Delete, true)]);
            } else {
                // A family instance selected: its family, as Revit offers it.
                let family = self.selection.iter().any(|id| m.elements.get(id).is_some_and(|e| e.family().is_some()));
                let mut edits = Vec::new();
                if family {
                    edits.push(Item::new(Action::EditFamily, true));
                }
                edits.extend([
                    Item::new(Action::EditType, self.type_subject().is_some()),
                    Item::new(Action::SelectAllInstances, true),
                    Item::new(Action::Delete, true),
                ]);
                groups.push(edits);
                // What is pinned stays where it is until it is unpinned.
                let pinned: Vec<bool> = self.selection.iter().map(|id| m.is_pinned(*id)).collect();
                groups.push(vec![Item::new(Action::Pin, pinned.iter().any(|p| !*p)), Item::new(Action::Unpin, pinned.iter().any(|p| *p))]);
                // Detail lines, regions and notes group; a group comes apart.
                let groupable = self.selection.iter().all(|id| m.elements.get(*id).is_some_and(bimcraft_core::groups::holds));
                if groupable || self.group_selected() {
                    groups.push(vec![Item::new(Action::CreateGroup, groupable), Item::new(Action::Ungroup, self.group_selected())]);
                }
            }
            // Walls and runs mitre against what they meet; any of them may refuse (Revit's Disallow
            // Join). Each item is offered when some selected element would change by taking it.
            let joins: Vec<bool> = self
                .selection
                .iter()
                .filter_map(|id| match m.elements.get(*id) {
                    Some(bimcraft_core::model::Element::Wall(w)) => Some(w.join),
                    Some(e) => e.run().map(|r| r.join),
                    _ => None,
                })
                .collect();
            if !self.linked_cads().is_empty() {
                groups.push(vec![Item::new(Action::ReloadCad, true)]);
            }
            // What the view on screen hides and paints.
            if self.graphic_view().is_some() && !camera {
                groups.push(vec![
                    Item::new(Action::HideElement, true),
                    Item::new(Action::HideCategory, true),
                    Item::new(Action::OverrideGraphics, true),
                ]);
            }
            if !joins.is_empty() {
                groups.push(vec![
                    Item::new(Action::DisallowJoin, joins.iter().any(|j| *j)),
                    Item::new(Action::AllowJoin, joins.iter().any(|j| !*j)),
                ]);
            }
            // A dimension selected alone may have its references edited.
            if let [id] = self.selection.as_slice()
                && let Some(bimcraft_core::model::Element::Dimension(d)) = m.elements.get(*id)
                && !d.alignment
            {
                groups.push(vec![Item::new(Action::EditDimensionReferences, true)]);
            }
        }
        let zoom = vec![Item::new(Action::ZoomToFit, true), Item::new(Action::ZoomIn, true), Item::new(Action::ZoomOut, true)];
        match self.sheet {
            Sheet::Plan(_) | Sheet::Ceiling(_) | Sheet::Section(_) | Sheet::Paper(_) => groups.push(zoom),
            Sheet::View3D => {
                groups.push(vec![Item::new(Action::WorkPlane, self.sketch.is_none())]);
                groups.push([vec![Item::new(Action::HomeView, true)], zoom].concat());
            }
            Sheet::Schedule(_) | Sheet::Table(_) | Sheet::Family(..) => {}
        }
        groups
    }

    /// Do what `action` says.
    pub(crate) fn act(&mut self, action: Action) {
        match action {
            Action::ConnectWireTee => {
                if let [branch, main] = self.selection.as_slice() {
                    self.run("wire_tee", serde_json::json!({"branch":branch,"main":main}));
                }
            }
            Action::PreviewRouteCarriers => {
                if let Some(&id) = self.selection.first() {
                    self.open_route_carriers(id);
                }
            }
            Action::SelectWireRoute => {
                if let [id] = self.selection.as_slice() {
                    let model = &self.session.model;
                    let head = bimcraft_core::low_voltage::route_head(model, model.guid(*id));
                    self.selection =
                        bimcraft_core::low_voltage::route_members(model, head).into_iter().filter_map(|g| model.elements.id(g)).collect();
                }
            }
            Action::TraceSks => self.trace_selected_sks(),
            Action::AddRoutePoint => self.set_tool(Tool::Split),
            Action::Move => self.set_tool(Tool::Move(None)),
            Action::Cancel => self.escape(),
            Action::Finish => self.finish_open_shape(),
            Action::FinishPick => self.finish_pattern_lines(),
            Action::ZoomToFit => self.fit(),
            Action::ZoomIn => self.zoom_view(1.25),
            Action::ZoomOut => self.zoom_view(0.8),
            Action::HomeView => self.home3d(),
            Action::EditFamily => {
                if let Some(f) = self.family_in_hand() {
                    self.edit_family(&f);
                }
            }
            Action::EditType => self.edit_type(),
            Action::SelectAllInstances => self.select_all_instances(),
            Action::HideElement => self.hide_selection(false),
            Action::HideCategory => self.hide_selection(true),
            Action::OverrideGraphics => self.override_selection(),
            Action::CreateGroup => self.create_group(),
            Action::Ungroup => self.ungroup(),
            Action::Delete => self.delete(),
            Action::DrawWireInCarrier => {
                if let [id] = self.selection.as_slice() {
                    self.wire_in_tray = Some(WireInTray {
                        carrier: self.session.model.guid(*id),
                        entry: "0".into(),
                        exit: String::new(),
                        compartment: String::new(),
                        system: self.wire_system,
                        continue_at_entry: false,
                        incoming: None,
                        picking: false,
                        picked_entry: None,
                        selection: self.selection.clone(),
                        revision: self.session.revision(),
                        preview: None,
                        refreshed: false,
                        error: String::new(),
                    });
                }
            }
            Action::AttachExistingWire => {
                if let [id] = self.selection.as_slice() {
                    self.offer_carrier_attachment(*id);
                }
            }
            Action::MountToSurface => {
                if let [id] = self.selection.as_slice() {
                    self.mount_run = Some(*id);
                }
            }
            Action::ConnectEquipmentToWire => {
                if let Some((wire, device)) = self.wire_and_equipment() {
                    let m = &self.session.model;
                    let connection =
                        m.elements.get(wire).and_then(|e| e.run()).and_then(|r| r.connections.iter().find(|c| c.device == m.guid(device)));
                    self.wire_connection = Some(WireConnectionDialog {
                        wire: m.guid(wire),
                        device: m.guid(device),
                        end: connection.map_or(0, |c| c.end),
                        carrier: connection.and_then(|c| c.carrier),
                        wall: connection.and_then(|c| c.surface.as_ref()?.host),
                        frozen_surface: connection.and_then(|c| c.surface.as_ref()).is_some_and(|s| s.host.is_none()),
                        exterior: connection.and_then(|c| c.surface.as_ref()).is_some_and(|s| s.face == "exterior"),
                        bend_radius: connection.and_then(|c| c.min_bend_radius).map(|r| m.units.length(r)).unwrap_or_default(),
                        bend_radius_edited: false,
                        point: connection.map_or([0.0; 3], |c| c.point).map(|v| m.units.length(v)),
                        in_carrier: connection.is_some_and(|c| c.in_carrier),
                    });
                }
            }
            Action::CreateCarrierFromWire => {
                if let [id] = self.selection.as_slice() {
                    let id = *id;
                    if self
                        .session
                        .model
                        .elements
                        .get(id)
                        .is_some_and(|element| matches!(element, bimcraft_core::model::Element::Wire(wire) if wire.carrier.is_none() && wire.feeder.is_none()))
                    {
                        let m = &self.session.model;
                        let type_name = m.carrier_settings.as_ref().map(|v| v.default_type.as_str()).filter(|v| !v.is_empty())
                            .or_else(|| m.default_type("cablecarrier")).unwrap_or_default().to_owned();
                        self.carrier_from_wire = Some(CarrierFromWireDialog {
                            wire: m.guid(id), type_name, placement: "centre", lateral: m.units.length(0.0),
                        });
                    }
                }
            }
            Action::WorkPlane => self.open_work_plane(),
            Action::ReloadCad => {
                for cad in self.linked_cads() {
                    self.run("reload_cad", serde_json::json!({"cad": cad}));
                }
            }
            Action::OpenView => {
                if let Some(&id) = self.selection.first() {
                    self.open_3d(Some(id));
                }
            }
            Action::DisallowJoin => self.set_joins(false),
            Action::AllowJoin => self.set_joins(true),
            Action::Pin => self.set_pinned(true),
            Action::Unpin => self.set_pinned(false),
            Action::EditDimensionReferences => self.start_dimension_refs_edit(),
        }
    }

    /// Pin every selected element, or unpin them, as one command; those already as asked are left.
    pub(crate) fn set_pinned(&mut self, pinned: bool) {
        let ids: Vec<bimcraft_core::model::Id> =
            self.selection.iter().copied().filter(|id| self.session.model.is_pinned(*id) != pinned).collect();
        if !ids.is_empty() {
            self.run(if pinned { "pin" } else { "unpin" }, serde_json::json!({"ids": ids}));
        }
    }

    /// Turn the joins of every selected wall and run off or on, as one command: the flag acts on the
    /// whole element, both ends alike, and is saved with it.
    fn set_joins(&mut self, join: bool) {
        let ids: Vec<bimcraft_core::model::Id> = self
            .selection
            .iter()
            .copied()
            .filter(|id| {
                self.session
                    .model
                    .elements
                    .get(*id)
                    .is_some_and(|e| matches!(e, bimcraft_core::model::Element::Wall(_)) || e.run().is_some())
            })
            .collect();
        if !ids.is_empty() {
            self.run("modify", serde_json::json!({"ids": ids, "join": join}));
        }
    }

    /// The linked CAD drawings the selection places, when all it holds are imports of linked drawings; else none.
    fn linked_cads(&self) -> Vec<String> {
        let m = &self.session.model;
        let mut names = Vec::new();
        for id in &self.selection {
            match m.elements.get(*id) {
                Some(bimcraft_core::model::Element::CadImport(ci)) if m.cads.get(&ci.cad).is_some_and(|c| c.path().is_some()) => {
                    if !names.contains(&ci.cad) {
                        names.push(ci.cad.clone());
                    }
                }
                _ => return Vec::new(),
            }
        }
        names
    }

    fn wire_and_equipment(&self) -> Option<(bimcraft_core::model::Id, bimcraft_core::model::Id)> {
        use bimcraft_core::model::Element;
        let [a, b] = self.selection.as_slice() else { return None };
        let m = &self.session.model;
        for (wire, device) in [(*a, *b), (*b, *a)] {
            if matches!(m.elements.get(wire),Some(Element::Wire(r)) if r.feeder.is_none())
                && matches!(m.elements.get(device),Some(Element::Component(c)) if c.is_placed())
            {
                return Some((wire, device));
            }
        }
        None
    }

    pub(crate) fn wire_connection_window(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.wire_connection.take() else { return };
        let mut connect = false;
        let mut cancel = false;
        let response = egui::Modal::new(egui::Id::new("wire-connection")).show(ctx, |ui| {
            ui.heading(t("Connect Equipment to Wire"));
            let old_end = dialog.end;
            ui.horizontal(|ui| {
                ui.label(t(msg!("Cable end")));
                ui.selectable_value(&mut dialog.end, 0, t(msg!("First end")));
                ui.selectable_value(&mut dialog.end, 1, t(msg!("Second end")));
            });
            if old_end != dialog.end {
                let connection = self
                    .session
                    .model
                    .elements
                    .get(dialog.wire)
                    .and_then(|e| e.run())
                    .and_then(|r| r.connections.iter().find(|c| c.device == dialog.device && c.end == dialog.end));
                dialog.point = connection.map_or([0.0; 3], |c| c.point).map(|v| self.session.model.units.length(v));
                dialog.in_carrier = connection.is_some_and(|c| c.in_carrier);
                dialog.carrier = connection.and_then(|c| c.carrier);
                dialog.wall = connection.and_then(|c| c.surface.as_ref()?.host);
                dialog.frozen_surface = connection.and_then(|c| c.surface.as_ref()).is_some_and(|s| s.host.is_none());
                dialog.exterior = connection.and_then(|c| c.surface.as_ref()).is_some_and(|s| s.face == "exterior");
                dialog.bend_radius =
                    connection.and_then(|c| c.min_bend_radius).map(|r| self.session.model.units.length(r)).unwrap_or_default();
                dialog.bend_radius_edited = false;
            }
            let model = &self.session.model;
            let route_name = |guid| {
                model
                    .elements
                    .get(guid)
                    .and_then(|e| e.run())
                    .map(|run| format!("{}: {}", model.elements.id(guid).unwrap_or_default(), run.type_name))
                    .unwrap_or_else(|| t(msg!("Main wire route")).to_owned())
            };
            let label = ui.label(t(msg!("Route carrier")));
            egui::ComboBox::from_id_salt("connection-route-carrier")
                .selected_text(dialog.carrier.map_or_else(|| t("Main wire route").to_owned(), route_name))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut dialog.carrier, None, t("Main wire route"));
                    for (id, element) in model.elements.iter() {
                        if let bimcraft_core::model::Element::CableCarrier(run) = element
                            && run.feeder.is_none()
                        {
                            ui.selectable_value(&mut dialog.carrier, Some(model.guid(*id)), format!("{id}: {}", run.type_name));
                        }
                    }
                })
                .response
                .labelled_by(label.id);
            let can_carrier =
                dialog.carrier.is_some() || model.elements.get(dialog.wire).and_then(|e| e.run()).is_some_and(|r| r.carrier.is_some());
            let wall_name = |id| format!("{} {id}", t("Wall"));
            let label = ui.label(t("Mounting surface"));
            egui::ComboBox::from_id_salt("wire-mounting-surface")
                .selected_text(dialog.wall.and_then(|wall| model.elements.id(wall)).map_or_else(
                    || t(if dialog.frozen_surface { "Saved plane (wall deleted)" } else { "Fixed point" }).to_owned(),
                    wall_name,
                ))
                .show_ui(ui, |ui| {
                    if ui.selectable_label(dialog.wall.is_none() && !dialog.frozen_surface, t("Fixed point")).clicked() {
                        dialog.wall = None;
                        dialog.frozen_surface = false;
                    }
                    for (id, element) in model.elements.iter() {
                        if matches!(element, bimcraft_core::model::Element::Wall(_))
                            && ui.selectable_value(&mut dialog.wall, Some(model.guid(*id)), wall_name(*id)).clicked()
                        {
                            dialog.frozen_surface = false;
                        }
                    }
                })
                .response
                .labelled_by(label.id);
            if dialog.wall.is_some() {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut dialog.exterior, false, t("Interior face"));
                    ui.selectable_value(&mut dialog.exterior, true, t("Exterior face"));
                });
                if dialog.carrier.is_some() {
                    ui.horizontal(|ui| {
                        let label = ui.label(t("Minimum bend radius"));
                        dialog.bend_radius_edited |= ui
                            .add(egui::TextEdit::singleline(&mut dialog.bend_radius).desired_width(140.0))
                            .labelled_by(label.id)
                            .changed();
                    });
                }
            } else if dialog.frozen_surface {
                ui.label(t("The mounting wall was deleted. Select a new wall or a fixed point to reconnect."));
            } else {
                ui.label(t(msg!("Connection point relative to equipment insertion point")));
                for (axis, value) in ["X", "Y", "Z"].into_iter().zip(&mut dialog.point) {
                    ui.horizontal(|ui| {
                        let label = ui.label(axis);
                        ui.add(egui::TextEdit::singleline(value).desired_width(140.0)).labelled_by(label.id);
                    });
                }
            }
            ui.add_enabled_ui(can_carrier, |ui| ui.checkbox(&mut dialog.in_carrier, t(msg!("Create carrier branches"))));
            ui.horizontal(|ui| {
                connect = ui.add_enabled(!dialog.frozen_surface, Button::new(t(msg!("Connect")))).clicked();
                cancel = ui.button(t("Cancel")).clicked();
            });
        });
        if connect {
            let mut params = serde_json::json!({"wire":dialog.wire,"device":dialog.device,
                "end":dialog.end,"carrier":dialog.carrier,"in_carrier":dialog.in_carrier});
            let point: Option<Vec<f64>> = dialog.point.iter().map(|v| self.session.model.units.parse(v)).collect();
            if let Some(wall) = dialog.wall {
                params["surface"] = serde_json::json!({"host":wall,"face":if dialog.exterior {"exterior"} else {"interior"}});
                if dialog.carrier.is_some() && dialog.bend_radius_edited {
                    if dialog.bend_radius.trim().is_empty() {
                        params["min_bend_radius"] = serde_json::Value::Null;
                    } else if let Some(radius) = self.session.model.units.parse(&dialog.bend_radius) {
                        params["min_bend_radius"] = serde_json::json!(radius);
                    } else {
                        self.status = crate::Status { text: t("Enter a valid bend radius.").into(), error: true };
                        self.wire_connection = Some(dialog);
                        return;
                    }
                }
            } else if let Some(point) = point {
                params["point"] = serde_json::json!(point);
            } else {
                self.status = crate::Status { text: t(msg!("Enter valid connection coordinates.")).into(), error: true };
            }
            if (dialog.wall.is_some() || params.get("point").is_some()) && self.run("wire_connect", params).is_some() {
                return;
            }
        }
        if !cancel && !response.should_close() {
            self.wire_connection = Some(dialog);
        }
    }

    pub(crate) fn mount_run_window(&mut self, ctx: &egui::Context) {
        use bimcraft_core::model::Element;
        let Some(id) = self.mount_run.take() else { return };
        let mut target = None;
        let mut cancel = false;
        let response = egui::Modal::new(egui::Id::new("mount_run")).show(ctx, |ui| {
            ui.heading(t(msg!("Mount to Surface")));
            egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                for (host, element) in self.session.model.elements.iter() {
                    let faces = match element {
                        Element::Wall(_) => [("interior", msg!("Interior")), ("exterior", msg!("Exterior"))],
                        Element::Floor(_) | Element::Ceiling(_) => [("top", msg!("Top")), ("bottom", msg!("Bottom"))],
                        _ => continue,
                    };
                    ui.horizontal(|ui| {
                        ui.label(format!("{} {}", element.category(), host));
                        for (face, label) in faces {
                            if ui.button(t(label)).clicked() {
                                target = Some((host, face));
                            }
                        }
                    });
                }
            });
            cancel = ui.button(t("Cancel")).clicked();
        });
        if let Some((host, face)) = target
            && self.run("run_mount", serde_json::json!({"id":id,"host":host,"face":face})).is_some()
        {
            return;
        }
        if !cancel && !response.should_close() {
            self.mount_run = Some(id);
        }
    }

    pub(crate) fn carrier_from_wire_window(&mut self, ctx: &egui::Context) {
        use bimcraft_core::model::Element;

        let Some(mut dialog) = self.carrier_from_wire.take() else { return };
        let mounted = self.session.model.elements.get(dialog.wire).and_then(Element::run).is_some_and(|run| run.mount.is_some());
        let mut create = false;
        let mut cancel = false;
        let response = egui::Modal::new(egui::Id::new("carrier-from-wire")).show(ctx, |ui| {
            ui.heading(t(msg!("Create Carrier from Wire")));
            let label = ui.label(t("Type:"));
            let combo = egui::ComboBox::from_id_salt("carrier-from-wire-type").selected_text(&dialog.type_name).show_ui(ui, |ui| {
                if let Some(types) = self.session.model.types.runs.get("cablecarrier") {
                    for name in types.keys() {
                        ui.selectable_value(&mut dialog.type_name, name.clone(), name);
                    }
                }
            });
            combo.response.labelled_by(label.id);
            if mounted {
                ui.label(t(msg!("The carrier will keep the wire's mounting surface.")));
            } else {
                ui.label(t(msg!("Wire placement inside carrier:")));
                ui.horizontal(|ui| {
                    for (value, label) in [("top", "Top"), ("centre", "Centre"), ("bottom", "Bottom")] {
                        ui.radio_value(&mut dialog.placement, value, t(label));
                    }
                });
                let label = ui.label(t(msg!("Lateral Offset:")));
                ui.add(egui::TextEdit::singleline(&mut dialog.lateral).desired_width(100.0)).labelled_by(label.id);
            }
            ui.horizontal(|ui| {
                create = ui.button(t(msg!("Create Carrier"))).clicked();
                cancel = ui.button(t("Cancel")).clicked();
            });
        });
        if create {
            let lateral = if mounted { Some(0.0) } else { self.session.model.units.parse(&dialog.lateral) };
            if let Some(lateral) = lateral {
                let placement = if mounted { "centre" } else { dialog.placement };
                if self
                    .run(
                        "cable_carrier",
                        serde_json::json!({"from_wire":dialog.wire,"type":dialog.type_name,
                    "placement":placement,"local_offset":lateral}),
                    )
                    .is_some()
                {
                    return;
                }
            } else {
                self.status = crate::Status { text: t(msg!("Enter a valid lateral offset.")).into(), error: true };
            }
        }
        if !cancel && !response.should_close() {
            self.carrier_from_wire = Some(dialog);
        }
    }

    pub(crate) fn offer_carrier_move(&mut self, params: &serde_json::Value) -> bool {
        use bimcraft_core::model::Element;
        let model = &self.session.model;
        let Some(ids) = params["ids"].as_array() else { return false };
        let carriers: std::collections::BTreeSet<_> = ids
            .iter()
            .filter_map(serde_json::Value::as_u64)
            .filter(|id| matches!(model.elements.get(*id), Some(Element::CableCarrier(_))))
            .map(|id| model.guid(id))
            .collect();
        if carriers.is_empty()
            || !model.elements.values().filter_map(Element::run).any(|run| {
                run.connections.iter().any(|connection| connection.carrier.or(run.carrier).is_some_and(|route| carriers.contains(&route)))
            })
        {
            return false;
        }
        self.carrier_move = Some(params.clone());
        true
    }

    pub(crate) fn carrier_move_window(&mut self, ctx: &egui::Context) {
        let Some(mut params) = self.carrier_move.take() else { return };
        let mut choice = None;
        let mut cancel = false;
        let response = egui::Modal::new(egui::Id::new("move-connected-carrier")).show(ctx, |ui| {
            ui.heading(t(msg!("Move Connected Cable Carrier")));
            ui.horizontal(|ui| {
                if ui.button(t(msg!("Keep Connection"))).clicked() {
                    choice = Some(false);
                }
                if ui.button(t(msg!("Disconnect Equipment"))).clicked() {
                    choice = Some(true);
                }
                cancel = ui.button(t("Cancel")).clicked();
            });
        });
        if let Some(disconnect) = choice {
            params["disconnect_equipment"] = disconnect.into();
            if self.run("move", params).is_some() {
                self.tool = Tool::Modify;
            }
        } else if !cancel && !response.should_close() {
            self.carrier_move = Some(params);
        }
    }

    pub(crate) fn picking_tray_span(&self) -> bool {
        self.wire_in_tray.as_ref().is_some_and(|dialog| dialog.picking)
    }

    pub(crate) fn cancel_tray_span_pick(&mut self) -> bool {
        let Some(dialog) = self.wire_in_tray.as_mut().filter(|dialog| dialog.picking) else { return false };
        dialog.picking = false;
        dialog.picked_entry = None;
        true
    }

    pub(crate) fn tray_span_on_plan(
        &mut self,
        level: bimcraft_core::model::Guid,
        view: bimcraft_core::render::View,
        origin: egui::Pos2,
        pointer: Option<(f32, f32)>,
        click: Option<(f32, f32)>,
        painter: &egui::Painter,
    ) {
        use bimcraft_core::{geom::P2, model::Element};
        let Some(dialog) = self.wire_in_tray.as_mut() else { return };
        let model = &self.session.model;
        let Some(element @ Element::CableCarrier(host)) = model.elements.get(dialog.carrier) else { return };
        let Some(axis) = model.run_geom(element).filter(|_| host.level == level) else { return };
        let lateral = axis.frame().1;
        let offset = host.compartments.get(&dialog.compartment).map_or(0.0, |part| part.offset);
        let a = P2(axis.a[0] + offset * lateral[0], axis.a[1] + offset * lateral[1]);
        let delta = P2(axis.b[0] - axis.a[0], axis.b[1] - axis.a[1]);
        let length = axis.length();
        let screen = |distance: f64| {
            let (x, y) = view.px(a + delta * (distance / length));
            origin + egui::vec2(x, y)
        };
        let station = |pixel| {
            let point = view.mm(pixel);
            let squared = delta.dot(delta);
            if squared * view.scale * view.scale < 1.0 {
                return None;
            }
            let fraction = ((point - a).dot(delta) / squared).clamp(0.0, 1.0);
            let reach = crate::canvas::SNAP / view.scale;
            let projected = a + delta * fraction;
            if point.dist(projected) > reach {
                return None;
            }
            if dialog.continue_at_entry && dialog.picked_entry.is_none() {
                use bimcraft_core::model::TOL;
                let start_z = axis.a[2] + offset * lateral[2];
                let rise = axis.b[2] - axis.a[2];
                let nearest = model
                    .elements
                    .values()
                    .filter_map(|element| {
                        let Element::Wire(wire) = element else { return None };
                        if wire.level != level || wire.feeder.is_some() || wire.end.dist(point) > reach {
                            return None;
                        }
                        let t = ((wire.end - a).dot(delta) / squared).clamp(0.0, 1.0);
                        let z = model.elevation(level) + wire.end_offset.unwrap_or(wire.offset);
                        if wire.end.dist(a + delta * t) > TOL || (z - start_z - rise * t).abs() > TOL {
                            return None;
                        }
                        Some((wire.end.dist(point), t * length))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((_, distance)) = nearest {
                    return Some(distance);
                }
            }
            if projected.dist(a) <= reach {
                return Some(0.0);
            }
            if projected.dist(a + delta) <= reach {
                return Some(length);
            }
            Some(fraction * length)
        };
        let ink = egui::Color32::from_rgb(0, 129, 160);
        if dialog.picking {
            painter.line_segment([screen(0.0), screen(length)], egui::Stroke::new(2.0, ink.gamma_multiply(0.65)));
            let prompt = if dialog.picked_entry.is_some() {
                msg!("Click the cable exit on the tray")
            } else {
                msg!("Click the cable entry on the tray")
            };
            painter.text(
                painter.clip_rect().center_top() + egui::vec2(0.0, 40.0),
                egui::Align2::CENTER_TOP,
                t(prompt),
                egui::FontId::proportional(16.0),
                ink,
            );
        }
        let endpoints = if dialog.picking {
            if let Some(station) = click.and_then(station) {
                match dialog.picked_entry {
                    Some(entry) if (station - entry).abs() > bimcraft_core::model::TOL => {
                        dialog.entry = format!("{entry:.3} mm");
                        dialog.exit = if station == length { String::new() } else { format!("{station:.3} mm") };
                        dialog.picking = false;
                        dialog.picked_entry = None;
                        dialog.error.clear();
                        Some((entry, station))
                    }
                    None => {
                        dialog.picked_entry = Some(station);
                        Some((station, station))
                    }
                    _ => None,
                }
            } else {
                pointer
                    .and_then(station)
                    .map(|at| (dialog.picked_entry.unwrap_or(at), at))
                    .or_else(|| dialog.picked_entry.map(|entry| (entry, entry)))
            }
        } else {
            wire_span(model, dialog, length)
        };
        if let Some((entry, exit)) = endpoints {
            let (start, end) = (screen(entry), screen(exit));
            painter.line_segment([start, end], egui::Stroke::new(4.0, ink));
            painter.circle_filled(start, 5.0, ink);
            if start.distance(end) > 1.0 {
                painter.circle_stroke(end, 6.0, egui::Stroke::new(2.0, ink));
                painter.text(
                    start.lerp(end, 0.5) - egui::vec2(0.0, 10.0),
                    egui::Align2::CENTER_BOTTOM,
                    model.units.with_unit((entry - exit).abs()),
                    egui::FontId::proportional(14.0),
                    ink,
                );
            }
        }
    }

    pub(crate) fn wire_in_tray_window(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.wire_in_tray.take() else { return };
        use crate::low_voltage_ui::impact::{self, Impact};
        if dialog.selection != self.selection {
            return;
        }
        let revision = self.session.revision();
        let changed = revision != dialog.revision;
        if changed {
            dialog.revision = revision;
            dialog.preview = None;
            dialog.error.clear();
            dialog.refreshed = true;
            ctx.request_repaint();
        }
        let model = self.session.model.clone();
        let Some(element @ bimcraft_core::model::Element::CableCarrier(host)) = model.elements.get(dialog.carrier) else { return };
        let Some(axis) = model.run_geom(element) else { return };
        if dialog.picking {
            self.wire_in_tray = Some(dialog);
            return;
        }
        let plan_picking = matches!(self.sheet, Sheet::Plan(key) | Sheet::Ceiling(key) if {
            model.guid(model.plan_level(key).unwrap_or(key)) == host.level
                && (axis.a[0] != axis.b[0] || axis.a[1] != axis.b[1])
        });
        let mut request = None;
        let mut cancel = false;
        let window = crate::popup::Modal::new(egui::Id::new("wire-in-carrier"), t(msg!("Draw Cable in Carrier"))).width(410.0);
        let response = window.show(ctx, |ui| {
            ui.label(format!("{} · {}", t(&host.type_name), crate::engineer::display_length(&model, axis.length())));
            for (caption, field) in
                [(msg!("Entry from carrier start"), &mut dialog.entry), (msg!("Exit from carrier start"), &mut dialog.exit)]
            {
                ui.horizontal(|ui| {
                    let label = ui.label(t(caption));
                    ui.add(egui::TextEdit::singleline(field).hint_text(crate::engineer::display_length(&model, axis.length())))
                        .labelled_by(label.id);
                });
            }
            if !host.compartments.is_empty() {
                egui::ComboBox::from_label(t(msg!("Compartment"))).selected_text(&dialog.compartment).show_ui(ui, |ui| {
                    for name in host.compartments.keys() {
                        ui.selectable_value(&mut dialog.compartment, name.clone(), name);
                    }
                });
            }
            ui.checkbox(&mut dialog.continue_at_entry, t(msg!("Continue the cable ending at entry")));
            if self.interface == crate::settings::Interface::Engineer && !dialog.continue_at_entry {
                ui.horizontal(|ui| {
                    ui.label(t(msg!("System")));
                    if host.system.is_empty() {
                        crate::low_voltage_ui::system_combo(ui, "tray-wire-system", &mut dialog.system, msg!("No system"));
                    } else {
                        ui.label(crate::engineer::carriers::system(&host.system));
                        dialog.system = None;
                    }
                });
            }
            let compartment_ready = host.compartments.is_empty() || !dialog.compartment.is_empty();
            if plan_picking && ui.add_enabled(compartment_ready, Button::new(t(msg!("Pick Entry and Exit on Plan")))).clicked() {
                dialog.picking = true;
                dialog.picked_entry = None;
            }
            let mut incoming = None;
            let distances = wire_span(&model, &dialog, axis.length());
            if let Some((entry, exit)) = distances {
                ui.label(crate::lang::tf(msg!("Length in carrier: {}"), &[&crate::engineer::display_length(&model, (exit - entry).abs())]));
                if dialog.continue_at_entry {
                    use bimcraft_core::{
                        geom::P2,
                        view3d::{add, mul, sub},
                    };
                    let lateral = host.compartments.get(&dialog.compartment).map_or(0.0, |part| part.offset);
                    let point = add(add(axis.a, mul(sub(axis.b, axis.a), entry / axis.length())), mul(axis.frame().1, lateral));
                    use bimcraft_core::low_voltage::{route_head, wire_ends_at};
                    let ends = wire_ends_at(&model, host.level, P2(point[0], point[1]), point[2]);
                    let mut counts = std::collections::BTreeMap::new();
                    for id in &ends {
                        *counts.entry(route_head(&model, model.guid(*id))).or_insert(0) += 1;
                    }
                    let choices: Vec<_> = ends
                        .into_iter()
                        .filter_map(|id| {
                            let wire = model.elements.get(id)?.run()?;
                            let guid = model.guid(id);
                            let head = route_head(&model, guid);
                            if counts.get(&head) != Some(&1)
                                || (!host.system.is_empty() && !wire.system.is_empty() && host.system != wire.system)
                            {
                                return None;
                            }
                            let mark = model.elements.get(head).and_then(|element| element.run()).and_then(|head| {
                                ["Марка", "Mark"]
                                    .iter()
                                    .find_map(|key| head.params.get(*key)?.as_str().filter(|mark| !mark.trim().is_empty()))
                            });
                            Some((guid, id, format!("{} · {}", mark.unwrap_or(t(msg!("No cable mark"))), wire.type_name)))
                        })
                        .collect();

                    match choices.as_slice() {
                        [] => {
                            dialog.incoming = None;
                            ui.label(t(msg!("Choose an entry with a compatible free cable end.")));
                        }
                        [(guid, _, label)] => {
                            incoming = Some(*guid);
                            dialog.incoming = incoming;
                            ui.label(label);
                        }
                        _ => {
                            if !choices.iter().any(|(guid, ..)| dialog.incoming == Some(*guid)) {
                                dialog.incoming = None;
                            }
                            ui.label(t(msg!("Select the cable to continue")));
                            egui::ScrollArea::vertical().max_height(130.0).show(ui, |ui| {
                                for (guid, id, label) in choices {
                                    ui.radio_value(&mut dialog.incoming, Some(guid), format!("{label} · #{id}"));
                                }
                            });
                            incoming = dialog.incoming;
                        }
                    }
                }
            }
            let candidate =
                distances.filter(|_| compartment_ready && (!dialog.continue_at_entry || incoming.is_some())).map(|(entry, exit)| {
                    let mut params =
                        serde_json::json!({"in_carrier":dialog.carrier, "entry":entry, "exit":exit, "compartment":dialog.compartment});
                    if let Some(guid) = incoming {
                        params["route"] = serde_json::json!(guid);
                        params
                    } else {
                        let mut request = self.typed("wire", params);
                        if let Some(map) = request.as_object_mut() {
                            map.remove("system");
                            if let Some(system) = dialog.system {
                                map.insert("system".into(), serde_json::json!(system.code()));
                            }
                        }
                        request
                    }
                });
            if let Some(params) = &candidate {
                if dialog.preview.as_ref().is_none_or(|(prior, _)| prior != params) {
                    let report = self.preview_command("wire", params).map(|(after, result)| {
                        let mut impact = Impact::default();
                        impact.length(msg!("Length in carrier"), Some(0.), impact::length(&after, impact::ids(&result), false));
                        if let Some(id) = model.elements.id(dialog.carrier) {
                            impact.carrier(id, &model, &after);
                        }
                        impact
                    });
                    dialog.preview = Some((params.clone(), report));
                    dialog.error.clear();
                }
            } else {
                dialog.preview = None;
            }
            if dialog.refreshed {
                ui.weak(t(msg!("The project changed. Review the updated preview.")));
            }
            if let Some((_, preview)) = &dialog.preview {
                match preview {
                    Ok(report) => report.show(ui),
                    Err(error) => {
                        impact::heading(ui);
                        impact::blocked(ui, error);
                    }
                }
            }
            if !dialog.error.is_empty() {
                impact::blocked(ui, &dialog.error);
            }
            ui.horizontal(|ui| {
                let ready = !changed && !dialog.picking && matches!(&dialog.preview, Some((_, Ok(_))));
                if ui.add_enabled(ready, Button::new(t(msg!("Place Cable")))).clicked() {
                    request = candidate;
                }
                cancel = ui.button(t("Cancel")).clicked();
            });
        });
        if let Some(request) = request {
            match self.exec("wire", &request) {
                Ok(result) => {
                    if self.interface == crate::settings::Interface::Engineer
                        && let Some(id) = result["ids"][0].as_u64()
                    {
                        self.selection = vec![id];
                    }
                    return;
                }
                Err(error) => dialog.error = error,
            }
        }
        if !cancel && !response.should_close() {
            self.wire_in_tray = Some(dialog);
        }
    }

    pub(crate) fn offer_carrier_attachment(&mut self, carrier: bimcraft_core::model::Id) {
        let m = &self.session.model;
        if let Ok(wires) = m.carrier_wire_candidates(carrier)
            && !wires.is_empty()
        {
            self.carrier_attachment = Some(CarrierAttachmentDialog {
                carrier: m.guid(carrier),
                wires: wires.into_iter().map(|id| m.guid(id)).collect(),
                selected: Default::default(),
                compartments: Default::default(),
                selection: self.selection.clone(),
                revision: self.session.revision(),
                preview: None,
                refreshed: false,
                error: String::new(),
            });
        }
    }

    pub(crate) fn carrier_attachment_window(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.carrier_attachment.take() else { return };
        use crate::low_voltage_ui::impact::{self, Impact};
        if self.selection != dialog.selection {
            return;
        }
        let Some(carrier) = self.session.model.elements.id(dialog.carrier) else { return };
        let revision = self.session.revision();
        let changed = revision != dialog.revision;
        if changed {
            dialog.revision = revision;
            let Ok(wires) = self.session.model.carrier_wire_candidates(carrier) else { return };
            dialog.wires = wires.into_iter().map(|id| self.session.model.guid(id)).collect();
            dialog.selected.retain(|g| dialog.wires.contains(g));
            dialog.compartments.clear();
            dialog.preview = None;
            dialog.error.clear();
            dialog.refreshed = true;
            ctx.request_repaint();
        }
        let ids: Vec<_> = dialog.wires.iter().filter_map(|guid| self.session.model.elements.id(*guid)).collect();
        let conflicts = self.session.model.carrier_attachment_conflicts(carrier, &ids);
        let model = self.session.model.clone();
        let Some(host) = model.run_of(carrier) else { return };
        let mut line_marks = std::collections::BTreeMap::<_, std::collections::BTreeSet<_>>::new();
        for e in model.elements.values() {
            if let bimcraft_core::model::Element::ElectricalLine(line) = e
                && !line.mark_prefix.is_empty()
            {
                for guid in &line.segments {
                    line_marks.entry(*guid).or_default().insert(line.mark_prefix.as_str());
                }
            }
        }
        let mut attach = false;
        let mut cancel = false;
        let response = egui::Modal::new(egui::Id::new("carrier-attachment")).show(ctx, |ui| {
            ui.heading(t(msg!("Attach Existing Wire")));
            ui.label(t(msg!("Select the overlapping wire segments to attach.")));
            egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                for wire in &dialog.wires {
                    if let Some(id) = self.session.model.elements.id(*wire) {
                        let m = &self.session.model;
                        let e = m.elements.get(id);
                        let length = e
                            .and_then(|e| m.run_geom(e))
                            .map(|g| {
                                if self.interface == crate::settings::Interface::Engineer && !m.units.imperial() {
                                    crate::low_voltage_ui::metres(g.length())
                                } else {
                                    m.units.with_unit(g.length())
                                }
                            })
                            .unwrap_or_default();
                        let system = e.and_then(|e| e.run()).map(|w| w.system.as_str()).unwrap_or_default();
                        let label = crate::lang::tf(msg!("Wire {}"), &[&id.to_string()]);
                        let route = e.and_then(|e| e.run()).and_then(|w| w.route).unwrap_or(*wire);
                        let mark = crate::engineer::carriers::cable_mark(m, route);
                        let line_labels = line_marks
                            .get(wire)
                            .or_else(|| line_marks.get(&route))
                            .into_iter()
                            .flatten()
                            .copied()
                            .collect::<Vec<_>>()
                            .join(", ");
                        ui.horizontal_wrapped(|ui| {
                            let choice = mark.unwrap_or(&label);
                            let mut checkbox = None;
                            if let Some(&reason) = conflicts.get(&id) {
                                ui.label(format!("{choice} — {}", impact::conflict_label(reason))).on_hover_text(reason);
                                dialog.selected.remove(wire);
                            } else {
                                let mut selected = dialog.selected.contains(wire);
                                let control = ui.checkbox(&mut selected, choice);
                                checkbox = Some(control.id);
                                if control.changed() {
                                    if selected {
                                        dialog.selected.insert(*wire);
                                    } else {
                                        dialog.selected.remove(wire);
                                    }
                                    dialog.error.clear();
                                }
                            }
                            let identity = ui.label(if mark.is_some() { label.as_str() } else { t(msg!("No cable mark")) });
                            if !line_labels.is_empty() {
                                ui.label(crate::lang::tf(msg!("Line {}"), &[&line_labels]));
                            }
                            ui.label(format!("{}  {length}", crate::engineer::carriers::system(system)));
                            if !host.compartments.is_empty()
                                && let Some(run) = m.run_of(id)
                            {
                                let slot = dialog.compartments.entry(*wire).or_insert_with(|| run.compartment.clone());
                                ui.add_enabled_ui(dialog.selected.contains(wire), |ui| {
                                    egui::ComboBox::from_id_salt(("wire-slot", wire))
                                        .selected_text(if slot.is_empty() { t(msg!("Compartment")) } else { slot.as_str() })
                                        .show_ui(ui, |ui| {
                                            for name in host.compartments.keys() {
                                                if ui.selectable_value(slot, name.clone(), name).changed() {
                                                    dialog.error.clear();
                                                }
                                            }
                                        })
                                        .response
                                        .labelled_by(if mark.is_some() { identity.id } else { checkbox.unwrap_or(identity.id) });
                                });
                            }
                        });
                    }
                }
            });
            if dialog.refreshed {
                ui.weak(t(msg!("The project changed. Review the updated preview.")));
            }
            let missing_slot = !host.compartments.is_empty()
                && dialog.selected.iter().any(|g| !dialog.compartments.get(g).is_some_and(|name| host.compartments.contains_key(name)));
            if dialog.selected.is_empty() || missing_slot {
                dialog.preview = None;
                if missing_slot {
                    ui.weak(t(msg!("Select a compartment for each selected cable.")));
                }
            } else {
                let mut request = Vec::new();
                for &wire in &dialog.selected {
                    if let Some(name) = dialog.compartments.get(&wire)
                        && model.elements.get(wire).and_then(|e| e.run()).is_some_and(|w| w.compartment != *name)
                    {
                        request.push(("modify", serde_json::json!({"id":wire,"compartment":name})));
                    }
                }
                request.push(("attach_carrier_wires", serde_json::json!({"carrier":dialog.carrier,"ids":dialog.selected})));
                if dialog.preview.as_ref().is_none_or(|(prior, _)| *prior != request) {
                    let report = self.preview_commands(&request).map(|after| {
                        let mut impact = Impact::default();
                        let before = &self.session.model;
                        let selected = || dialog.selected.iter().filter_map(|g| before.elements.id(*g));
                        impact.length(msg!("Length"), impact::length(before, selected(), false), impact::length(&after, selected(), false));
                        impact.carrier(carrier, before, &after);
                        impact
                    });
                    dialog.preview = Some((request, report));
                }
            }
            match &dialog.preview {
                Some((_, Ok(report))) => report.show(ui),
                Some((_, Err(error))) => {
                    impact::heading(ui);
                    impact::blocked(ui, error);
                }
                None => {}
            }
            if !dialog.error.is_empty() {
                impact::blocked(ui, &dialog.error);
            }
            ui.horizontal(|ui| {
                let ready = !changed && matches!(&dialog.preview, Some((_, Ok(_))));
                attach = ui.add_enabled(ready, Button::new(t(msg!("Attach Selected Wires")))).clicked();
                cancel = ui.button(t("Cancel")).clicked();
            });
        });
        if attach && let Some((request, Ok(_))) = &dialog.preview {
            let result = if let [(command, params)] = request.as_slice() {
                self.exec(command, params).map(|_| ())
            } else {
                self.exec_batch(t(msg!("Attach Selected Wires")), request).map(|_| ())
            };
            match result {
                Ok(()) => return,
                Err(error) => dialog.error = error,
            }
        }
        if !cancel && !response.should_close() {
            self.carrier_attachment = Some(dialog);
        }
    }

    /// The menu on a view's `response`, doing what's chosen from it.
    pub(crate) fn context_menu(&mut self, response: &Response) {
        let groups = self.context_items();
        let mut chosen = None;
        menu(response, &groups, &mut chosen);
        if let Some(action) = chosen {
            self.act(action);
        }
    }
}
