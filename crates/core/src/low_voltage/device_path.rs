//! Real cable paths between equipment, using the building's local wall directions.

mod network;
use crate::commands::{R, bad, edit, element_id, level_param, num, only, string, type_param};
use crate::engine::{Command, Session};
use crate::family::Category;
use crate::geom::{P2, Region, contains, dist_to_segment, grow, ring_edges};
use crate::model::{Component, Element, Guid, Id, MAX_COORD, MAX_POINTS, Model, RoomArea, TOL};
use crate::rooms::Rooms;
use crate::view3d::P3;
use network::Path;
use serde_json::{Value, json};
use std::collections::BTreeSet;

const COMMAND: &str = "wire_devices";

pub(crate) const WIRE_DEVICES: Command = edit(
    COMMAND,
    "Wire Between Devices",
    &[],
    "{from: id|GUID, to: id|GUID, from_point?: local [x,y,z], to_point?: local [x,y,z], from_terminal?: id|GUID, to_terminal?: id|GUID, avoid_obstacles?: bool (free automatic route, reuse active passages), request_passages?: bool (allow pending opening requests without cutting), passage_album?: string (default АР), via_carrier?: id|GUID (one horizontal span) or auto (minimise uncovered leads) or shortest (minimise total distance via connected carriers), level?, height?: mm above level (2400), type?, system?} or {devices:[id|GUID,:], connection_points?:[[x,y,z],:], height?, type?, system?, profile?:sps|soue_light|soue_sound|soue_voice|sot|skud|ots|mgn} on one level. Optional dynamic:true slides cable contacts along the housing. Routes consecutive pairs in order along ceiling and wall directions. Each pair gets its own route. A profile creates a classified electrical line containing the routes and returns its ID as line",
    wire_devices,
);

#[derive(Clone)]
pub(super) struct End<'a> {
    pub guid: Guid,
    pub device: &'a Component,
    pub local: P3,
}

impl End<'_> {
    fn world(&self, model: &Model) -> P3 {
        model.fixed_wire_contact(self.device, self.local)
    }

    fn category(&self, model: &Model) -> Category {
        model.families.get(&self.device.family).map_or(Category::Generic, |family| family.category)
    }

    fn on_ceiling(&self, model: &Model) -> bool {
        self.device.mount.as_ref().map_or_else(
            || matches!(self.category(model), Category::SmokeDetector | Category::HeatDetector),
            |mount| matches!(model.elements.get(mount.host), Some(Element::Ceiling(_) | Element::Floor(_))) && mount.face == "bottom",
        )
    }
}

#[derive(Clone)]
struct Request<'a> {
    ends: [End<'a>; 2],
    level: Guid,
    height: f64,
    system: String,
    type_name: String,
    via: Option<Id>,
    auto: bool,
    shortest: bool,
    avoid: bool,
    album: Option<String>,
    dynamic: bool,
    closed: BTreeSet<Id>,
    terminals: [Option<Guid>; 2],
}

impl<'a> Request<'a> {
    fn read(model: &'a Model, p: &Value) -> Result<Self, String> {
        only(
            COMMAND,
            p,
            &[
                "from",
                "to",
                "from_point",
                "to_point",
                "level",
                "height",
                "system",
                "type",
                "dynamic",
                "from_terminal",
                "to_terminal",
                "via_carrier",
                "avoid_obstacles",
                "request_passages",
                "passage_album",
            ],
        )?;
        let end = |key| {
            let id = element_id(COMMAND, model, &p[key])?;
            let Some(Element::Component(device)) = model.elements.get(id).filter(|e| matches!(e, Element::Component(c) if c.is_placed()))
            else {
                return Err(bad(COMMAND, format!("select placed equipment for {key}")));
            };
            let point = format!("{key}_point");
            let local = if let Some(value) = p.get(&point) {
                serde_json::from_value::<P3>(value.clone())
                    .ok()
                    .filter(|coords| coords.iter().all(|v| v.is_finite() && v.abs() <= MAX_COORD))
                    .ok_or_else(|| bad(COMMAND, format!("{point} must be a bounded local [x,y,z] in mm")))?
            } else {
                [0.0; 3]
            };
            Ok(End { guid: model.guid(id), device, local })
        };
        let ends = [end("from")?, end("to")?];
        if ends[0].guid == ends[1].guid {
            return Err(bad(COMMAND, "select a different device for the other end"));
        }
        let level = if p["level"].is_null() { ends[0].device.level } else { level_param(COMMAND, model, p, "level")? };
        let height = num(COMMAND, p, "height")?.unwrap_or(2400.0);
        let mut system = string(COMMAND, p, "system")?.filter(|s| !s.is_empty());
        let mut terminals = [None; 2];
        for (index, key) in ["from_terminal", "to_terminal"].into_iter().enumerate() {
            let Some(value) = p.get(key) else { continue };
            let id = element_id(COMMAND, model, value)?;
            let Some(Element::ElectricalTerminal(port)) = model.elements.get(id) else {
                return Err(bad(COMMAND, "select an electrical terminal"));
            };
            if port.device != ends[index].guid {
                return Err(bad(COMMAND, "terminal belongs to another device"));
            }
            terminals[index] = Some(model.guid(id));
            if !port.system.is_empty() {
                system.get_or_insert_with(|| port.system.clone());
            }
        }
        let system = system.unwrap_or_else(|| system_between(model, ends[0].guid, ends[1].guid));
        let type_name = type_param(COMMAND, p, model, "wire")?;
        let shortest = p["via_carrier"] == "shortest";
        let auto = shortest || p["via_carrier"] == "auto";
        let via = p.get("via_carrier").filter(|_| !auto).map(|v| element_id(COMMAND, model, v)).transpose()?;
        let dynamic = crate::commands::flag(COMMAND, p, "dynamic")?;
        let album = if crate::commands::flag(COMMAND, p, "request_passages")? {
            let name = string(COMMAND, p, "passage_album")?.unwrap_or_else(|| "АР".to_owned());
            let name = name.trim();
            if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
                return Err(bad(COMMAND, "Укажите раздел для заданий на проходки."));
            }
            Some(name.to_owned())
        } else {
            if p.get("passage_album").is_some() {
                return Err(bad(COMMAND, "passage_album requires request_passages"));
            }
            None
        };
        let avoid = crate::commands::flag(COMMAND, p, "avoid_obstacles")? || auto || album.is_some();
        Ok(Self { ends, level, height, system, type_name, via, auto, shortest, terminals, avoid, album, dynamic, closed: BTreeSet::new() })
    }

    // A wall-mounted family's insertion point can lie on the wall axis. Shift only
    // the editable landing. The resolved contact and feeder still undergo solid checks.
    fn landings(&self, m: &Model) -> [P3; 2] {
        let contacts = self.ends.each_ref().map(|e| e.world(m));
        if !self.dynamic {
            return contacts;
        }
        let margin = wire_radius(m, &self.type_name) + 2. * TOL;
        std::array::from_fn(|i| {
            let pt = contacts[i];
            let a = xy(pt);
            let target = xy(contacts[1 - i]);
            let mut candidates = Vec::new();
            let mut faces = Vec::new();
            for e in m.elements.values() {
                let Element::Wall(w) = e else { continue };
                if w.level != self.ends[i].device.level || w.arc.abs() > 1e-9 || w.start.dist(w.end) <= TOL {
                    continue;
                }
                let axis = (w.end - w.start).unit();
                let n = axis.perp();
                let along = (a - w.start).dot(axis);
                let d = (a - w.start).dot(n);
                let (left, right) = crate::walls::faces(m, w);
                if !(0.0..=w.start.dist(w.end)).contains(&along) || d > left + margin || d < right - margin {
                    continue;
                }
                let z = m.elevation(w.level) + self.height;
                if z < m.base_z(w) || z > m.top_z(w) {
                    continue;
                }
                faces.push((n, right - margin - d, left + margin - d));
                for offset in [left + margin + TOL, right - margin - TOL] {
                    candidates.push(a + n * (offset - d));
                }
            }
            let best = candidates
                .into_iter()
                .filter(|q| {
                    faces.iter().all(|&(n, lo, hi)| {
                        let dist = (*q - a).dot(n);
                        dist <= lo || dist >= hi
                    })
                })
                .min_by(|u, v| u.dist(a).total_cmp(&v.dist(a)).then_with(|| u.dist(target).total_cmp(&v.dist(target))));
            at(best.unwrap_or(a), pt[2])
        })
    }

    fn grid(&self, m: &Model) -> super::orthogonal::CableGrid {
        let margin = wire_radius(m, &self.type_name) + 2. * TOL;
        super::orthogonal::CableGrid::new(m, &self.system, margin, &self.closed, self.album.is_some())
    }

    fn path(&self, model: &Model, blocked: &BTreeSet<Id>) -> Result<Path, String> {
        // Pick the reference wall and break graph ties in a stable direction, keeping the caller's terminal order.
        let [a, b] = self.ends.each_ref().map(|e| e.world(model));
        if (self.avoid || self.terminals.iter().all(Option::is_some)) && a > b {
            let mut ordered = self.clone();
            ordered.ends.reverse();
            let mut path = ordered.ordered_path(model, blocked)?;
            path.points.reverse();
            path.spans.reverse();
            for (i, _) in &mut path.spans {
                *i = path.points.len() - 2 - *i;
            }
            return Ok(path);
        }
        self.ordered_path(model, blocked)
    }

    fn ordered_path(&self, model: &Model, blocked: &BTreeSet<Id>) -> Result<Path, String> {
        if self.auto {
            return self.network(model, blocked);
        }
        if let Some(id) = self.via {
            let (points, index) = self
                .span(model, id)
                .ok_or_else(|| bad(COMMAND, "select a compatible horizontal carrier between the devices on their level"))?;
            return Ok(Path { points, spans: vec![(index, id)] });
        }
        let planned = plan(model, self.level, &self.ends, self.height, &self.system, &self.type_name);
        let points = if self.avoid {
            let z = model.elevation(self.level) + self.height;
            let [a, b] = self.landings(model).map(|p| at(xy(p), z));
            if xy(a).dist(xy(b)) <= TOL {
                planned?
            } else {
                let grid = self.grid(model);
                let direct = [a, [b[0], a[1], z], b];
                let mut fallback = direct.to_vec();
                fallback.dedup_by(|p, q| xy(*p).dist(xy(*q)) <= TOL);
                match planned {
                    Ok(path) if self.closed.is_empty() && self.album.is_none() => {
                        if path.iter().all(|p| (p[2] - path[0][2]).abs() <= TOL) {
                            grid.detour(&path).or_else(|_| grid.detour(&fallback))?
                        } else {
                            path
                        }
                    }
                    _ => grid.detour(&fallback)?,
                }
            }
        } else {
            planned?
        };
        Ok(Path { points, spans: vec![] })
    }

    // Keep the entry and exit vertices even for collinear approaches: only this subspan belongs to the tray.
    fn span(&self, m: &Model, id: Id) -> Option<(Vec<P3>, usize)> {
        let element = m.elements.get(id)?;
        let Element::CableCarrier(host) = element else { return None };
        if host.level != self.level
            || !host.compartments.is_empty()
            || self.ends.iter().any(|e| e.device.level != self.level)
            || (!host.system.is_empty() && super::lines::system_key(&host.system) != super::lines::system_key(&self.system))
        {
            return None;
        }
        let g = m.run_geom(element)?;
        let axis = [xy(g.a), xy(g.b)];
        if (g.a[2] - g.b[2]).abs() > TOL || axis[0].dist(axis[1]) <= TOL {
            return None;
        }
        let [a, b] = self.ends.each_ref().map(|e| xy(e.world(m)));
        let [u, v] = [a, b].map(|q| projection(axis, q));
        if u.dist(v) <= TOL {
            return None;
        }
        let along = (axis[1] - axis[0]).unit();
        let mut path = orthogonal(a, u, along, None).ok()?;
        path.dedup_by(|a, b| a.dist(*b) <= TOL);
        let index = path.len() - 1;
        path.extend(orthogonal(v, b, P2(-along.1, along.0), None).ok()?);
        path.dedup_by(|a, b| a.dist(*b) <= TOL);
        Some((path.into_iter().map(|q| at(q, g.a[2])).collect(), index))
    }
}

/// Geometric candidates in order of shortest uncovered approaches. Final eligibility requires the wire command.
pub fn device_carriers(m: &Model, p: &Value) -> Result<Vec<Id>, String> {
    let request = Request::read(m, p)?;
    let mut candidates: Vec<_> = m
        .elements
        .iter()
        .filter_map(|(&id, e)| {
            if !matches!(e, Element::CableCarrier(_)) {
                return None;
            }
            let (path, i) = request.span(m, id)?;
            let outside = path.windows(2).enumerate().filter(|(k, _)| *k != i).map(|(_, w)| xy(w[0]).dist(xy(w[1]))).sum::<f64>()
                + request.ends.iter().map(|e| (e.world(m)[2] - path[0][2]).abs()).sum::<f64>();
            Some((id, outside))
        })
        .collect();
    candidates.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    Ok(candidates.into_iter().map(|(id, _)| id).collect())
}

fn system_between(model: &Model, a: Guid, b: Guid) -> String {
    let mut systems = model.elements.values().filter_map(|element| {
        let Element::ElectricalLine(line) = element else { return None };
        let paired = |root, devices: &[Guid]| {
            std::iter::once(root).chain(devices.iter().copied()).zip(devices.iter().copied()).any(|edge| edge == (a, b) || edge == (b, a))
        };
        (paired(line.source, &line.devices) || line.branches.iter().any(|branch| paired(branch.from, &branch.devices)))
            .then(|| super::network_reports::network_name(line))
            .filter(|name| !name.is_empty())
    });
    let system = systems.next().unwrap_or_default();
    if systems.all(|next| next == system) { system.into() } else { String::new() }
}

pub fn preview_device_wire(model: &Model, p: &Value) -> Result<Vec<P3>, String> {
    if p["request_passages"] == true || p["avoid_obstacles"] == true || matches!(p["via_carrier"].as_str(), Some("auto" | "shortest")) {
        let mut trial = Session::new();
        trial.model = std::sync::Arc::new(model.clone());
        let result = trial.execute(COMMAND, p)?;
        return serde_json::from_value(result["points"].clone()).map_err(|e| bad(COMMAND, e.to_string()));
    }
    Request::read(model, p)?.path(model, &BTreeSet::new()).map(|path| path.points)
}

fn wire_devices(s: &mut Session, p: &Value) -> R {
    if p.get("devices").is_some() {
        return wire_device_chain(s, p);
    }
    wire_device_pair(s, p)
}

fn wire_device_chain(s: &mut Session, p: &Value) -> R {
    use super::systems::{self, System};
    only(COMMAND, p, &["devices", "connection_points", "height", "system", "type", "profile", "dynamic"])?;
    let profile = systems::param(&p["profile"]).map_err(|e| bad(COMMAND, e))?;
    if profile == Some(System::Sks) {
        return Err(bad(COMMAND, "use sks_connect for numbered links"));
    }
    let explicit = string(COMMAND, p, "system")?;
    if let (Some(profile), Some(system)) = (profile, explicit.as_deref())
        && System::named(system) != Some(profile)
    {
        return Err(bad(COMMAND, "the cable system must match its line profile"));
    }
    let system = profile.map(System::code).or(explicit.as_deref());
    let devices = p["devices"]
        .as_array()
        .filter(|devices| (2..=MAX_POINTS).contains(&devices.len()))
        .ok_or_else(|| bad(COMMAND, format!("devices must contain 2 to {MAX_POINTS} equipment IDs")))?;
    let mut seen = std::collections::BTreeSet::new();
    let mut level = None;
    for device in devices {
        let id = element_id(COMMAND, &s.model, device)?;
        let Some(Element::Component(component)) = s.model.elements.get(id).filter(|e| matches!(e, Element::Component(c) if c.is_placed()))
        else {
            return Err(bad(COMMAND, "select placed equipment"));
        };
        if !seen.insert(id) {
            return Err(bad(COMMAND, "select each device only once"));
        }
        if *level.get_or_insert(component.level) != component.level {
            return Err(bad(COMMAND, "select equipment on the same level"));
        }
    }
    let contacts = match p.get("connection_points") {
        Some(points) => Some(
            points
                .as_array()
                .filter(|points| points.len() == devices.len())
                .ok_or_else(|| bad(COMMAND, "supply one local connection point per device"))?,
        ),
        None => None,
    };
    let mut routes = Vec::new();
    let mut ids = Vec::new();
    for (index, pair) in devices.windows(2).enumerate() {
        let mut params = json!({"dynamic":crate::commands::flag(COMMAND,p,"dynamic")?,"from":pair[0],"to":pair[1],"height":p["height"],"system":system,"type":p["type"]});
        if let Some(points) = contacts {
            params["from_point"] = points[index].clone();
            params["to_point"] = points[index + 1].clone();
        }
        let route = wire_device_pair(s, &params).map_err(|error| bad(COMMAND, format!("equipment {} → {}: {error}", pair[0], pair[1])))?;
        ids.extend(route["ids"].as_array().into_iter().flatten().cloned());
        routes.push(route);
    }
    let mut result = json!({"ids":ids,"routes":routes});
    if let Some(profile) = profile {
        let line = super::lines::electrical_line(
            s,
            &json!({
                "source":devices[0], "devices":devices[1..], "segments":ids, "profile":profile, "system":profile.code()
            }),
        )?;
        result["line"] = line["id"].clone();
    }
    Ok(result)
}

fn wire_device_pair(s: &mut Session, p: &Value) -> R {
    let before = s.model.clone();
    let mut request = Request::read(&before, p)?;
    let dynamic = request.dynamic;
    let mut params = json!({"level":request.level,"type":request.type_name,"system":request.system,
        "start_connection":{"dynamic":dynamic,"device":request.ends[0].guid,"point":request.ends[0].local},
        "end_connection":{"dynamic":dynamic,"device":request.ends[1].guid,"point":request.ends[1].local}});
    for (side, terminal) in ["start_connection", "end_connection"].into_iter().zip(request.terminals) {
        if let Some(guid) = terminal {
            params[side]["terminal"] = json!(guid);
            params[side]["free_port"] = json!(true);
        }
    }
    let mut blocked = BTreeSet::new();
    let mut skipped: Vec<Value> = Vec::new();
    'search: loop {
        let Path { points, spans } = request.path(&before, &blocked).map_err(|err| {
            if let Some(last) = skipped.last() {
                format!("{} · #{} · {}", err, last["id"], last["reason"].as_str().unwrap_or_default())
            } else {
                err
            }
        })?;
        if !(2..=MAX_POINTS).contains(&points.len()) {
            return Err(bad(COMMAND, "invalid number of route vertices"));
        }
        let mut result = make_wire_path(s, &params, &points)?;
        for &(index, host) in &spans {
            if let Err(reason) = super::lines::attach_carrier_wires(s, &json!({"carrier":host,"ids":[result["ids"][index]]})) {
                if !request.auto || !blocked.insert(host) {
                    return Err(reason);
                }
                // The rejected trial owns no history. Remove all of its legs before trying another path.
                s.model = before.clone();
                skipped.push(json!({"id":host,"reason":reason}));
                continue 'search;
            }
        }
        if request.avoid {
            let ids: Vec<Id> = serde_json::from_value(result["ids"].clone()).map_err(|e| e.to_string())?;
            match inspect_trial(s, &ids, request.album.as_deref()) {
                Ok(used) => {
                    result["passages"] = json!(used.active);
                    if request.album.is_some() {
                        result["passage_requests"] = json!(used.requests);
                    }
                }
                Err((wire, obstacle, reason)) => {
                    let host = s.model.run_of(wire).and_then(|r| r.carrier).and_then(|g| s.model.elements.id(g));
                    s.model = before.clone();
                    if let Some(id) = host {
                        if !request.auto || !blocked.insert(id) {
                            return Err(reason);
                        }
                        skipped.push(json!({"id":id,"reason":reason}));
                    } else if !request.closed.insert(obstacle) {
                        return Err(reason);
                    }
                    continue 'search;
                }
            }
        }
        if let Some(id) = request.via {
            result["carrier"] = json!(id);
        }
        if request.auto {
            result["carriers"] = json!(spans.iter().map(|(_, id)| *id).collect::<Vec<_>>());
            result["skipped"] = json!(skipped);
        }
        result["points"] = json!(points);
        return Ok(result);
    }
}

fn inspect_trial(s: &mut Session, ids: &[Id], album: Option<&str>) -> Result<super::passages::RoutePassages, (Id, Id, String)> {
    let m = &s.model;
    let members: BTreeSet<_> = ids.iter().map(|&id| m.guid(id)).collect();
    let mut wires = ids.to_vec();
    wires.extend(m.elements.iter().filter_map(|(&id, e)| match e {
        Element::Wire(w) if w.feeder.as_ref().is_some_and(|f| members.contains(&f.wire)) => Some(id),
        _ => None,
    }));
    let mut used = super::passages::RoutePassages::default();
    for &wire in &wires {
        super::passages::connect_wire(s, wire, album, &mut used).map_err(|(host, reason)| (wire, host, reason))?;
    }
    if let Some(hit) = super::carrier_clashes::check_runs(&s.model, &wires)
        .map_err(|e| (ids[0], ids[0], e))?
        .into_iter()
        .find(|hit| !used.pending.contains(&(hit.carrier, hit.obstacle)))
    {
        return Err((hit.carrier, hit.obstacle, format!("Препятствие №{} на пути кабеля", hit.obstacle)));
    }
    Ok(used)
}

pub(super) fn make_wire_path(s: &mut Session, params: &Value, points: &[P3]) -> R {
    let level = level_param(COMMAND, &s.model, params, "level")?;
    let base = s.model.elevation(level);
    let mut ids = Vec::new();
    let mut head = None;
    let count = points.len().saturating_sub(1);
    for (index, pair) in points.windows(2).enumerate() {
        let mut leg = json!({"points": [xy(pair[0]), xy(pair[1])], "level": level, "offset": pair[0][2]-base,
            "end_offset":pair[1][2]-base,"type":params["type"],"system":params["system"],"route":head,
            "carrier":params["carrier"],"justify":"centre"});
        if index == 0 {
            leg["start_connection"] = params["start_connection"].clone();
        }
        if index + 1 == count {
            leg["end_connection"] = params["end_connection"].clone();
        }
        if let Some(map) = leg.as_object_mut() {
            map.retain(|key, val| !val.is_null() || !matches!(key.as_str(), "start_connection" | "end_connection" | "route"));
        }
        let out = super::lines::wire(s, &leg)?;
        let id = out["ids"][0].as_u64().ok_or_else(|| bad(COMMAND, "missing cable segment"))?;
        head.get_or_insert_with(|| s.model.guid(id));
        ids.push(id);
    }
    Ok(json!({"ids":ids}))
}

fn wire_radius(model: &Model, type_name: &str) -> f64 {
    model.types.runs.get("wire").and_then(|types| types.get(type_name)).map_or(2.0, |ty| ty.width.max(ty.depth) / 2.0)
}

/// One stepped horizontal/vertical path. The source and destination both own
/// a terminal connection, while all the physical runs share just this pair's route.
pub(super) fn plan(model: &Model, level: Guid, ends: &[End<'_>; 2], height: f64, system: &str, type_name: &str) -> Result<Vec<P3>, String> {
    use super::systems::System;

    let world = ends.each_ref().map(|end| end.world(model));
    let floor = model.elevation(level);
    let travel = floor + height;
    let radius = wire_radius(model, type_name);
    let margin = radius + 2.0 * TOL;
    let fire = match System::named(system) {
        Some(System::Sps | System::SoueLight | System::SoueSound | System::SoueVoice) => true,
        Some(_) => false,
        None => ends.iter().any(|end| {
            matches!(
                end.category(model),
                Category::AlarmPanel
                    | Category::SmokeDetector
                    | Category::HeatDetector
                    | Category::CallPoint
                    | Category::Sounder
                    | Category::ExitSign
                    | Category::Speaker
            )
        }),
    };
    let ceiling = ends.each_ref().map(|end| fire && end.on_ceiling(model));
    let reverse = ceiling == [false, true];
    let [a, b] = if reverse { [world[1], world[0]] } else { world };
    let (pa, pb) = (xy(a), xy(b));
    let has_walls = model.elements.values().any(|e| matches!(e, Element::Wall(w) if w.level == level));
    let rooms = Rooms::new(model);
    let region = if has_walls {
        let first = rooms.region_at_point(level, pa, RoomArea::Finish);
        let second = rooms.region_at_point(level, pb, RoomArea::Finish);
        let separate = first.is_some() && second.is_some() && first.as_ref().is_some_and(|region| !inside(region, pb));
        if separate {
            return Err(bad(COMMAND, "devices are in separate rooms; use manual bends through the intended opening"));
        }
        first.into_iter().chain(second).find(|region| inside(region, pa) && inside(region, pb))
    } else {
        None
    };
    let ring = region.as_ref().filter(|r| r.outer.len() <= 256).map(|r| grow(&r.outer, -margin));
    let wall = ring.as_ref().and_then(|ring| nearest_edge(ring, pb)).or_else(|| reference_wall(model, level, pb, travel, margin));
    let axis = wall.map_or(P2(1.0, 0.0), |[a, b]| (b - a).unit());
    let mut points = Vec::new();

    match ceiling {
        [true, true] => {
            let top_a = ceiling_height(model, a, radius);
            let top_b = ceiling_height(model, b, radius);
            let high = top_a.min(top_b);
            points.push(at(pa, top_a));
            let flat = orthogonal(pa, pb, axis, region.as_ref())?;
            points.extend(flat.into_iter().map(|p| at(p, high)));
            points.push(at(pb, top_b));
        }
        [true, false] | [false, true] => {
            let top = ceiling_height(model, a, radius);
            if let Some(wall) = wall {
                let join = projection(wall, pa);
                let last = projection(wall, pb);
                let flat = orthogonal(pa, join, axis, region.as_ref())?;
                points.extend(flat.into_iter().map(|p| at(p, top)));
                points.extend([at(join, travel), at(last, travel), at(pb, travel)]);
            } else {
                points.extend(orthogonal(pa, pb, axis, region.as_ref())?.into_iter().map(|p| at(p, top)));
                points.push(at(pb, travel));
            }
        }
        [false, false] => {
            let flat = if let Some(ring) = ring.as_deref() {
                along_perimeter(ring, pa, pb).ok_or_else(|| bad(COMMAND, "cannot locate a connected wall path"))?
            } else if let Some(wall) = wall {
                let from = projection(wall, pa);
                let to = projection(wall, pb);
                let mut path = orthogonal(pa, from, axis, region.as_ref())?;
                path.extend(orthogonal(to, pb, axis, region.as_ref())?);
                path
            } else {
                orthogonal(pa, pb, axis, None)?
            };
            points.extend(flat.into_iter().map(|p| at(p, travel)));
        }
    }

    if let Some(region) = &region
        && !points.windows(2).all(|p| inside_segment(region, xy(p[0]), xy(p[1])))
    {
        return Err(bad(COMMAND, "automatic route leaves the enclosed space; place bends manually"));
    }
    points.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2]) <= TOL);
    if reverse {
        points.reverse();
    }
    if points.len() < 2 {
        if (a[2] - b[2]).abs() > TOL {
            return Ok(vec![a, b]);
        }
        return Err(bad(COMMAND, "device outlets coincide"));
    }
    Ok(points)
}

fn xy([x, y, _]: P3) -> P2 {
    P2(x, y)
}
fn at(P2(x, y): P2, z: f64) -> P3 {
    [x, y, z]
}

fn ceiling_height(model: &Model, point: P3, radius: f64) -> f64 {
    let p = xy(point);
    let over = |outline: &[P2], holes: &[Vec<P2>]| contains(outline, p) && !holes.iter().any(|hole| contains(hole, p));
    model
        .elements
        .values()
        .filter_map(|e| match e {
            Element::Ceiling(c) if over(&c.boundary, &c.openings) => Some(model.elevation(c.level) + c.offset),
            Element::Floor(f) if over(&f.boundary, &f.openings) => Some(model.floor_top(f).at(p) - model.floor_depth(f)),
            _ => None,
        })
        .filter(|z| *z >= point[2] - 2.0 * TOL)
        .min_by(f64::total_cmp)
        .map_or(point[2], |z| z - radius)
}

fn projection([a, b]: [P2; 2], p: P2) -> P2 {
    let d = b - a;
    a + d * ((p - a).dot(d) / d.dot(d)).clamp(0.0, 1.0)
}

fn nearest_edge(ring: &[P2], p: P2) -> Option<[P2; 2]> {
    ring_edges(ring)
        .filter(|(a, b)| a.dist(*b) > TOL)
        .min_by(|&(a, b), &(c, d)| dist_to_segment(p, a, b).total_cmp(&dist_to_segment(p, c, d)))
        .map(|(a, b)| [a, b])
}

fn reference_wall(model: &Model, level: Guid, near: P2, z: f64, margin: f64) -> Option<[P2; 2]> {
    model
        .elements
        .values()
        .filter_map(|e| {
            let Element::Wall(wall) = e else { return None };
            if wall.level != level
                || wall.arc.abs() > 1e-9
                || wall.start.dist(wall.end) <= TOL
                || z < model.base_z(wall) - TOL
                || z > model.top_z(wall) + TOL
            {
                return None;
            }
            let normal = (wall.end - wall.start).unit().perp();
            let (left, right) = crate::walls::faces(model, wall);
            let side = if (near - wall.start).dot(normal) >= 0.0 { left + margin } else { right - margin };
            Some([wall.start + normal * side, wall.end + normal * side])
        })
        .min_by(|&[a, b], &[c, d]| dist_to_segment(near, a, b).total_cmp(&dist_to_segment(near, c, d)))
}

fn inside(region: &Region, point: P2) -> bool {
    region.contains(point) || region.edge_distance(point) <= TOL
}

fn inside_segment(region: &Region, a: P2, b: P2) -> bool {
    if !(inside(region, a) && inside(region, b)) {
        return false;
    }
    let delta = b - a;
    if delta.length() <= TOL {
        return true;
    }
    let mut cuts = vec![0.0, 1.0];
    for (start, end) in std::iter::once(&region.outer).chain(&region.holes).flat_map(|ring| ring_edges(ring)) {
        let edge = end - start;
        let divisor = delta.cross(edge);
        if divisor.abs() <= 1e-9 {
            continue;
        }
        let t = (start - a).cross(edge) / divisor;
        let u = (start - a).cross(delta) / divisor;
        if (0.0..1.0).contains(&t) && (0.0..=1.0).contains(&u) {
            cuts.push(t);
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.windows(2).all(|w| inside(region, a + delta * f64::midpoint(w[0], w[1])))
}

fn orthogonal(a: P2, b: P2, axis: P2, region: Option<&Region>) -> Result<Vec<P2>, String> {
    let d = b - a;
    let parallel = axis * d.dot(axis);
    for knee in [a + parallel, b - parallel] {
        if region.is_none_or(|region| inside_segment(region, a, knee) && inside_segment(region, knee, b)) {
            return Ok(vec![a, knee, b]);
        }
    }
    if let Some(region) = region.filter(|region| region.outer.len() <= 256) {
        // The inside edge follows a rotated wing or an irregular room when
        // neither of the two direct elbows stays inside.
        let ring = grow(&region.outer, -2.0 * TOL);
        if let Some(path) = along_perimeter(&ring, a, b)
            && path.windows(2).all(|leg| inside_segment(region, leg[0], leg[1]))
        {
            return Ok(path);
        }
    }
    Err(bad(COMMAND, "no orthogonal path fits the room; place bends manually"))
}

fn along_perimeter(ring: &[P2], a: P2, b: P2) -> Option<Vec<P2>> {
    let attach = |p| {
        ring_edges(ring)
            .enumerate()
            .filter(|(_, (a, b))| a.dist(*b) > TOL)
            .filter_map(|(i, (a, b))| {
                let target = projection([a, b], p);
                let v = b - a;
                ((p - target).dot(v.unit()).abs() <= TOL).then_some((i, target))
            })
            .min_by(|(_, q), (_, r)| p.dist(*q).total_cmp(&p.dist(*r)))
    };
    let (i, from) = attach(a)?;
    let (j, to) = attach(b)?;
    if i == j {
        return Some(vec![a, from, to, b]);
    }
    let n = ring.len();
    let walk = |reverse| {
        let mut out = vec![a, from];
        let mut edge = i;
        while edge != j {
            out.push(ring[if reverse { edge } else { (edge + 1) % n }]);
            edge = if reverse { (edge + n - 1) % n } else { (edge + 1) % n };
        }
        out.extend([to, b]);
        out
    };
    let one = walk(false);
    let other = walk(true);
    let length = |path: &[P2]| path.windows(2).map(|p| p[0].dist(p[1])).sum::<f64>();
    Some(if length(&one) <= length(&other) { one } else { other })
}
