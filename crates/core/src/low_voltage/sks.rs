//! Numbered copper connections for structured cabling.

use crate::commands::{MAX_FILE, R, bad, count_opt, edit, element_id, flag, num, only, other, other_files, string, type_param};
use crate::engine::{Command, Files, Session};
use crate::family::{Category, Val};
use crate::model::{ElectricalLine, ElectricalTerminal, Element, Guid, Id, MAX_POINTS, Model, TOL};
use crate::view3d::P3;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::systems::System;

const CONNECT: &str = "sks_connect";
const NETWORK: &str = "sks_network";
const SYSTEM: &str = "СКС";
pub(crate) const PORT_COUNT: &str = "Network Ports";

pub(crate) const SKS_CONNECT: Command = edit(
    CONNECT,
    "Connect Data Ports",
    &[],
    "{from:{device:id|GUID,port?:number}, to:{device:id|GUID,port?:number}, route?:bool, height?:mm, type?:wire type} connects one numbered copper port on each device; the other device determines patch front or rear. Omitted port needs exactly one free choice. Repeat the exact pair with route to add physical cable to an existing connection",
    connect,
);
pub(crate) const SKS_NETWORK: Command = other_files(
    NETWORK,
    "Structured Cabling Diagram",
    "{path?: .pdf,cabinet?:id|GUID} read switch, patch-panel, camera and data-outlet connections, including the two faces of each patch channel; optionally export an A3 structural diagram",
    network,
    Files::Conditional,
);

const TRACE: &str = "sks_trace";

pub(crate) const SKS_TRACE: Command = other(
    TRACE,
    "Trace Structured Cabling",
    "{device:id|GUID,port?:number,side?:switch|front|rear|outlet} trace one exact copper port in both directions through the matching patch channel. Port is required on multiport devices. Side defaults to the device's normal face (front on patch panels). Returns ordered steps and physical wire IDs without changing the project",
    trace_command,
);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortSide {
    Switch,
    Front,
    Rear,
    Outlet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetworkPort {
    pub side: PortSide,
    pub number: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Endpoint {
    pub device: Id,
    pub port: usize,
    pub side: PortSide,
}

#[derive(Clone, Debug, Serialize)]
pub struct Device {
    pub id: Id,
    pub name: String,
    pub category: Category,
    pub ports: usize,
}

impl Device {
    pub fn default_side(&self) -> PortSide {
        match self.category {
            Category::PatchPanel => PortSide::Front,
            Category::NetworkSwitch => PortSide::Switch,
            _ => PortSide::Outlet,
        }
    }

    fn has_port(&self, end: Endpoint) -> bool {
        (1..=self.ports).contains(&end.port)
            && (end.side == self.default_side() || (self.category == Category::PatchPanel && end.side == PortSide::Rear))
    }
}

pub fn device(model: &Model, id: Id) -> Option<Device> {
    let Element::Component(component) = model.elements.get(id)? else { return None };
    if !component.is_placed() {
        return None;
    }
    let family = model.families.get(&component.family)?;
    match family.category {
        Category::NetworkSwitch | Category::PatchPanel | Category::DataOutlet | Category::Camera => {}
        _ => return None,
    };
    let ports = if family.category == Category::Camera {
        1
    } else if family.parameters.iter().any(|p| p.name == PORT_COUNT) {
        let values = family.values(&component.type_name, &component.params).ok()?;
        match values.get(PORT_COUNT)? {
            Val::Number(value) if value.fract() == 0.0 && (1.0..=96.0).contains(value) => *value as usize,
            _ => return None,
        }
    } else {
        match (family.category, component.family.as_str(), component.type_name.as_str()) {
            (Category::PatchPanel, "Patch Panel", "48 ports") => 48,
            (Category::PatchPanel, "Patch Panel", "24 ports") => 24,
            (Category::DataOutlet, _, _) => 2,
            _ => return None,
        }
    };
    let name = component
        .params
        .get("Mark")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .map_or_else(|| format!("{} {}", component.family, id), str::to_owned);
    Some(Device { id, name, category: family.category, ports })
}

pub fn compatible_sides(from: Category, to: Category) -> Option<[PortSide; 2]> {
    use Category::{Camera, DataOutlet, NetworkSwitch, PatchPanel};
    use PortSide::{Front, Outlet, Rear, Switch};
    Some(match (from, to) {
        (NetworkSwitch, PatchPanel) => [Switch, Front],
        (PatchPanel, NetworkSwitch) => [Front, Switch],
        (PatchPanel, DataOutlet | Camera) => [Rear, Outlet],
        (DataOutlet | Camera, PatchPanel) => [Outlet, Rear],
        (NetworkSwitch, NetworkSwitch) => [Switch, Switch],
        (NetworkSwitch, DataOutlet | Camera) => [Switch, Outlet],
        (DataOutlet | Camera, NetworkSwitch) => [Outlet, Switch],
        _ => return None,
    })
}

#[derive(Clone, Debug, Serialize)]
pub struct Link {
    pub id: Id,
    pub ends: [Endpoint; 2],
    pub routed: bool,
}

pub(crate) fn managed(line: &ElectricalLine) -> bool {
    line.profile == Some(System::Sks)
}

fn endpoint(model: &Model, guid: Guid) -> Option<Endpoint> {
    let Element::ElectricalTerminal(terminal) = model.elements.get(guid)? else { return None };
    let port = terminal.network_port?;
    Some(Endpoint { device: model.elements.id(terminal.device)?, port: port.number, side: port.side })
}

pub fn links(model: &Model) -> Vec<Link> {
    model
        .elements
        .iter()
        .filter_map(|(&id, element)| {
            let Element::ElectricalLine(line) = element else { return None };
            let [a, b] = *line.terminals.as_slice() else { return None };
            managed(line).then_some(())?;
            Some(Link { id, ends: [endpoint(model, a)?, endpoint(model, b)?], routed: !line.segments.is_empty() })
        })
        .collect()
}

/// The standard camera's manual Ethernet terminal and its numbered outlet represent one jack.
pub fn camera_ethernet(model: &Model, terminal: &ElectricalTerminal) -> bool {
    terminal.network_port.is_none()
        && terminal.name.eq_ignore_ascii_case("Ethernet")
        && terminal.purpose == "data"
        && System::named(&terminal.system) == Some(System::Sot)
        && matches!(model.elements.get(terminal.device), Some(Element::Component(c))
            if model.families.get(&c.family).is_some_and(|f| f.category == Category::Camera))
}

pub fn camera_link(model: &Model, owner: Guid) -> Option<Link> {
    let id = model.elements.id(owner)?;
    links(model).into_iter().find(|l| l.ends.iter().any(|e| e.device == id && e.side == PortSide::Outlet))
}

pub fn occupied(links: &[Link], device: Id, side: PortSide) -> BTreeSet<usize> {
    links.iter().flat_map(|link| link.ends).filter(|end| end.device == device && end.side == side).map(|end| end.port).collect()
}

fn connect(s: &mut Session, p: &Value) -> R {
    only(CONNECT, p, &["from", "to", "route", "height", "type"])?;
    let routing = flag(CONNECT, p, "route")?;
    let height = num(CONNECT, p, "height")?.unwrap_or(2400.0);
    let model = &s.model;
    let read = |arg: &Value| {
        only(CONNECT, arg, &["device", "port"])?;
        let id = element_id(CONNECT, model, &arg["device"])?;
        let info =
            device(model, id).ok_or_else(|| bad(CONNECT, format!("{id} is not a placed copper network device with a valid port count")))?;
        let number = if arg["port"].is_null() { None } else { Some(count_opt(CONNECT, arg, "port", 0)?) };
        if number.is_some_and(|number| !(1..=info.ports).contains(&number)) {
            return Err(bad(CONNECT, format!("port on device {id} must be between 1 and {}", info.ports)));
        }
        Ok((info, number))
    };
    let (a, number_a) = read(&p["from"])?;
    let (b, number_b) = read(&p["to"])?;
    if a.id == b.id {
        return Err(bad(CONNECT, "select two different devices"));
    }
    let [side_a, side_b] =
        compatible_sides(a.category, b.category).ok_or_else(|| bad(CONNECT, "these two devices have no compatible copper ports"))?;
    let links = links(model);
    let choose = |device: &Device, side, explicit| match explicit {
        Some(port) => Ok(Endpoint { device: device.id, port, side }),
        None => {
            let busy = occupied(&links, device.id, side);
            let free: Vec<_> = (1..=device.ports).filter(|port| !busy.contains(port)).take(2).collect();
            if let [port] = free.as_slice() {
                Ok(Endpoint { device: device.id, port: *port, side })
            } else {
                Err(bad(
                    CONNECT,
                    if free.is_empty() { format!("no free port on {}", device.name) } else { format!("choose a port on {}", device.name) },
                ))
            }
        }
    };
    let [a, b] = [choose(&a, side_a, number_a)?, choose(&b, side_b, number_b)?];
    let existing = links.iter().find(|link| link.ends == [a, b] || link.ends == [b, a]);
    let ends = existing.map_or([a, b], |link| link.ends);
    if let Some(link) = existing.filter(|link| !routing || link.routed) {
        return reply(model, link.id);
    }
    if existing.is_none() {
        for end in ends {
            let manual = end.side == PortSide::Outlet
                && model.elements.with_guids().any(|(_, guid, e)| {
                    matches!(e, Element::ElectricalTerminal(t) if t.device == model.guid(end.device) && camera_ethernet(model, t)
                    && super::ports::terminal_occupied(model, guid, None))
                });
            if manual || links.iter().any(|link| link.ends.contains(&end)) {
                return Err(bad(CONNECT, format!("port {} on device {} is already occupied", end.port, end.device)));
            }
        }
    }

    let points_params = if routing { Some(physical_path(&s.model, ends, height, p)?) } else { None };
    let id = if let Some(link) = existing {
        link.id
    } else {
        let terminals = ends.map(|end| ensure_terminal(s.model_mut(), end));
        let source = s.model.guid(ends[0].device);
        let target = s.model.guid(ends[1].device);
        s.model_mut().insert(Element::ElectricalLine(ElectricalLine {
            automatic: false,
            source,
            devices: vec![target],
            diagram_color: None,
            ugo_color: None,
            ring_to: None,
            terminals: terminals.to_vec(),
            segments: Vec::new(),
            system: SYSTEM.into(),
            profile: Some(System::Sks),
            branches: Vec::new(),
            isolators: Vec::new(),
            mark_prefix: String::new(),
            locked_marks: Vec::new(),
            addressing: None,
        }))
    };

    if let Some((points, locals, level, ty)) = points_params {
        let Some(Element::ElectricalLine(line)) = s.model.elements.get(id) else { return Err(bad(CONNECT, "missing copper link")) };
        let [from, to] = *line.terminals.as_slice() else { return Err(bad(CONNECT, "missing cable terminals")) };
        let params = json!({"level":level,"type":ty,"system":SYSTEM,
            "start_connection":{"device":line.source,"point":locals[0],"terminal":from},
            "end_connection":{"device":line.devices.first(),"point":locals[1],"terminal":to}});
        let result = super::device_path::make_wire_path(s, &params, &points)?;
        let ids = result["ids"].as_array().ok_or_else(|| bad(CONNECT, "no physical segments"))?;
        let segments: Vec<_> = ids.iter().filter_map(Value::as_u64).map(|wire| s.model.guid(wire)).collect();
        let Some(Element::ElectricalLine(line)) = s.model_mut().elements.get_mut(id) else {
            return Err(bad(CONNECT, "missing copper link"));
        };
        line.segments = segments;
    }
    reply(&s.model, id)
}

fn ensure_terminal(model: &mut Model, end: Endpoint) -> Guid {
    let device = model.guid(end.device);
    let port = NetworkPort { side: end.side, number: end.port };
    let existing = model.elements.with_guids().find_map(|(_, guid, e)| {
        matches!(e,Element::ElectricalTerminal(t) if t.device==device && t.network_port==Some(port)).then_some(guid)
    });
    if let Some(guid) = existing {
        return guid;
    }
    let name = match end.side {
        PortSide::Front => format!("{:02} front", end.port),
        PortSide::Rear => format!("{:02} rear", end.port),
        _ => format!("{:02}", end.port),
    };
    let id = model.insert(Element::ElectricalTerminal(ElectricalTerminal {
        device,
        name,
        purpose: String::new(),
        address: String::new(),
        load_ma: None,
        limit_ma: None,
        standby_ma: None,
        fire_ma: None,
        output: None,
        system: String::new(),
        network_port: Some(port),
    }));
    model.guid(id)
}

fn reply(model: &Model, id: Id) -> R {
    let Some(Element::ElectricalLine(line)) = model.elements.get(id) else { return Err(bad(CONNECT, "missing copper link")) };
    Ok(
        json!({"id":id,"terminals":line.terminals,"segments":line.segments.iter().filter_map(|guid|model.elements.id(*guid)).collect::<Vec<_>>() }),
    )
}

type PhysicalPath = (Vec<P3>, [P3; 2], Guid, String);

fn physical_path(model: &Model, ends: [Endpoint; 2], height: f64, p: &Value) -> Result<PhysicalPath, String> {
    use super::device_path::End;
    let placed = |endpoint: Endpoint| {
        let Some(Element::Component(device)) = model.elements.get(endpoint.device) else { return Err(bad(CONNECT, "missing device")) };
        let [lo, hi] = crate::component_geometry::local_envelope(model, device)
            .or_else(|| {
                // Families whose solids contain cutouts may need their evaluated geometry.
                let pieces = model.component_local_pieces(device);
                pieces.iter().flat_map(|piece| piece.tris.iter().flatten()).fold(None, |bounds, &[x, y, z]| {
                    let point = [x, if device.mirrored { -y } else { y }, z];
                    let [lo, hi] = bounds.unwrap_or([point; 2]);
                    Some([std::array::from_fn(|i| lo[i].min(point[i])), std::array::from_fn(|i| hi[i].max(point[i]))])
                })
            })
            .ok_or_else(|| bad(CONNECT, "device has no cable mounting geometry"))?;
        let local = [f64::midpoint(lo[0], hi[0]), if endpoint.side == PortSide::Rear { hi[1] } else { lo[1] }, f64::midpoint(lo[2], hi[2])];
        Ok(End { guid: model.guid(endpoint.device), device, local })
    };
    let [a, b] = [placed(ends[0])?, placed(ends[1])?];
    if let Some(path) = super::rack::organizer::path(model, ends) {
        return Ok((path.points, path.locals, a.device.level, type_param(CONNECT, p, model, "wire")?));
    }
    let level = a.device.level;
    if level != b.device.level {
        return Err(bad(CONNECT, "make the logical connection first when the devices are on different floors"));
    }
    let locals = [a.local, b.local];
    let ty = type_param(CONNECT, p, model, "wire")?;
    let patch_cord = !ends.iter().any(|end| matches!(end.side, PortSide::Outlet | PortSide::Rear));
    let points = if patch_cord {
        let start = model.fixed_wire_contact(a.device, a.local);
        let end = model.fixed_wire_contact(b.device, b.local);
        let mut points = vec![start, [end[0], start[1], start[2]], [end[0], end[1], start[2]], end];
        points.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2]) <= TOL);
        if points.len() < 2 {
            return Err(bad(CONNECT, "equipment connection points coincide"));
        }
        points
    } else {
        super::device_path::plan(model, level, &[a, b], height, SYSTEM, &ty)?
    };
    Ok((points, locals, level, ty))
}

/// Extra objects owned by a port link when a device, port, logical link or
/// physical run is deleted. The peer port stays available for reconnection.
pub(crate) fn expand_deletion(model: &Model, ids: &mut Vec<Id>) {
    let selected: BTreeSet<_> = ids.iter().map(|&id| model.guid(id)).collect();
    if !selected.iter().any(|&guid| {
        matches!(
            model.elements.get(guid),
            Some(Element::Component(_) | Element::ElectricalTerminal(_) | Element::ElectricalLine(_) | Element::Wire(_))
        )
    }) {
        return;
    }
    let mut extras = BTreeSet::new();
    for (&id, e) in model.elements.iter() {
        let Element::ElectricalLine(line) = e else { continue };
        if !managed(line) {
            continue;
        }
        let drop_link = selected.contains(&model.guid(id))
            || line.members().any(|g| selected.contains(&g))
            || line.terminals.iter().any(|g| selected.contains(g));
        if drop_link {
            extras.insert(id);
        }
        if drop_link || line.segments.iter().any(|g| selected.contains(g)) {
            extras.extend(line.segments.iter().filter_map(|g| model.elements.id(*g)));
        }
    }
    ids.extend(extras.into_iter().filter(|&id| !selected.contains(&model.guid(id))));
}

pub(super) fn check(model: &Model) -> Result<(), String> {
    let mut declared = BTreeSet::new();
    let mut taken = BTreeSet::new();
    let mut expected = BTreeMap::new();
    for (&id, element) in model.elements.iter() {
        match element {
            Element::ElectricalTerminal(terminal) => {
                if let Some(port) = terminal.network_port {
                    let device = model.elements.id(terminal.device).and_then(|id| device(model, id));
                    let valid = device.is_some_and(|device| {
                        let on_category = matches!(
                            (device.category, port.side),
                            (Category::NetworkSwitch, PortSide::Switch)
                                | (Category::PatchPanel, PortSide::Front | PortSide::Rear)
                                | (Category::DataOutlet | Category::Camera, PortSide::Outlet)
                        );
                        on_category && (1..=device.ports).contains(&port.number)
                    });
                    if !valid || !declared.insert((terminal.device, port)) {
                        return Err(format!("Network terminal {id} is outside its device's available ports or duplicated"));
                    }
                }
            }
            Element::ElectricalLine(line) => {
                if managed(line) {
                    check_link(model, line, &mut taken, &mut expected)?;
                } else if line.terminals.iter().any(|t| endpoint(model, *t).is_some()) {
                    return Err(format!("Electrical line {id}: use Connect Ports for numbered data terminals"));
                }
            }
            _ => {}
        }
    }
    if declared.is_empty() {
        return Ok(());
    }
    let mut actual = BTreeSet::new();
    for (_, wire_guid, element) in model.elements.with_guids() {
        let Element::Wire(wire) = element else { continue };
        for connection in &wire.connections {
            let Some(port) = connection.terminal.filter(|&g| endpoint(model, g).is_some()) else { continue };
            if expected.get(&wire_guid).is_none_or(|ports| !ports.contains(&port)) || !actual.insert(port) {
                return Err("Numbered data ports can be attached only to their own cable and once per face".into());
            }
        }
    }
    if expected.values().flatten().any(|port| !actual.contains(port)) {
        return Err("A routed data link must attach both numbered ports".into());
    }
    Ok(())
}

fn check_link(
    model: &Model,
    line: &ElectricalLine,
    taken: &mut BTreeSet<Guid>,
    expected: &mut BTreeMap<Guid, [Guid; 2]>,
) -> Result<(), String> {
    let [from, to] = *line.terminals.as_slice() else { return Err("A numbered data link needs two terminal faces".into()) };
    let (Some(a), Some(b)) = (endpoint(model, from), endpoint(model, to)) else {
        return Err("Data link terminals must be numbered copper ports".into());
    };
    let sides = device(model, a.device).zip(device(model, b.device)).and_then(|(a, b)| compatible_sides(a.category, b.category));
    if a.device == b.device
        || line.system != SYSTEM
        || line.source != model.guid(a.device)
        || line.devices.as_slice() != [model.guid(b.device)]
        || !line.branches.is_empty()
        || !line.isolators.is_empty()
        || sides != Some([a.side, b.side])
        || !taken.insert(from)
        || !taken.insert(to)
    {
        return Err("A data link must connect two compatible and individually available ports".into());
    }
    for &segment in &line.segments {
        if expected.insert(segment, [from, to]).is_some() {
            return Err("A data cable cannot belong to two connections".into());
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Row {
    pub switch: Option<Endpoint>,
    pub patch: Option<Endpoint>,
    pub outlet: Option<Endpoint>,
    pub front_line: Option<Id>,
    pub rear_line: Option<Id>,
    pub front_routed: bool,
    pub rear_routed: bool,
}

pub fn rows(links: &[Link]) -> Vec<Row> {
    let mut channels = BTreeMap::<(Id, usize), Row>::new();
    let mut direct = Vec::new();
    for link in links {
        let [a, b] = link.ends;
        if let Some((patch, peer)) = [(a, b), (b, a)].into_iter().find(|(end, _)| matches!(end.side, PortSide::Front | PortSide::Rear)) {
            let row = channels.entry((patch.device, patch.port)).or_default();
            row.patch = Some(Endpoint { side: PortSide::Front, ..patch });
            if patch.side == PortSide::Front {
                row.switch = Some(peer);
                row.front_line = Some(link.id);
                row.front_routed = link.routed;
            } else {
                row.outlet = Some(peer);
                row.rear_line = Some(link.id);
                row.rear_routed = link.routed;
            }
        } else {
            let (source, target) = if a.side == PortSide::Switch { (a, b) } else { (b, a) };
            direct.push(Row {
                switch: Some(source),
                outlet: Some(target),
                front_line: Some(link.id),
                front_routed: link.routed,
                ..Row::default()
            });
        }
    }
    channels.into_values().chain(direct).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceIssue {
    FreePort,
    MissingFront,
    MissingRear,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum TraceStep {
    Cable { from: Endpoint, to: Endpoint, line: Id, routed: bool, segments: Vec<Id> },
    Patch { from: Endpoint, to: Endpoint },
}

impl TraceStep {
    pub fn ends(&self) -> [Endpoint; 2] {
        match self {
            Self::Cable { from, to, .. } | Self::Patch { from, to } => [*from, *to],
        }
    }

    fn reverse(&mut self) {
        match self {
            Self::Cable { from, to, .. } | Self::Patch { from, to } => std::mem::swap(from, to),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Trace {
    pub start: Endpoint,
    pub steps: Vec<TraceStep>,
    pub issue: Option<TraceIssue>,
}

impl Trace {
    pub fn has_port(&self, end: Endpoint) -> bool {
        self.start == end || self.steps.iter().any(|step| step.ends().contains(&end))
    }

    pub fn has_line(&self, id: Id) -> bool {
        self.steps.iter().any(|step| matches!(step, TraceStep::Cable { line, .. } if *line == id))
    }

    pub fn segments(&self) -> impl Iterator<Item = Id> + '_ {
        self.steps
            .iter()
            .flat_map(|step| match step {
                TraceStep::Cable { segments, .. } => segments.as_slice(),
                TraceStep::Patch { .. } => &[],
            })
            .copied()
    }
}

pub fn trace(model: &Model, links: &[Link], start: Endpoint) -> Option<Trace> {
    device(model, start.device)?.has_port(start).then_some(())?;
    let mut trace = Trace { start, steps: Vec::new(), issue: None };
    let attached = |end| {
        links.iter().find_map(|l| {
            let [a, b] = l.ends;
            if a == end {
                Some((l, b))
            } else if b == end {
                Some((l, a))
            } else {
                None
            }
        })
    };
    let cable = |from, to, link: &Link| {
        let segments = match model.elements.get(link.id) {
            Some(Element::ElectricalLine(line)) => line.segments.iter().filter_map(|g| model.elements.id(*g)).collect(),
            _ => Vec::new(),
        };
        TraceStep::Cable { from, to, line: link.id, routed: link.routed, segments }
    };

    let first = attached(start);
    let patch = if matches!(start.side, PortSide::Front | PortSide::Rear) {
        Some(start)
    } else {
        first.map(|(_, peer)| peer).filter(|end| matches!(end.side, PortSide::Front | PortSide::Rear))
    };
    if let Some(patch) = patch {
        let front = Endpoint { side: PortSide::Front, ..patch };
        let rear = Endpoint { side: PortSide::Rear, ..patch };
        let front_link = attached(front);
        let rear_link = attached(rear);
        if front_link.is_none() && rear_link.is_none() {
            trace.issue = Some(TraceIssue::FreePort);
            return Some(trace);
        }
        if let Some((link, switch)) = front_link {
            trace.steps.push(cable(switch, front, link));
        } else {
            trace.issue = Some(TraceIssue::MissingFront);
        }
        trace.steps.push(TraceStep::Patch { from: front, to: rear });
        if let Some((link, outlet)) = rear_link {
            trace.steps.push(cable(rear, outlet, link));
        } else {
            trace.issue = Some(TraceIssue::MissingRear);
        }
        if matches!(start.side, PortSide::Rear | PortSide::Outlet) {
            trace.steps.reverse();
            trace.steps.iter_mut().for_each(TraceStep::reverse);
        }
    } else if let Some((link, peer)) = first {
        trace.steps.push(cable(start, peer, link));
    } else {
        trace.issue = Some(TraceIssue::FreePort);
    }
    Some(trace)
}

fn trace_command(s: &mut Session, p: &Value) -> R {
    only(TRACE, p, &["device", "port", "side"])?;
    let model = &s.model;
    let id = element_id(TRACE, model, &p["device"])?;
    let device = device(model, id).ok_or_else(|| bad(TRACE, "select a placed copper network device"))?;
    let port = count_opt(TRACE, p, "port", usize::from(device.ports == 1))?;
    let side = match string(TRACE, p, "side")?.as_deref() {
        None => device.default_side(),
        Some("switch") => PortSide::Switch,
        Some("front") => PortSide::Front,
        Some("rear") => PortSide::Rear,
        Some("outlet") => PortSide::Outlet,
        Some(_) => return Err(bad(TRACE, "side must be switch, front, rear, or outlet")),
    };
    let start = Endpoint { device: id, port, side };
    if !device.has_port(start) {
        return Err(bad(TRACE, format!("choose a port from 1 to {} and a face of device {id}", device.ports)));
    }
    Ok(json!(trace(model, &links(model), start)))
}

const LENGTH: &str = "patch_cord_length";
pub(crate) const CORD_LENGTH: Command = edit(
    LENGTH,
    "Patch cord length",
    &[],
    "{panel:id|GUID,length_mm:1..100000} default patch cord length for one panel (1000 mm)",
    set_length,
);
fn set_length(s: &mut Session, p: &Value) -> R {
    only(LENGTH, p, &["panel", "length_mm"])?;
    let id = element_id(LENGTH, &s.model, &p["panel"])?;
    let length = p["length_mm"].as_u64().filter(|n| (1..=100000).contains(n)).ok_or("Invalid patch cord length")? as u32;
    if device(&s.model, id).is_none_or(|d| d.category != Category::PatchPanel) {
        return Err("Select a patch panel".into());
    }
    let Some(Element::Component(c)) = s.model_mut().elements.get_mut(id) else { return Err("Missing panel".into()) };
    c.patch_cord_mm = (length != 1000).then_some(length);
    Ok(json!({"panel":id,"length_mm":length}))
}

#[derive(Debug, Serialize)]
pub struct Cord {
    pub panel: Id,
    pub port: usize,
    pub connected: bool,
    pub length_mm: u32,
    pub routed_mm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub organizer: Option<Id>,
}
/// Each numbered channel consumes one cord, even when both faces are occupied.
pub fn cords(m: &Model, links: &[Link]) -> Vec<Cord> {
    let mut channels = BTreeMap::new();
    let mut feeders = BTreeMap::new();
    for e in m.elements.values() {
        if let Element::Wire(run) = e
            && let Some(f) = &run.feeder
            && let Some(g) = m.run_geom(e)
        {
            *feeders.entry(f.wire).or_insert(0.) += g.length();
        }
    }
    for link in links {
        for end in link.ends {
            if !matches!(end.side, PortSide::Front | PortSide::Rear) {
                continue;
            }
            let Some(Element::Component(c)) = m.elements.get(end.device) else { continue };
            let cord = channels.entry((end.device, end.port)).or_insert_with(|| Cord {
                panel: end.device,
                port: end.port,
                connected: false,
                length_mm: c.patch_cord_mm.unwrap_or(1000),
                routed_mm: None,
                organizer: None,
            });
            if end.side != PortSide::Front {
                continue;
            }
            cord.connected = true;
            cord.organizer = super::rack::organizer::guide(m, link).map(|v| v.0);
            if link.routed
                && let Some(Element::ElectricalLine(line)) = m.elements.get(link.id)
            {
                let length = line
                    .segments
                    .iter()
                    .filter_map(|g| m.run_geom(m.elements.get(*g)?).map(|r| r.length() + feeders.get(g).copied().unwrap_or(0.)))
                    .sum::<f64>();
                cord.routed_mm = Some((length * 1000.).round() / 1000.);
                if length > f64::from(cord.length_mm) + 1e-6 {
                    cord.length_mm = [500, 1000, 1500, 2000, 3000, 5000, 7500, 10000, 15000, 20000, 25000, 30000]
                        .into_iter()
                        .find(|n| f64::from(*n) + 1e-6 >= length)
                        .unwrap_or_else(|| length.ceil() as u32);
                }
            }
        }
    }
    channels.into_values().collect()
}

fn network(s: &mut Session, p: &Value) -> R {
    only(NETWORK, p, &["path", "cabinet"])?;
    let model = &s.model;
    let mut links = links(model);
    let mut faces = Vec::new();
    if let Some(cabinet) = p.get("cabinet") {
        let id = element_id(NETWORK, model, cabinet)?;
        let host = super::rack::component(model, id)?;
        if super::rack::grid(model, host).is_none_or(|g| g.kind != super::rack::Kind::Rack) {
            return Err("Select a 19-inch rack".into());
        }
        let mut devices = BTreeSet::new();
        for (device, _, _, slot, _) in super::rack::members(model, model.guid(id)) {
            let Some(f) = super::rack::front::panel(model, device) else { continue };
            devices.insert(device);
            faces.push(json!({"device":device,"slot":slot,"side":f.side,"ports":f.ports,"busy":occupied(&links,device,f.side),"rear":occupied(&links,device,PortSide::Rear)}));
        }
        links.retain(|l| l.ends.iter().any(|e| devices.contains(&e.device)));
    }
    if links.len() > MAX_POINTS {
        return Err(bad(NETWORK, "too many connections for a single report"));
    }
    let rows = rows(&links);
    if let Some(path) = string(NETWORK, p, "path")? {
        if !path.to_ascii_lowercase().ends_with(".pdf") {
            return Err(bad(NETWORK, "path must end in .pdf"));
        }
        let bytes = super::sks_sheet::pdf(model, &rows)?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(bad(NETWORK, "PDF exceeds the file size limit"));
        }
        crate::autosave::atomic_write_bytes(Path::new(&path), &bytes).map_err(|e| bad(NETWORK, e))?;
    }
    let mut out = json!({"links":links,"rows":rows,"patch_cords":cords(model,&links)});
    if p.get("cabinet").is_some() {
        out["faces"] = json!(faces);
    }
    Ok(out)
}
