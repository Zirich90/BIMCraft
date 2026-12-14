//! Resolve the clicked device before committing a plan or spatial wire. Cancelling leaves the first point intact.
use super::{BimApp, Element, Guid, Status, Tool, passport, symbols, t};
use crate::{Sheet, settings::Interface};
use bimcraft_core::{
    low_voltage::{ports, wire_ending_at},
    model::Id,
};
use bimcraft_i18n::msg;
use egui::{Context, Pos2};

pub(crate) struct Pick {
    project: u64,
    level: Id,
    spatial: bool,
    owner: Guid,
    at: Pos2,
    rows: Vec<Row>,
    inspected: Option<Id>,
    revision: Guid,
    reconnect: Option<(Guid, u8)>,
}

pub(super) fn system_label(code: &str) -> &str {
    if crate::lang::get() == crate::lang::Lang::Russian
        && (matches!(code, "power" | "dc") || bimcraft_core::low_voltage::systems::System::named(code).is_some())
    {
        passport::system_label(code)
    } else {
        code
    }
}

// Keep the remaining hits in drawing order so Tab can still pick a cable behind the device.
pub(crate) fn prefer_devices(m: &super::Model, hits: &mut Vec<Id>) {
    hits.retain(|id| match m.elements.get(*id) {
        Some(Element::Component(_)) => true,
        Some(Element::Wire(w)) => w.feeder.is_none(),
        _ => false,
    });
    if hits.len() < 2 {
        return;
    }
    hits.sort_by_key(|id| {
        let Some(Element::Component(c)) = m.elements.get(*id) else { return true };
        c.systems.is_empty()
            && symbols::starter(m, &c.family).is_none()
            && !m.families.get(&c.family).is_some_and(|f| f.device_passports.contains_key(&c.type_name))
    });
}

impl BimApp {
    pub(crate) fn focus_wire_pick(&mut self, level: Id, picked: Option<Id>, at: Pos2) -> bool {
        let Tool::Run("wire", start) = self.tool else { return false };
        if self.interface != Interface::Engineer || self.run_vertical {
            return false;
        }
        let Some(id) = picked else { return false };
        let m = &self.session.model;
        let Some(Element::Component(device)) = m.elements.get(id) else { return false };
        let stacked = self.auto_ports && self.wire_start_connection.is_some_and(|(owner, _)| owner != m.guid(id));
        if !device.is_placed() || (!stacked && start.is_some_and(|a| a.dist(device.at) <= bimcraft_core::model::TOL)) {
            return false;
        }
        let owner = m.guid(id);
        let route = self.port_route(level);
        match rows(m, owner, route, self.tee_source()) {
            Ok(None) => return false,
            Err(text) => self.status = Status { text, error: true },
            Ok(Some(rows)) => {
                if let [only] = rows.as_slice()
                    && only.state == State::Free
                {
                    self.connect_picked_port(level, owner, only.guid);
                } else {
                    if !rows.iter().any(|r| r.state == State::Free) {
                        self.status = unavailable();
                    }
                    self.port_pick = Some(Pick {
                        spatial: self.sheet == Sheet::View3D,
                        project: m.uid,
                        level,
                        owner,
                        at,
                        rows,
                        inspected: None,
                        revision: self.session.revision(),
                        reconnect: None,
                    });
                }
            }
        }
        true
    }

    fn port_route(&self, level: Id) -> Option<Id> {
        let Tool::Run("wire", start) = self.tool else { return None };
        let m = &self.session.model;
        if self.wire_start_connection.is_none() {
            let height = if self.sheet == Sheet::View3D && self.free_run_3d {
                self.free_run_start.as_ref().map(|(p, _)| p[2] - m.elevation(level))
            } else {
                m.units.parse(&self.beam_offset)
            };
            start.zip(height).and_then(|(p, h)| wire_ending_at(m, m.guid(level), p, m.elevation(level) + h))
        } else {
            None
        }
    }

    pub(super) fn connect_picked_port(&mut self, level: Id, owner: Guid, port: Guid) {
        let Some(id) = self.session.model.elements.id(owner) else { return };
        if self.preview_ports(level, owner, port) {
            return;
        }
        self.wire_ports.insert(owner, port);
        self.status = Status::default();
        let free = self.sheet == Sheet::View3D && self.free_run_3d;
        if self.start_wire_at_device(level, Some(id)) {
            if free
                && let Tool::Run(_, Some(a)) = self.tool
                && let Some(z) = self.session.model.units.parse(&self.beam_offset)
            {
                self.free_run_start = Some(([a.0, a.1, self.session.model.elevation(level) + z], None));
            }
        } else {
            if free && let Some((a, _)) = &self.free_run_start {
                // Surface routing ends over the device, at the last bend's actual Z.
                let offset = std::mem::replace(&mut self.beam_offset, format!("{} mm", a[2] - self.session.model.elevation(level)));
                let end = std::mem::take(&mut self.run_end_offset);
                let justify = std::mem::replace(&mut self.run_justify, bimcraft_core::model::Justify::Centre);
                self.end_wire_at_device(level, Some(id));
                self.beam_offset = offset;
                self.run_end_offset = end;
                self.run_justify = justify;
                if !self.status.error && self.connection_preview.is_none() {
                    self.free_run_start = None;
                }
            } else {
                self.end_wire_at_device(level, Some(id));
            }
            let m = &self.session.model;
            if !self.status.error
                && let Some(Element::ElectricalTerminal(tip)) = m.elements.get(port)
                && let Some(mm) = super::connected_length(m, port)
            {
                self.status.text =
                    format!("{} · {} · {} · {}", t("Connected"), tip.name, system_label(&tip.system), crate::low_voltage_ui::metres(mm));
            }
            // Chain still works at bends. An occupied terminal cannot start another cable.
            if !self.status.error && self.wire_start_connection.is_some_and(|(g, _)| g == owner) {
                self.wire_start_connection = None;
                self.tool = Tool::Run("wire", None);
            }
        }
    }

    pub(crate) fn pick_reconnection(&mut self, wire: Id, start: bool, device: Id, level: Id, at: Pos2) {
        let revision = self.session.revision();
        let m = &self.session.model;
        let owner = m.guid(device);
        let end = u8::from(!start);
        let Some(w) = m.run_of(wire) else { return };
        let mut links = w.connections.iter().filter(|c| c.end == end);
        if links.next().is_some_and(|link| {
            link.surface.is_some()
                || link.carrier.is_some()
                || link.in_carrier
                || matches!(m.elements.get(link.device),Some(Element::Component(c)) if c.automatic_junction)
        }) || links.next().is_some()
        {
            self.status = Status { text: t(msg!("Edit this junction or supported connection separately.")).into(), error: true };
            return;
        }
        match rows(m, owner, Some(wire), None) {
            Ok(Some(rows)) => {
                if !rows.iter().any(|r| r.state == State::Free) {
                    self.status = unavailable();
                }
                self.port_pick = Some(Pick {
                    spatial: self.sheet == Sheet::View3D,
                    project: m.uid,
                    level,
                    owner,
                    at,
                    rows,
                    inspected: None,
                    revision,
                    reconnect: Some((m.guid(wire), end)),
                })
            }
            Ok(_) => self.status = Status { text: t(msg!("No free compatible terminal on this device")).into(), error: true },
            Err(text) => self.status = Status { text, error: true },
        }
    }

    fn reconnect_end(&mut self, wire: Guid, end: u8, owner: Guid, port: Guid) {
        use serde_json::json;
        let m = &self.session.model;
        let (Some(w), Some(Element::Component(device))) = (m.run_of(wire), m.elements.get(owner)) else { return };
        let by = device.at - if end == 0 { w.start } else { w.end };
        let mut request = self.wire_port_connection(owner, crate::structure::mounting_height(m, device).unwrap_or_default());
        request["terminal"] = json!(port);
        request["wire"] = json!(wire);
        request["end"] = json!(end);
        if let Some(link) = w.connections.iter().find(|c| c.end == end) {
            request["replace_device"] = json!(link.device);
        }
        let mut commands = Vec::new();
        if by.length() > bimcraft_core::model::TOL {
            commands.push(("move", json!({"ids":[wire],"end":if end==0{"start"}else{"end"},"by":[by.0,by.1]})));
        }
        commands.push(("wire_connect", request));
        self.status = match self.exec_batch(t(msg!("Reconnect cable end")), &commands) {
            Ok(_) => Status { text: t("Connected").into(), error: false },
            Err(text) => Status { text, error: true },
        };
    }

    pub(crate) fn port_pick_window(&mut self, ctx: &Context) {
        let hovering = ctx.data_mut(|d| d.remove_temp::<(Id, Pos2)>(egui::Id::new("focus-hover-device")));
        let Some(mut pick) = self.port_pick.take() else {
            if let Some((id, at)) = hovering
                && self.interface == Interface::Engineer
                && matches!(self.tool, Tool::Modify | Tool::Run("wire", _))
            {
                self.port_preview(ctx, id, at);
            }
            return;
        };
        if self.session.revision() != pick.revision {
            self.status = Status { text: t(msg!("The project changed. Pick the cable again.")).into(), error: true };
            return;
        }
        let m = &self.session.model;
        if self.interface != Interface::Engineer
            || (if pick.reconnect.is_some() { self.tool != Tool::Modify } else { !matches!(self.tool, Tool::Run("wire", _)) })
            || m.uid != pick.project
            || (self.sheet == Sheet::View3D) != pick.spatial
            || (if pick.spatial { self.placement_level() } else { self.plan_level() }) != Some(pick.level)
        {
            return;
        }
        let Some(Element::Component(device)) = m.elements.get(pick.owner) else { return };
        let id = egui::Id::new("focus-plan-port");
        let area = egui::Area::new(id)
            .kind(egui::UiKind::Modal)
            .sense(egui::Sense::hover())
            .order(egui::Order::Foreground)
            .fixed_pos(anchor(self.view_rect, pick.at, pick.rows.len(), pick.rows.iter().any(|r| matches!(r.state, State::Occupied(..)))))
            .movable(false);
        let mut chosen = None;
        let response = egui::Modal::new(id).area(area).backdrop_color(egui::Color32::TRANSPARENT).show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.strong(if pick.reconnect.is_some() { t(msg!("Reconnect cable end")) } else { t("Select terminal") });
            ui.weak(symbols::starter(m, &device.family).map_or(device.family.as_str(), |d| t(d.family)));
            ui.separator();
            egui::ScrollArea::vertical().max_height(265.).show(ui, |ui| {
                for row in &pick.rows {
                    if row.show(ui, Some(&mut pick.inspected)) {
                        chosen = Some(row.guid);
                    }
                }
            });
            if let Some(connection) = pick.inspected {
                ui.separator();
                self.connection_ends(ui, connection, pick.revision);
            }
            if ui.button(t("Cancel")).clicked() {
                ui.close();
            }
        });
        if let Some(port) = chosen {
            if let Some((wire, end)) = pick.reconnect {
                self.reconnect_end(wire, end, pick.owner, port);
            } else {
                self.connect_picked_port(pick.level, pick.owner, port);
            }
        } else if !response.should_close() {
            self.port_pick = Some(pick);
        }
    }
}

const WIDTH: f32 = 332.;
#[derive(Clone, PartialEq)]
enum State {
    Free,
    Occupied(String, Id),
    Incompatible,
    Network,
}
#[derive(Clone)]
struct Row {
    guid: Guid,
    label: String,
    state: State,
}

fn unavailable() -> Status {
    Status { text: t(msg!("No free compatible terminal on this device")).into(), error: true }
}

// The core owns eligibility. Add explanations only for terminals the core rejected.
fn rows(m: &super::Model, owner: Guid, route: Option<Id>, source: Option<&str>) -> Result<Option<Vec<Row>>, String> {
    let Some(free) = ports::free_terminals(m, owner, route, source)? else { return Ok(None) };
    let default = match m.elements.get(owner) {
        Some(Element::Component(c)) => ports::device_system(m, c).unwrap_or_default(),
        _ => return Ok(None),
    };
    let mut result = Vec::new();
    for (_, guid, e) in m.elements.with_guids() {
        let Element::ElectricalTerminal(port) = e else { continue };
        if port.device != owner {
            continue;
        }
        let system = if port.system.is_empty() { default } else { &port.system };
        let label = format!("{}   ·   {}", port.name, super::carriers::system(system));
        let state = if free.contains(&guid) {
            State::Free
        } else if let Some((&id, _)) = m
            .elements
            .iter()
            .find(|(_, e)| matches!(e,Element::Wire(w) if w.feeder.is_none() && w.connections.iter().any(|c|c.terminal==Some(guid))))
        {
            let head = super::route_head(m, m.guid(id));
            let cable = m.elements.id(head).unwrap_or(id);
            let mark = m
                .elements
                .values()
                .find_map(|e| match e {
                    Element::ElectricalLine(l) if l.segments.contains(&head) && !l.mark_prefix.is_empty() => Some(l.mark_prefix.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| format!("#{cable}"));
            State::Occupied(mark, cable)
        } else if bimcraft_core::low_voltage::sks::camera_ethernet(m, port)
            && let Some(line) = bimcraft_core::low_voltage::sks::camera_link(m, owner)
        {
            State::Occupied(format!("#{}", line.id), line.id)
        } else if port.network_port.is_some() {
            State::Network
        } else {
            State::Incompatible
        };
        result.push(Row { guid, label, state });
    }
    Ok(Some(result))
}

impl Row {
    fn show(&self, ui: &mut egui::Ui, inspect: Option<&mut Option<Id>>) -> bool {
        let interactive = inspect.is_some();
        let pal = crate::style::pal();
        let (color, status) = match &self.state {
            State::Free => (pal.context, t(msg!("Free port")).to_owned()),
            State::Occupied(mark, _) => (ui.visuals().warn_fg_color, format!("{} · {mark}", t(msg!("Occupied")))),
            State::Incompatible => (pal.error, t(msg!("Incompatible")).to_owned()),
            State::Network => (pal.muted, t(msg!("Network port")).to_owned()),
        };
        let mut clicked = false;
        ui.horizontal(|ui| {
            let (dot, _) = ui.allocate_exact_size(egui::vec2(10., 18.), egui::Sense::hover());
            ui.painter().circle_filled(dot.center(), 4., color);
            let width = ui.available_width() * 0.53;
            let size = [width, if interactive { 28. } else { 20. }];
            if interactive {
                clicked = ui
                    .add_enabled_ui(self.state == State::Free, |ui| ui.add_sized(size, egui::Button::new(&self.label).truncate()))
                    .inner
                    .on_hover_text(&self.label)
                    .clicked();
            } else {
                ui.add_sized(size, egui::Label::new(&self.label).truncate());
            }
            let text = egui::RichText::new(&status).color(color);
            if let (State::Occupied(_, id), Some(selected)) = (&self.state, inspect) {
                let active = *selected == Some(*id);
                if ui.add(egui::Button::selectable(active, text.underline()).truncate()).on_hover_text(&status).clicked() {
                    *selected = (!active).then_some(*id);
                }
            } else {
                ui.add(egui::Label::new(text).truncate()).on_hover_text(&status);
            }
        });
        clicked && self.state == State::Free
    }
}

fn anchor(area: egui::Rect, at: Pos2, count: usize, inspectable: bool) -> Pos2 {
    // Leave room for the cable and its two ends before the first click.
    let height = 105. + count.min(8) as f32 * 32. + if inspectable { 100. } else { 0. };
    let x = if at.x + WIDTH + 40. > area.right() { at.x - WIDTH - 32. } else { at.x + 16. };
    let y = (at.y + 12.).min(area.bottom() - height);
    egui::pos2(x.max(area.left()), y.max(area.top()))
}

pub(crate) fn hover(ctx: &Context, id: Id, at: Pos2) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("focus-hover-device"), (id, at)));
}

#[derive(Clone)]
struct Preview {
    model: std::sync::Weak<super::Model>,
    owner: Guid,
    route: Option<Id>,
    source: Option<String>,
    rows: std::sync::Arc<Vec<Row>>,
}
impl BimApp {
    fn port_preview(&self, ctx: &Context, id: Id, at: Pos2) {
        if self.tool == Tool::Modify
            && crate::style::dark_focus()
            && crate::lang::get() == crate::lang::Lang::Russian
            && (egui::Popup::is_any_open(ctx) || ctx.egui_wants_keyboard_input())
        {
            return;
        }
        let m = &self.session.model;
        let Some(Element::Component(c)) = m.elements.get(id) else { return };
        if !c.is_placed() {
            return;
        }
        let Some(level) = self.placement_level() else { return };
        let owner = m.guid(id);
        let route = self.port_route(level);
        let source = if matches!(self.tool, Tool::Run("wire", _)) { self.tee_source() } else { None };
        let key = egui::Id::new("focus-terminal-preview");
        let model = std::sync::Arc::downgrade(m);
        let list = if let Some(cache) = ctx.data(|d| d.get_temp::<Preview>(key))
            && cache.model.ptr_eq(&model)
            && cache.owner == owner
            && cache.route == route
            && cache.source.as_deref() == source
        {
            cache.rows
        } else {
            let list = std::sync::Arc::new(rows(m, owner, route, source).ok().flatten().unwrap_or_default());
            ctx.data_mut(|d| d.insert_temp(key, Preview { model, owner, route, source: source.map(str::to_owned), rows: list.clone() }));
            list
        };
        if list.is_empty() {
            return;
        }
        let area = self.plan_reading_area(ctx);
        let mut origin = anchor(area, at, list.len(), false);
        if area != self.view_rect && origin.x <= at.x && origin.x + WIDTH + 20. >= at.x && at.y - origin.y > -10. {
            origin.y = (at.y - 70. - 32. * list.len().min(8) as f32).max(area.top());
        }
        egui::Area::new(key.with("hint")).order(egui::Order::Tooltip).interactable(false).fixed_pos(origin).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(WIDTH);
                ui.strong(symbols::starter(m, &c.family).map_or(c.family.as_str(), |d| t(d.family)));
                for row in list.iter().take(8) {
                    row.show(ui, None);
                }
                if list.len() > 8 {
                    ui.weak(format!("+ {}", list.len() - 8));
                }
            });
        });
    }
}
