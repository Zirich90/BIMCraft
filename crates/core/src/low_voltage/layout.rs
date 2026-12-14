//! Section-by-section carrier layout for existing physical cables.

use crate::carrier_limits::{Enclosure, Profile};
use crate::commands::{R, bad, edit, flag, level_param, num, only, run_mount, split, string};
use crate::engine::{Command, Session};
use crate::model::{Element, Guid, Id, MAX_COORD, MAX_POINTS, Model, RunMount, TOL};
use crate::runs::Geom;
use crate::view3d::{P3, add, dot, mul, sub};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const LAYOUT: &str = "carrier_layout";

pub(crate) const CARRIER_LAYOUT: Command = edit(
    LAYOUT,
    "Carrier Layout",
    &[],
    "{level?: name|id|GUID OR route?: wire id|GUID, spacing?: mm (300), fill?: {box?: 0.35, tray?: 0.40, conduit?: 0.40}, kind?: auto|tray|box|conduit, apply?: bool, expected?: preview} plan sections and pick the smallest fitting catalogue types; apply the reviewed layout in one undo step",
    carrier_layout,
);

#[derive(Clone, Copy)]
struct Kind {
    key: &'static str,
    fill: f64,
}

const KINDS: [Kind; 3] = [Kind { key: "box", fill: 0.35 }, Kind { key: "tray", fill: 0.40 }, Kind { key: "conduit", fill: 0.40 }];

struct Cable {
    id: Id,
    route: Guid,
    level: Guid,
    mount: Option<RunMount>,
    geometry: Geom,
    span: [f64; 2],
}

struct Corridor {
    axis: P3,
    cables: Vec<Cable>,
}

struct Section {
    from: f64,
    to: f64,
    wires: Vec<Id>,
    kind: &'static str,
    area: f64,
    support: [f64; 3],
    chosen: Option<(String, f64)>,
}

fn carrier_layout(s: &mut Session, p: &Value) -> R {
    only(LAYOUT, p, &["level", "route", "spacing", "fill", "kind", "apply", "expected"])?;
    let apply = flag(LAYOUT, p, "apply")?;
    let level = p.get("level").map(|_| level_param(LAYOUT, &s.model, p, "level")).transpose()?;
    let route = p
        .get("route")
        .map(|value| {
            let id = crate::commands::element_id(LAYOUT, &s.model, value)?;
            if level.is_some() || !matches!(s.model.elements.get(id), Some(Element::Wire(w)) if w.feeder.is_none()) {
                return Err(bad(LAYOUT, "select one main cable route or a level"));
            }
            Ok(super::route_head(&s.model, s.model.guid(id)))
        })
        .transpose()?;
    let spacing = num(LAYOUT, p, "spacing")?.unwrap_or(300.0);
    if !(0.0..=MAX_COORD).contains(&spacing) {
        return Err(bad(LAYOUT, "spacing must be nonnegative and within the coordinate limits"));
    }
    let kind = string(LAYOUT, p, "kind")?.unwrap_or_else(|| "auto".into());
    if kind != "auto" && !KINDS.iter().any(|entry| entry.key == kind) {
        return Err(bad(LAYOUT, "kind must be auto, tray, box or conduit"));
    }
    let mut kinds = KINDS;
    if let Some(fill) = p.get("fill") {
        only(LAYOUT, fill, &["box", "tray", "conduit"])?;
        for kind in &mut kinds {
            if let Some(value) = num(LAYOUT, fill, kind.key)? {
                if !(0.0 < value && value <= 1.0) {
                    return Err(bad(LAYOUT, "fill ratios must be greater than zero and at most one"));
                }
                kind.fill = value;
            }
        }
    }
    let mut trial = Session::new();
    trial.model = s.model.clone();
    let sharing = super::lines::RingSharing::for_model(&s.model);
    if route.is_none() {
        separate_ring_returns(&mut trial, &sharing.pairs, level, spacing)?;
    }
    let model = &trial.model;
    let (corridors, systems) = collect(model, &sharing, level, route, spacing)?;
    let mut sections = Vec::with_capacity(corridors.len());
    let mut needs_type = Vec::new();
    let mut section_count = 0;
    let mut references = 0;
    for (index, corridor) in corridors.iter().enumerate() {
        let split = sections_of(corridor, model, &kind, &kinds, &mut references)?;
        section_count += split.len();
        if section_count > MAX_POINTS {
            return Err(bad(LAYOUT, "too many carrier sections; select a smaller scope"));
        }
        for (section, plan) in split.iter().enumerate() {
            if plan.chosen.is_none() {
                needs_type
                    .push(json!({"corridor":index,"section":section,"kind":plan.kind,"area_mm2":plan.area,"required_mm":plan.support}));
            }
        }
        sections.push(split);
    }
    // Build the proposed layout on a private snapshot. Both preview and apply use
    // exactly the same split, support, containment and connection geometry.
    let mut ids = Vec::new();
    let mut plans = Vec::with_capacity(corridors.len());
    let mut blocked = Vec::new();
    for (index, (corridor, sections)) in corridors.iter().zip(&sections).enumerate() {
        let mut unverified = BTreeSet::new();
        for (section_index, section) in sections.iter().enumerate().filter(|(_, s)| s.wires.len() > 1) {
            let lines: BTreeSet<_> = section
                .wires
                .iter()
                .filter_map(|&id| sharing.unresolved.get(&super::lines::route_head(&trial.model, trial.model.guid(id))))
                .flatten()
                .collect();
            let protected = section.wires.iter().map(|&id| sharing.protected(&trial.model, id)).collect::<BTreeSet<_>>();
            let reason = if !lines.is_empty() {
                Some("Ring connections are incomplete; verify the cable ends before sharing a carrier.")
            } else if protected.len() > 1 && protected.contains(&Some(true)) {
                Some("Check fire protection and other circuits separately before sharing this carrier.")
            } else {
                None
            };
            if let Some(reason) = reason {
                unverified.insert(section_index);
                blocked.push(json!({"corridor":index,"section":section_index,"wires":section.wires,"lines":lines,
                    "reason":reason}));
            }
        }
        let pieces = if needs_type.is_empty() && unverified.len() != sections.len() {
            split_at_sections(&mut trial, corridor, sections).map_err(|error| bad(LAYOUT, error))?
        } else {
            BTreeMap::new()
        };
        let mut rows = Vec::new();
        for (section_index, section) in sections.iter().enumerate() {
            let (name, fill) = section.chosen.as_ref().map_or((None, None), |(name, fill)| (Some(name), Some(*fill)));
            let head = &corridor.cables[0];
            let axis = corridor.axis;
            let anchor = sub(head.geometry.a, mul(axis, dot(head.geometry.a, axis)));
            let mut points = [add(anchor, mul(axis, section.from)), add(anchor, mul(axis, section.to))];
            if needs_type.is_empty()
                && !unverified.contains(&section_index)
                && let Some(name) = name
            {
                let wire_ids: Vec<_> = section
                    .wires
                    .iter()
                    .map(|id| pieces.get(&(*id, section_index)).copied().ok_or_else(|| bad(LAYOUT, "missing section wire")))
                    .collect::<Result<_, _>>()?;
                let before = trial.model.clone();
                match super::lines::group_carrier(&mut trial, &wire_ids, Some(name)) {
                    Ok(carrier) => {
                        mount_near_wall(&mut trial, carrier, &wire_ids, spacing);
                        if let Some(Element::CableCarrier(run)) = trial.model_mut().elements.get_mut(carrier) {
                            run.system.clone_from(&systems[index]);
                            run.size_locked = true;
                        }
                        if let Some(geometry) = trial.model.elements.get(carrier).and_then(|e| trial.model.run_geom(e)) {
                            points = [geometry.a, geometry.b];
                            if dot(sub(points[1], points[0]), axis) < 0.0 {
                                points.swap(0, 1);
                            }
                        }
                        ids.push(carrier);
                    }
                    Err(error) => {
                        trial.model = before;
                        blocked.push(json!({"corridor":index,"section":section_index,"reason":error}));
                    }
                }
            }
            rows.push(json!({"from":points[0],"to":points[1],"length":section.to-section.from,"wires":section.wires,
                "kind":section.kind,"area_mm2":section.area,"type":name,"fill_percent":fill}));
        }
        plans.push(json!({"wires":corridor.cables.iter().map(|wire|wire.id).collect::<Vec<_>>(),
            "system":systems[index],"level":corridor.cables[0].level,"sections":rows}));
    }
    let ready = needs_type.is_empty() && blocked.is_empty();
    if ready && !ids.is_empty() {
        trial.model_mut().refresh_wire_connections(&s.model).map_err(|error| bad(LAYOUT, error))?;
        trial.model.check().map_err(|error| bad(LAYOUT, error))?;
    }
    let preview = json!({"status":if ready {"ready"} else {"blocked"},"spacing":spacing,"kind":kind,
        "corridors":plans,"needs_type":needs_type,"blocked":blocked});
    let mut preview = preview;
    if let Some(route) = route {
        let model = &s.model;
        let excluded: Vec<_> = model
            .elements
            .with_guids()
            .filter_map(|(id, guid, e)| {
                let Element::Wire(w) = e else { return None };
                let owner = w.feeder.as_ref().map_or(guid, |f| f.wire);
                (super::route_head(model, owner) == route && (w.feeder.is_some() || w.carrier.is_some())).then_some(id)
            })
            .collect();
        preview["excluded"] = json!(excluded);
    }
    if !apply {
        return Ok(preview);
    }
    if p.get("expected").is_some_and(|expected| expected != &preview) {
        return Ok(json!({"status":"review_required","preview":preview}));
    }
    if !ready {
        return Ok(preview);
    }
    if !ids.is_empty() {
        s.model = trial.model;
    }
    let mut result = preview;
    result["status"] = json!("applied");
    result["ids"] = json!(ids);
    Ok(result)
}

fn collect(
    model: &Model,
    sharing: &super::lines::RingSharing,
    level: Option<Guid>,
    route: Option<Guid>,
    spacing: f64,
) -> Result<(Vec<Corridor>, Vec<String>), String> {
    let mut opposed = BTreeMap::<Guid, BTreeSet<Guid>>::new();
    for &[a, b] in &sharing.pairs {
        opposed.entry(a).or_default().insert(b);
        opposed.entry(b).or_default().insert(a);
    }
    let mut corridors: Vec<Corridor> = Vec::new();
    let mut systems: Vec<String> = Vec::new();
    let mut count = 0;
    for (id, guid, element) in model.elements.with_guids() {
        let Element::Wire(wire) = element else { continue };
        if route.is_some_and(|head| wire.route.unwrap_or(guid) != head)
            || wire.feeder.is_some()
            || wire.carrier.is_some()
            || level.is_some_and(|level| wire.level != level)
        {
            continue;
        }
        let Some(geometry) = model.run_geom(element) else { continue };
        count += 1;
        if count > MAX_POINTS {
            return Err(bad(LAYOUT, "too many wires; select a smaller scope"));
        }
        let system = sharing.systems.system(wire.route.unwrap_or(guid))?.unwrap_or_default().to_owned();
        let (axis, _, _) = geometry.frame();
        let route = wire.route.unwrap_or(guid);
        let matching = corridors.iter_mut().zip(&mut systems).find(|(corridor, corridor_system)| {
            let head = &corridor.cables[0];
            if head.level != wire.level
                || head.mount != wire.mount
                || system.is_empty()
                || corridor_system.as_str() != system
                || dot(axis, corridor.axis).abs() < 1.0 - 1e-8
            {
                return false;
            }
            let range = span(geometry, corridor.axis);
            let shift = sub(geometry.a, head.geometry.a);
            let distance = norm(sub(shift, mul(corridor.axis, dot(shift, corridor.axis))));
            distance <= spacing + TOL
                && corridor.cables.iter().any(|other| range[0].max(other.span[0]) <= range[1].min(other.span[1]) + TOL)
                && !opposed.get(&route).is_some_and(|routes| corridor.cables.iter().any(|other| routes.contains(&other.route)))
        });
        if let Some((corridor, corridor_system)) = matching {
            if corridor_system.is_empty() {
                corridor_system.clone_from(&system);
            }
            corridor.cables.push(Cable {
                id,
                route,
                level: wire.level,
                mount: wire.mount.clone(),
                geometry,
                span: span(geometry, corridor.axis),
            });
        } else {
            let cable = Cable { id, route, level: wire.level, mount: wire.mount.clone(), geometry, span: span(geometry, axis) };
            corridors.push(Corridor { axis, cables: vec![cable] });
            systems.push(system);
        }
    }
    Ok((corridors, systems))
}

fn norm([x, y, z]: P3) -> f64 {
    x.hypot(y).hypot(z)
}

fn span(geometry: Geom, axis: P3) -> [f64; 2] {
    let (a, b) = (dot(geometry.a, axis), dot(geometry.b, axis));
    [a.min(b), a.max(b)]
}

fn sections_of(
    corridor: &Corridor,
    model: &Model,
    requested: &str,
    kinds: &[Kind; 3],
    references: &mut usize,
) -> Result<Vec<Section>, String> {
    let mut cuts: Vec<_> = corridor.cables.iter().flat_map(|wire| wire.span).collect();
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|a, b| (*a - *b).abs() <= TOL);
    let (_, x, y) = corridor.cables[0].geometry.frame();
    let mut sections = Vec::new();
    for cut in cuts.windows(2) {
        let (from, to) = (cut[0], cut[1]);
        let wires: Vec<_> = corridor.cables.iter().filter(|wire| wire.span[0] <= from + TOL && wire.span[1] >= to - TOL).collect();
        if wires.is_empty() {
            continue;
        }
        *references += wires.len();
        if *references > 4 * MAX_POINTS {
            return Err(bad(LAYOUT, "too many cable-section intersections; select a smaller scope"));
        }
        let key = match (requested, wires.len()) {
            ("auto", 1) => "conduit",
            ("auto", 2..=8) => "box",
            ("auto", _) => "tray",
            (key, _) => key,
        };
        let kind = kinds.iter().find(|kind| kind.key == key).ok_or_else(|| bad(LAYOUT, "unknown carrier kind"))?;
        let mut area = 0.0;
        let mut limits = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
        for wire in &wires {
            let g = wire.geometry;
            area += if g.round { std::f64::consts::PI * (g.width / 2.0).powi(2) } else { g.width * g.depth };
            let (_, cx, cy) = g.frame();
            for (bounds, normal) in limits.iter_mut().zip([x, y]) {
                let centre = dot(g.a, normal);
                let radius =
                    if g.round { g.width / 2.0 } else { (g.width * dot(cx, normal).abs() + g.depth * dot(cy, normal).abs()) / 2.0 };
                bounds[0] = bounds[0].min(centre - radius);
                bounds[1] = bounds[1].max(centre + radius);
            }
        }
        let [[x0, x1], [y0, y1]] = limits;
        let (width, depth) = (x1 - x0, y1 - y0);
        let round = if let [wire] = wires.as_slice()
            && wire.geometry.round
        {
            wire.geometry.width
        } else {
            width.hypot(depth)
        };
        let support = [width, depth, round];
        let chosen = choose_type(model, *kind, area, support);
        sections.push(Section { from, to, wires: wires.iter().map(|wire| wire.id).collect(), kind: kind.key, area, support, chosen });
    }
    Ok(sections)
}

fn choose_type(model: &Model, kind: Kind, area: f64, support: [f64; 3]) -> Option<(String, f64)> {
    let profile = model.carrier_settings.as_ref().map_or(Profile::Project, |policy| policy.profile);
    let project_percent = model.carrier_settings.as_ref().map_or(100.0, |policy| policy.fill_percent);
    model
        .types
        .runs
        .get("cablecarrier")?
        .iter()
        .filter_map(|(name, ty)| {
            let section = model.carrier_section(name);
            let rect_kind = match section.and_then(|section| section.enclosure) {
                Some(Enclosure::BlindBox | Enclosure::LiddedBox) => "box",
                Some(Enclosure::Tray | Enclosure::Ladder) => "tray",
                Some(Enclosure::Conduit) => "conduit",
                None if ty.round => "conduit",
                None if name.starts_with("Channel ") => "box",
                None if name.starts_with("Tray ") => "tray",
                None => return None,
            };
            if rect_kind != kind.key || !model.carrier_type_fits(name, support, profile) {
                return None;
            }
            let gross = if ty.round { std::f64::consts::PI * (ty.width / 2.0).powi(2) } else { ty.width * ty.depth };
            let clear = section.and_then(|section| Some(section.clear_width? * section.clear_depth?)).unwrap_or(gross);
            let project = model.carrier_capacity(name, profile, project_percent).ok()?;
            let allowed = (clear * kind.fill).min(project);
            (area <= allowed).then_some((name, gross, 100.0 * area / clear))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(b.0)))
        .map(|(name, _, fill)| (name.clone(), fill))
}

fn split_at_sections(s: &mut Session, corridor: &Corridor, sections: &[Section]) -> Result<BTreeMap<(Id, usize), Id>, String> {
    let mut pieces = BTreeMap::new();
    for wire in &corridor.cables {
        let axis = corridor.axis;
        let (a, b) = (dot(wire.geometry.a, axis), dot(wire.geometry.b, axis));
        let mut spans: Vec<_> = sections
            .iter()
            .enumerate()
            .filter(|(_, section)| section.wires.contains(&wire.id))
            .map(|(index, section)| {
                let fraction = |at: f64| ((at - a) / (b - a)).clamp(0.0, 1.0);
                (index, fraction(if a < b { section.to } else { section.from }))
            })
            .collect();
        spans.sort_by(|a, b| a.1.total_cmp(&b.1));
        if s.model.is_pinned(wire.id) {
            return Err(format!("wire {} is pinned", wire.id));
        }
        if spans.len() > 1
            && let Some(Element::Wire(original)) = s.model_mut().elements.get_mut(wire.id)
        {
            original.route = Some(wire.route);
        }
        let mut start = 0.0;
        let mut id = wire.id;
        for (index, end) in spans {
            pieces.insert((wire.id, index), id);
            if (1.0 - end) * (b - a).abs() > TOL {
                let result = split(s, &json!({"id":id,"fraction":(end-start)/(1.0-start)}))?;
                id = result["ids"][1].as_u64().ok_or("missing wire after split")?;
                start = end;
            }
        }
    }
    Ok(pieces)
}

/// Near-coincident parallel departure and return paths get separate carrier axes.
/// Already separated paths, mounted paths and carried wires retain their axes.
fn separate_ring_returns(s: &mut Session, rings: &[[Guid; 2]], level: Option<Guid>, spacing: f64) -> Result<(), String> {
    if spacing <= TOL {
        return Ok(());
    }
    let model = &s.model;
    let mut routes = BTreeMap::<Guid, Vec<(Id, Guid, Geom)>>::new();
    let mut fixed_routes = BTreeSet::new();
    let ring_heads: BTreeSet<_> = rings.iter().flatten().copied().collect();
    for (id, guid, element) in model.elements.with_guids() {
        let Element::Wire(wire) = element else { continue };
        let head = wire.route.unwrap_or(guid);
        if !ring_heads.contains(&head) || wire.feeder.is_some() {
            continue;
        }
        if wire.carrier.is_some() || wire.mount.is_some() || level.is_some_and(|level| wire.level != level) {
            fixed_routes.insert(head);
        }
        if let Some(geometry) = model.run_geom(element) {
            routes.entry(head).or_default().push((id, wire.level, geometry));
        } else {
            fixed_routes.insert(head);
        }
    }
    let mut shifts = BTreeMap::new();
    for [departure, arrival] in rings {
        if fixed_routes.contains(arrival) {
            continue;
        }
        let (Some(start), Some(end)) = (routes.get(departure), routes.get(arrival)) else { continue };
        let shift = end.iter().find_map(|&(_, level, back)| {
            start.iter().find_map(|&(_, other_level, out)| (level == other_level).then(|| ring_shift(out, back, spacing)).flatten())
        });
        if let Some(shift) = shift {
            // A drawn return may already contain multiple segments. Translate it
            // as a unit so the segments keep their shared endpoints.
            for &(id, level, geometry) in end {
                shifts.entry(id).or_insert((geometry, level, shift));
            }
        }
    }
    for (id, (mut geometry, level, shift)) in shifts {
        if s.model.is_pinned(id) {
            return Err(bad(LAYOUT, format!("ring return wire {id} is pinned")));
        }
        geometry.a = add(geometry.a, shift);
        geometry.b = add(geometry.b, shift);
        let elevation = s.model.elevation(level);
        if let Some(Element::Wire(wire)) = s.model_mut().elements.get_mut(id) {
            super::lines::set_wire_axis(wire, geometry, elevation);
        }
    }
    Ok(())
}

fn ring_shift(out: Geom, back: Geom, spacing: f64) -> Option<P3> {
    let (axis, _, _) = out.frame();
    let (back_axis, _, _) = back.frame();
    let horizontal = axis[0].hypot(axis[1]);
    if horizontal <= 1e-8 || dot(axis, back_axis).abs() < 1.0 - 1e-8 {
        return None;
    }
    let [a, b] = span(out, axis);
    let [c, d] = span(back, axis);
    let delta = sub(back.a, out.a);
    if b.min(d) - a.max(c) <= TOL || norm(sub(delta, mul(axis, dot(delta, axis)))) >= spacing / 2.0 {
        return None;
    }
    let lateral = [-axis[1] / horizontal, axis[0] / horizontal, 0.0];
    let side = dot(delta, lateral);
    let direction = if side < 0.0 { -1.0 } else { 1.0 };
    Some(mul(lateral, direction * spacing / 2.0 - side))
}

fn mount_near_wall(s: &mut Session, carrier: Id, wires: &[Id], spacing: f64) {
    let model = &s.model;
    let Some(element @ Element::CableCarrier(run)) = model.elements.get(carrier) else { return };
    let Some(geometry) = model.run_geom(element).filter(|g| !g.round && run.mount.is_none()) else { return };
    let (axis, _, _) = geometry.frame();
    let mut candidates = Vec::new();
    for (wall_id, host, element) in model.elements.with_guids() {
        let Element::Wall(wall) = element else { continue };
        if wall.level != run.level {
            continue;
        }
        for face in ["exterior", "interior"] {
            let mount = RunMount { host, face: face.into() };
            let Ok((origin, _, normal)) = model.run_mount_frame(&mount) else { continue };
            let distance = dot(sub(geometry.a, origin), normal);
            if dot(axis, normal).abs() <= 1e-8 && distance > 0.0 && distance <= spacing {
                candidates.push(((distance - geometry.depth / 2.0).abs(), wall_id, mount));
            }
        }
    }
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let guid = model.guid(carrier);
    let before = model.clone();
    for (_, _, mount) in candidates {
        if run_mount(s, &json!({"id":guid,"host":mount.host,"face":mount.face})).is_ok()
            && mount_keeps_wires(s, carrier, guid, wires).unwrap_or_default()
        {
            return;
        }
        s.model = before.clone();
    }
}

fn mount_keeps_wires(s: &mut Session, carrier: Id, guid: Guid, wires: &[Id]) -> Option<bool> {
    if s.model.check_run_mounts().is_err() {
        return Some(false);
    }
    let geometry = s.model.run_geom(s.model.elements.get(carrier)?)?;
    let (_, across, _) = geometry.frame();
    let offsets: Vec<_> = wires
        .iter()
        .map(|&id| {
            let wire = s.model.run_geom(s.model.elements.get(id)?)?;
            Some((id, dot(sub(wire.a, geometry.a), across)))
        })
        .collect::<Option<_>>()?;
    let model = s.model_mut();
    for &(id, _) in &offsets {
        if let Some(Element::Wire(wire)) = model.elements.get_mut(id) {
            wire.carrier = None;
        }
    }
    let candidates = model.carrier_wire_candidates(carrier).ok()?;
    if offsets.iter().any(|(id, _)| !candidates.contains(id)) {
        return Some(false);
    }
    for (id, offset) in offsets {
        if let Some(Element::Wire(wire)) = model.elements.get_mut(id) {
            wire.carrier = Some(guid);
            wire.local_offset = offset;
        }
    }
    Some(true)
}
