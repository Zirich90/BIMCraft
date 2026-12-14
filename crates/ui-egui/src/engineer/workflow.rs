//! Shortcuts share the selection and the existing commands of the document.
use super::{BimApp, Element, Tool, t};
use crate::{Sheet, context::Action};
use bimcraft_core::{geom::P2, handles::Handle, model::Id, view3d::P3};
use bimcraft_i18n::msg;
use egui::{Context, Pos2, Ui};

/// Absolute elevations at both ends, using the same section envelope as the model.
pub(crate) fn beam_section(ui: &mut Ui, m: &super::Model, g: bimcraft_core::runs::Geom) {
    let half = g.half();
    egui::Grid::new(ui.next_auto_id()).spacing(egui::vec2(6., 2.)).min_col_width(0.).show(ui, |ui| {
        ui.weak("Z");
        ui.weak(t("Start"));
        ui.weak(t("End"));
        ui.end_row();
        for (name, delta) in [("Top", half), (msg!("Beam axis"), 0.), ("Bottom", -half)] {
            if g.vertical() && name != "Beam axis" {
                continue;
            }
            ui.label(t(name));
            for point in [g.a, g.b] {
                ui.label(super::display_length(m, point[2] + delta));
            }
            ui.end_row();
        }
    });
}

impl BimApp {
    pub(super) fn recall_selection(&mut self, ui: &mut Ui) {
        let m = &self.session.model;

        if super::chrome::command_slot(
            ui,
            !self.focus_saved_selection.is_empty(),
            crate::icons::Icon::SelectById,
            msg!("Recall selection"),
            false,
            msg!("No remembered selection"),
        ) {
            let ids: Vec<_> = self
                .focus_saved_selection
                .iter()
                .filter_map(|&(id, g)| (m.elements.get(id).is_some() && m.guid(id) == g).then_some(id))
                .collect();
            if ids.is_empty() {
                self.focus_saved_selection.clear();
            } else {
                self.set_tool(Tool::Modify);
                self.selection = ids;
            }
        }
    }
    pub(super) fn alarm_with_ports(&self, id: Id) -> bool {
        let m = &self.session.model;
        matches!(m.elements.get(id), Some(Element::Component(c)) if m.families.get(&c.family).is_some_and(|f| f.category == bimcraft_core::family::Category::AlarmPanel))
            && m.elements.values().any(|e| matches!(e, Element::ElectricalTerminal(p) if p.device == m.guid(id)))
    }

    pub(super) fn inspector_tabs(&mut self, ui: &mut Ui) -> bool {
        if self.tool != Tool::Modify
            || self.selection.is_empty()
            || self.sketch.is_some()
            || self.note_edit.is_some()
            || self.ortho.is_some()
        {
            return false;
        }
        let m = &self.session.model;
        let id = self.selection[0];
        let Some(e) = m.elements.get(id) else { return false };
        let route = matches!(e, Element::CableCarrier(_) | Element::Wire(_));
        let special = route || matches!(e, Element::Component(_));
        let key = ui.id().with(("focus-inspector", m.uid, &self.selection));
        let device = self.selection.len() == 1 && matches!(e, Element::Component(_));
        let single_beam = self.selection.len() == 1 && matches!(e, Element::Beam(_));
        let geometry = if single_beam { m.run_geom(e) } else { None };
        let fold_section = self.options_rect.height() < 355. && geometry.is_some();
        let saved = ui.data(|d| d.get_temp::<u8>(key));
        let ports_first = device
            && crate::style::dark_focus()
            && crate::lang::get() == crate::lang::Lang::Russian
            && egui::TextStyle::Body.resolve(ui.style()).size > 14.
            && self.alarm_with_ports(id);
        let connected = saved.is_none()
            && device
            && (super::placement::mounting_base(m, id).is_some()
                || m.elements.values().any(|e| matches!(e, Element::ElectricalTerminal(p) if p.device == m.guid(id))));
        let group = self.height_group(ui, key);
        let mut page = saved.unwrap_or(u8::from(special && group.is_none() && !connected));
        if self.focus_show_properties.take() == Some(id) {
            page = 0;
        }
        if ui.data(|d| d.get_temp::<bool>(egui::Id::new("focus-enter-parameters")).is_some()) {
            page = u8::from(route);
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding.x = 3.;
            ui.spacing_mut().item_spacing.x = 3.;
            for (n, title) in [(0, msg!("Object properties")), (1, msg!("Object actions")), (2, msg!("Object info"))] {
                let tab = ui.selectable_value(&mut page, n, t(title));
                if n == 0 && single_beam && !fold_section {
                    Self::enter_parameters(&tab);
                }
            }
        });
        ui.data_mut(|d| d.insert_temp(key, page));
        ui.separator();
        if page == 0
            && self.selection.len() == 1
            && let Some(Element::Beam(beam)) = self.session.model.elements.get(id)
        {
            let m = &self.session.model;
            let level = m.elevation(beam.level);
            ui.vertical(|ui| {
                for (name, offset) in [("Start", beam.offset), ("End", beam.end_offset.unwrap_or(beam.offset))] {
                    ui.strong(format!("{} · Z {}", t(name), super::display_length(m, level + offset)));
                }
            });
            if let Some(g) = geometry {
                if fold_section {
                    let title = t(msg!("Beam section elevations"));
                    if crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
                        let section = egui::CollapsingHeader::new(title).show_unindented(ui, |ui| {
                            beam_section(ui, m, g);
                            ui.min_rect()
                        });
                        let header = &section.header_response;
                        Self::enter_parameters(header);
                        if (header.clicked() || header.gained_focus() || (header.has_focus() && section.openness < 1.))
                            && let Some(table) = section.body_returned
                        {
                            ui.scroll_to_rect(header.rect.union(table), None);
                        }
                    } else {
                        ui.collapsing(title, |ui| beam_section(ui, m, g));
                    }
                } else {
                    beam_section(ui, m, g);
                }
            }
        }
        if page == 0 && self.paper_detail_properties(ui) {
            return true;
        }
        if page != 2 {
            self.selected_line_buttons(ui, id);
        }
        if page == 0 && self.selection.len() == 1 {
            self.selected_cable_ends(ui, id);
        }
        let placed_device = page == 0 && device && !ports_first && self.selected_device_placement(ui, id);
        if page != 2
            && self.selection.len() == 1
            && (self.plan_level().is_some() || self.sheet == Sheet::View3D)
            && self.routing_shortcuts(ui, id)
        {
            return true;
        }
        match page {
            0 => {
                let placement = if let Some(group) = group {
                    self.group_height_panel(ui, &group, key);
                    true
                } else {
                    placed_device
                };
                if device {
                    self.engineer_connections(ui, self.session.model.guid(id));
                }
                let placement = placement || (ports_first && self.selected_device_placement(ui, id));
                self.properties_with_placement(ui, placement);
            }
            1 => {
                if self.compact_carrier(ui, id) {
                    self.carrier_service_panel(ui, id, true);
                }
                self.selection_tools(ui);
                if !special {
                    for a in [Action::SelectAllInstances, Action::OverrideGraphics] {
                        if ui.button(t(a.label())).clicked() {
                            self.act(a);
                            break;
                        }
                    }
                } else {
                    return false;
                }
            }
            _ => {
                let m = &self.session.model;
                ui.strong(format!("{} · {}", t(msg!("Selection")), self.selection.len()));
                let mut total = 0.;
                for &k in &self.selection {
                    if let Some(e) = m.elements.get(k)
                        && let Some(g) = m.run_geom(e)
                    {
                        total += g.length();
                    }
                }
                if total > 0. {
                    ui.label(format!("{} · {}", t("Length"), m.units.with_unit(total)));
                }
                for &k in self.selection.iter().take(50) {
                    let Some(e) = m.elements.get(k) else { continue };
                    ui.horizontal(|ui| {
                        ui.label(format!("№{k}"));
                        ui.label(crate::lang::category(e.category(), false));
                    });
                    if let Some(r) = e.run() {
                        ui.label(format!("{} · {}", r.type_name, super::carriers::system(&r.system)));
                        if let Some(g) = m.run_geom(e) {
                            ui.label(format!("Z  {} → {}", m.units.with_unit(g.a[2]), m.units.with_unit(g.b[2])));
                        }
                    }
                    if let Element::Component(c) = e {
                        ui.label(format!("{} · {}", c.family, c.type_name));
                    }
                }
                if self.selection.len() > 50 {
                    ui.weak(format!("+ {}", self.selection.len() - 50));
                }
            }
        }
        true
    }
    fn routing_shortcuts(&mut self, ui: &mut Ui, id: Id) -> bool {
        let m = &self.session.model;
        let Some(e) = m.elements.get(id) else { return false };
        match e {
            Element::Component(c) if c.is_placed() => {
                let owner = m.guid(id);
                let Ok(free) = bimcraft_core::low_voltage::ports::free_terminals(m, owner, None, None) else { return false };
                if free.is_none()
                    && c.systems.is_empty()
                    && super::symbols::starter(m, &c.family).is_none()
                    && bimcraft_core::low_voltage::ports::device_system(m, c).is_none()
                {
                    return false;
                }
                let selected = self.wire_ports.get(&owner).copied().filter(|g| {
                    matches!(
                        m.elements.get(*g), Some(Element::ElectricalTerminal(p)) if p.device == owner
                    )
                });
                let available = free.as_ref().is_none_or(|ports| selected.map_or(!ports.is_empty(), |g| ports.contains(&g)));
                let label = if free.is_none() { msg!("Cable") } else { msg!("Draw cable from port") };
                let button = ui
                    .add_enabled(available, egui::Button::new(t(label)))
                    .on_disabled_hover_text(t(msg!("No free compatible terminal on this device")));
                if ui.data_mut(|d| d.remove_temp::<bool>(egui::Id::new(("focus-connect-port", owner)))).is_some() && button.enabled() {
                    button.request_focus();
                    button.scroll_to_me(None);
                }
                if !button.clicked() {
                    return false;
                }
                if button.has_focus() && crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
                    button.surrender_focus();
                }
                let Some(level) = self.placement_level() else { return false };
                self.set_tool(Tool::Run("wire", None));
                self.wire_system = None;
                self.work_axis = 2;
                self.run_vertical = false;
                self.run_end_offset.clear();
                match (selected, free.as_deref()) {
                    (Some(port), _) => self.connect_picked_port(level, owner, port),
                    (_, Some([port])) => self.connect_picked_port(level, owner, *port),
                    (_, Some(_)) => {
                        self.focus_wire_pick(level, Some(id), button.rect.left_bottom());
                    }
                    (_, None) => {
                        self.wire_ports.remove(&owner);
                        self.free_run_3d = false;
                        self.start_wire_at_device(level, Some(id));
                    }
                }
                true
            }
            Element::CableCarrier(r) | Element::Wire(r) => {
                if matches!(e, Element::Wire(w) if w.feeder.is_some()) {
                    return false;
                }
                let Some(g) = m.run_geom(e) else { return false };
                if matches!(e, Element::CableCarrier(_)) && ui.button(t(Action::DrawWireInCarrier.label())).clicked() {
                    self.act(Action::DrawWireInCarrier);
                    return true;
                }
                let z = m.elevation(r.level);
                let units = m.units;
                if self.sheet == Sheet::View3D {
                    ui.label(format!("Z  {} → {}", m.units.with_unit(g.a[2] - z), m.units.with_unit(g.b[2] - z)));
                }
                ui.horizontal_wrapped(|ui| {
                    for (h, label) in [(Handle::Start, msg!("Continue from start")), (Handle::End, msg!("Continue from end"))] {
                        let (from, to) = if h == Handle::Start { (g.b, g.a) } else { (g.a, g.b) };
                        let height = super::localized_length(units, to[2] - z);
                        let direction = if from[..2] == to[..2] {
                            if to[2] > from[2] { "↑".to_owned() } else { "↓".to_owned() }
                        } else {
                            let angle = (to[1] - from[1]).atan2(to[0] - from[0]).to_degrees();
                            format!("{}°", super::report_display::number(Some(angle.rem_euclid(360.)), 2))
                        };
                        let hint = format!("Z {height} · {direction}");
                        let button = ui.button(t(label)).on_hover_text(&hint);
                        Self::enter_parameters(&button);
                        if button.has_focus() && crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
                            ui.data_mut(|d| {
                                d.insert_temp(egui::Id::new("focus-extension-hint"), (button.id, format!("{hint} · Enter — продолжить")))
                            });
                            if button.clicked() {
                                button.surrender_focus();
                            }
                        }
                        if button.clicked() {
                            self.begin_extension(id, h);
                            return true;
                        }
                    }
                    false
                })
                .inner
            }
            _ => false,
        }
    }

    fn selection_tools(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.sheet == Sheet::View3D, egui::Button::new(t(msg!("Frame selection"))).small())
                .on_disabled_hover_text(t(msg!("Available in 3D only")))
                .clicked()
            {
                self.frame_current();
            }
            if ui.small_button(t(msg!("Isolate selection"))).clicked() {
                self.temp_isolate(false);
            }
            let related = self.selection.iter().any(|&id| {
                matches!(self.session.model.elements.get(id), Some(Element::Component(_) | Element::CableCarrier(_) | Element::Wire(_)))
            });
            if ui
                .add_enabled(related, egui::Button::new(t(msg!("Select related"))).small())
                .on_disabled_hover_text(t(msg!("Select a device, cable or carrier")))
                .clicked()
            {
                self.select_related();
            }
            if ui.small_button(t(msg!("Remember selection"))).clicked() {
                let m = &self.session.model;
                self.focus_saved_selection = self.selection.iter().map(|&id| (id, m.guid(id))).collect();
            }
        });
    }
}

#[derive(Clone, Copy)]
struct Menu {
    owner: Id,
    h: Handle,
    q: P3,
    at: Pos2,
    revision: bimcraft_core::ids::Guid,
}
fn key() -> egui::Id {
    egui::Id::new("focus-handle-menu")
}

pub(crate) fn open(ctx: &Context, owner: Id, h: Handle, q: P3, at: Pos2, revision: bimcraft_core::ids::Guid) {
    ctx.data_mut(|d| d.insert_temp(key(), Menu { owner, h, q, at, revision }));
}

impl BimApp {
    pub(super) fn handle_menu(&mut self, ctx: &Context) {
        let Some(Menu { owner, h, q, at, revision }) = ctx.data(|d| d.get_temp::<Menu>(key())) else { return };
        let valid =
            self.sheet == Sheet::View3D && self.tool == Tool::Modify && self.selection == [owner] && revision == self.session.revision();
        let mut close = !valid || ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if !close {
            let carrier = matches!(self.session.model.elements.get(owner), Some(Element::CableCarrier(_)));
            let wire = matches!(self.session.model.elements.get(owner), Some(Element::Wire(_)));
            let response =
                egui::Area::new(key().with("area")).order(egui::Order::Foreground).fixed_pos(at + egui::vec2(10., 8.)).show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_max_width(225.);
                        if carrier || wire {
                            if h == Handle::Place && ui.button(t(msg!("Add bend"))).clicked() {
                                self.tool = Tool::SplitRoute3D { id: owner, fraction: 0.5, origin: q };
                                close = true;
                            }
                            if matches!(h, Handle::Start | Handle::End)
                                && ui
                                    .button(t(if h == Handle::Start { msg!("Continue from start") } else { msg!("Continue from end") }))
                                    .clicked()
                            {
                                self.begin_extension(owner, h);
                                close = true;
                            }
                            if wire && ui.button(t(Action::SelectWireRoute.label())).clicked() {
                                self.act(Action::SelectWireRoute);
                                close = true;
                            }
                            if carrier && ui.button(t(Action::DrawWireInCarrier.label())).clicked() {
                                self.act(Action::DrawWireInCarrier);
                                close = true;
                            }
                            if ui.button(t(Action::MountToSurface.label())).clicked() {
                                self.act(Action::MountToSurface);
                                close = true;
                            }
                        }
                        if ui.button(t(Action::Move.label())).clicked() {
                            self.act(Action::Move);
                            close = true;
                        }
                        if ui.button(t("Cancel")).clicked() {
                            close = true
                        }
                    });
                });
            close |=
                response.response.clicked_elsewhere() && !ctx.input(|i| i.pointer.any_released() && i.pointer.interact_pos() == Some(at));
        }
        if close {
            ctx.data_mut(|d| d.remove::<Menu>(key()));
        }
    }

    pub(crate) fn begin_extension(&mut self, id: Id, h: Handle) {
        let m = self.session.model.clone();
        let Some(e @ (Element::Wire(r) | Element::CableCarrier(r))) = m.elements.get(id) else { return };
        let Some(g) = m.run_geom(e) else { return };
        let point = if h == Handle::Start { g.a } else { g.b };
        let category = e.category();
        self.set_tool(Tool::Run(category, None));
        self.work_level = Some(r.level);
        if category == "wire" {
            self.wire_system = bimcraft_core::low_voltage::systems::System::named(&r.system);
        }
        self.types.insert(category, r.type_name.clone());
        self.free_run_3d = false;
        self.work_axis = 2;
        self.run_vertical = false;
        self.run_justify = bimcraft_core::model::Justify::Centre;
        self.run_end_offset.clear();
        self.beam_offset = format!("{} mm", point[2] - m.elevation(r.level));
        let start = P2(point[0], point[1]);
        let previous = if h == Handle::Start { g.b } else { g.a };
        let from = P2(previous[0], previous[1]);
        if self.plan_level().is_some() && from != start {
            self.extension_axis = Some((std::sync::Arc::downgrade(&m), [from, start]));
        }
        self.tool = Tool::Run(category, Some(start));
    }
}

impl BimApp {
    pub(crate) fn frame_point(&mut self, at: P3, span: f64) {
        if let Some(cam) = &mut self.orbit.camera {
            cam.target = at;
            let scale = f64::from(cam.width.min(cam.height)) * 0.68 / span.max(500.);
            *cam = cam.zoom(scale / cam.scale, (f64::from(cam.width) / 2., f64::from(cam.height) / 2.));
        }
    }
    pub(crate) fn frame_current(&mut self) {
        self.frame_current_beside(0.);
    }

    pub(super) fn frame_current_beside(&mut self, inset: f32) {
        let Some((_, scene)) = &self.orbit.scene else { return };
        let bounds = scene.boxes(&self.selection.iter().copied().collect());
        let mut points = bounds.values().flat_map(|(a, b)| [*a, *b]);
        let Some(a) = points.next() else { return };
        let (mut lo, mut hi) = (a, a);
        for q in points {
            for k in 0..3 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        let span = super::routing3d::distance(lo, hi);
        self.frame_point(std::array::from_fn(|i| f64::midpoint(lo[i], hi[i])), span);
        // Preserve the orbit target and leave room for the floating inspector.
        if inset > 0.
            && span > 0.
            && let Some(camera) = &mut self.orbit.camera
        {
            let free = (self.view_rect.width() - 2. * inset - 16.).max(64.) / self.view_rect.width().max(1.);
            camera.scale = camera.scale.min(f64::from(camera.width) * f64::from(free) / span);
        }
    }
    fn select_related(&mut self) {
        use std::collections::BTreeSet;
        let m = &self.session.model;
        let chosen: BTreeSet<_> = self.selection.iter().map(|&k| m.guid(k)).collect();
        let mut heads = BTreeSet::new();
        let mut ids: BTreeSet<_> = self.selection.iter().copied().collect();
        for (_, g, e) in m.elements.with_guids() {
            let Element::Wire(w) = e else { continue };
            if chosen.contains(&g)
                || w.carrier.is_some_and(|v| chosen.contains(&v))
                || w.connections.iter().any(|c| chosen.contains(&c.device))
            {
                heads.insert(super::route_head(m, w.feeder.as_ref().map_or(g, |f| f.wire)));
            }
        }
        for (id, g, e) in m.elements.with_guids() {
            let Element::Wire(w) = e else { continue };
            if heads.contains(&super::route_head(m, w.feeder.as_ref().map_or(g, |f| f.wire))) {
                ids.insert(id);
                ids.extend(w.connections.iter().filter_map(|c| m.elements.id(c.device)));
                ids.extend(w.carrier.and_then(|c| m.elements.id(c)));
            }
        }
        self.selection = ids.into_iter().collect();
    }
}
