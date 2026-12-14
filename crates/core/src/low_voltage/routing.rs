//! Physical routing of the logical edges of one electrical line.

use crate::commands::{R, bad, edit, element_id, flag, num, only};
use crate::engine::{Command, Session};
use crate::model::{Component, DeviceSide, Element, Guid, Id, MAX_POINTS, Model};
use crate::view3d::P3;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const ROUTE: &str = "electrical_line_route";

pub(crate) const ELECTRICAL_LINE_ROUTE: Command = edit(
    ROUTE,
    "Route Line",
    &[],
    "{id: line id|GUID, height?: mm above the departure level (2400), carrier?: id|GUID|null, closed?: bool, apply?: bool, expected?: preview} preview missing routes from the source along the trunk and each branch, optionally returning from the last trunk device to the source; apply in one undo step",
    route_line,
);

fn route_line(s: &mut Session, p: &Value) -> R {
    only(ROUTE, p, &["id", "height", "carrier", "closed", "apply", "expected"])?;
    let apply = flag(ROUTE, p, "apply")?;
    let closed = flag(ROUTE, p, "closed")?;
    let height = num(ROUTE, p, "height")?.unwrap_or(2400.0);
    let model = &s.model;
    let id = element_id(ROUTE, model, &p["id"])?;
    let Some(Element::ElectricalLine(line)) = model.elements.get(id) else {
        return Err(bad(ROUTE, "select an electrical line"));
    };
    if super::sks::managed(line) {
        return Err(bad(ROUTE, "use sks_connect to route numbered ports"));
    }
    let carrier = if p["carrier"].is_null() {
        None
    } else {
        let carrier = element_id(ROUTE, model, &p["carrier"])?;
        if !matches!(model.elements.get(carrier), Some(Element::CableCarrier(_))) {
            return Err(bad(ROUTE, "carrier must name a cable carrier"));
        }
        Some(model.guid(carrier))
    };
    if closed && line.devices.len() < 2 {
        return Err(bad(ROUTE, "a closed trunk needs at least two devices after the source"));
    }
    let mut edges = Vec::new();
    for (root, devices) in
        std::iter::once((line.source, &line.devices)).chain(line.branches.iter().map(|branch| (branch.from, &branch.devices)))
    {
        edges.extend(std::iter::once(root).chain(devices.iter().copied()).zip(devices.iter().copied()));
    }
    if let Some(last) = line.devices.last().filter(|_| closed) {
        edges.push((*last, line.source));
    }
    let existing = routes_by_pair(model, &line.segments);
    edges.retain(|&(a, b)| !existing.contains_key(&pair(a, b)));
    if line.segments.len() + edges.len() > MAX_POINTS {
        return Err(bad(ROUTE, "too many line segments"));
    }
    let system = super::network_reports::network_name(line);
    let mut trial = Session::new();
    trial.model = s.model.clone();
    let type_name = model.default_type("wire").ok_or_else(|| bad(ROUTE, "the project has no cable type"))?;
    let wall_levels: BTreeSet<_> = model
        .elements
        .values()
        .filter_map(|e| {
            let Element::Wall(wall) = e else { return None };
            Some(wall.level)
        })
        .collect();
    let mut ids = Vec::with_capacity(edges.len());
    let mut legs = Vec::with_capacity(edges.len());
    let mut lengths = BTreeMap::new();
    for (from, to) in edges {
        let (from_id, from_device) = device(model, from)?;
        let (to_id, to_device) = device(model, to)?;
        let (a, start) = port(model, from_id, from_device, to_device)?;
        let (b, end) = port(model, to_id, to_device, from_device)?;
        let level = from_device.level;
        let offset = model.elevation(level) + height;
        let points = if carrier.is_none() && level == to_device.level && wall_levels.contains(&level) {
            super::device_path::plan(
                model,
                level,
                &[
                    super::device_path::End { guid: from, device: from_device, local: a },
                    super::device_path::End { guid: to, device: to_device, local: b },
                ],
                height,
                system,
                type_name,
            )?
        } else {
            vec![[start[0], start[1], offset], [end[0], end[1], offset]]
        };
        let dynamic = |c: &Component| model.families.get(&c.family).is_some_and(|f| f.device_passports.contains_key(&c.type_name));
        let params = json!({"level":level,"carrier":carrier,"type":type_name,"system":system,
            "start_connection":{"device":from,"point":a,"dynamic":dynamic(from_device)},"end_connection":{"device":to,"point":b,"dynamic":dynamic(to_device)}});
        let result = super::device_path::make_wire_path(&mut trial, &params, &points)?;
        let path_ids = result["ids"].as_array().ok_or_else(|| bad(ROUTE, "missing routed cable"))?;
        let mut path_length = 0.0;
        for segment in path_ids {
            let wire = segment.as_u64().ok_or_else(|| bad(ROUTE, "missing routed cable segment"))?;
            let geometry = trial
                .model
                .elements
                .get(wire)
                .and_then(|e| trial.model.run_geom(e))
                .ok_or_else(|| bad(ROUTE, format!("devices {from_id} and {to_id} have no cable axis")))?;
            lengths.insert(trial.model.guid(wire), legs.len());
            path_length += geometry.length();
            ids.push(wire);
        }
        if line.segments.len() + ids.len() > MAX_POINTS {
            return Err(bad(ROUTE, "too many line segments"));
        }
        legs.push(json!({"from_device":from_id,"to_device":to_id,"axis":[points.first(),points.last()],
            "points":points,"contacts":[start,end],"carrier":carrier,"length":path_length}));
    }
    if !ids.is_empty() {
        let segments: Vec<_> = ids.iter().map(|&id| trial.model.guid(id)).collect();
        let Some(Element::ElectricalLine(line)) = trial.model_mut().elements.get_mut(id) else {
            return Err(bad(ROUTE, "the line no longer exists"));
        };
        line.segments.extend(segments);
        trial.model.check().map_err(|error| bad(ROUTE, error))?;
        for element in trial.model.elements.values() {
            if let Element::Wire(wire) = element
                && let Some(feeder) = &wire.feeder
                && let Some(&index) = lengths.get(&feeder.wire)
                && let Some(geometry) = trial.model.run_geom(element)
            {
                let previous = legs[index]["length"].as_f64().unwrap_or_default();
                legs[index]["length"] = json!(previous + geometry.length());
            }
        }
    }
    let total: f64 = legs.iter().filter_map(|leg| leg["length"].as_f64()).sum();
    let preview = json!({"status":"ready","id":id,"height":height,"closed":closed,"system":system,"legs":legs,"total":total});
    if !apply {
        return Ok(preview);
    }
    if p.get("expected").is_some_and(|expected| expected != &preview) {
        return Ok(json!({"status":"review_required","preview":preview}));
    }
    if !ids.is_empty() {
        s.model = trial.model;
    }
    let mut result = preview;
    result["status"] = json!("applied");
    result["ids"] = json!(ids);
    Ok(result)
}

fn pair(a: Guid, b: Guid) -> (Guid, Guid) {
    (a.min(b), a.max(b))
}

fn routes_by_pair(model: &Model, segments: &[Guid]) -> BTreeMap<(Guid, Guid), Guid> {
    let mut ends = BTreeMap::<Guid, [BTreeSet<Guid>; 2]>::new();
    for &segment in segments {
        let Some(Element::Wire(wire)) = model.elements.get(segment) else { continue };
        let by_end = ends.entry(wire.route.unwrap_or(segment)).or_default();
        for connection in &wire.connections {
            if let Some(devices) = by_end.get_mut(usize::from(connection.end)) {
                devices.insert(connection.device);
            }
        }
    }
    let mut routes = BTreeMap::new();
    for (head, [starts, ends]) in ends {
        if let (Some(start), Some(end)) = (starts.first(), ends.first())
            && starts.len() == 1
            && ends.len() == 1
        {
            routes.insert(pair(*start, *end), head);
        }
    }
    routes
}

fn device(model: &Model, guid: Guid) -> Result<(Id, &Component), String> {
    match (model.elements.id(guid), model.elements.get(guid)) {
        (Some(id), Some(Element::Component(device))) if device.is_placed() => Ok((id, device)),
        _ => Err(bad(ROUTE, format!("device {guid} is not placed"))),
    }
}

fn port(model: &Model, id: Id, device: &Component, toward: &Component) -> Result<(P3, P3), String> {
    let error = || bad(ROUTE, format!("device {id} needs known family dimensions and an allowed connection side"));
    let [lo, hi] =
        crate::component_geometry::local_envelope(model, device).filter(|[lo, hi]| hi[0] > lo[0] && hi[2] > lo[2]).ok_or_else(error)?;
    let mid = std::array::from_fn::<_, 3, _>(|i| f64::midpoint(lo[i], hi[i]));
    if device.connection_sides.is_empty()
        && model.families.get(&device.family).is_some_and(|f| f.device_passports.contains_key(&device.type_name))
    {
        return Ok((mid, model.fixed_wire_contact(device, mid)));
    }
    let target = model.fixed_wire_contact(toward, [0.0; 3]);
    let distance = |point: P3| (point[0] - target[0]).hypot(point[1] - target[1]).hypot(point[2] - target[2]);
    device
        .connection_sides
        .iter()
        .map(|side| {
            let local = match side {
                DeviceSide::Bottom => [mid[0], mid[1], lo[2]],
                DeviceSide::Top => [mid[0], mid[1], hi[2]],
                DeviceSide::Right => [hi[0], mid[1], mid[2]],
                DeviceSide::Left => [lo[0], mid[1], mid[2]],
            };
            (local, model.fixed_wire_contact(device, local))
        })
        .min_by(|(_, a), (_, b)| distance(*a).total_cmp(&distance(*b)))
        .ok_or_else(error)
}

pub(super) fn ring_ends(model: &Model, line: &super::lines::ElectricalLine) -> Option<[Guid; 2]> {
    let (first, last) = (*line.devices.first()?, *line.devices.last()?);
    if first == last {
        return None;
    }
    let routes = routes_by_pair(model, &line.segments);
    let departure = *routes.get(&pair(line.source, first))?;
    let arrival = *routes.get(&pair(line.source, last))?;
    (departure != arrival).then_some([departure, arrival])
}
