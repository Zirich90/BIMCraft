//! Orthogonal plan edits on free cables or carriers with their contents. Preview and commit use the same paths.
use crate::{
    commands::{R, bad, check_split_bend, edit, ids_param, num, only, point_req, split, string},
    engine::{Command, Session},
    geom::P2,
    model::{Element, Guid, Id, MAX_COORD, MAX_POINTS, Model, TOL},
    walls,
};
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap},
};

pub(crate) const WIRE_EDIT: Command = edit(
    "wire_edit",
    "Edit at 90°",
    &[],
    "{ids:[wire id|GUID,…],by:[dx,dy],end?:start|end,clearance?:mm,expected?:paths} Shift free cable segments on plan and keep shared joints orthogonal. Supply clearance to avoid walls, columns and beams. Omit it to ignore solids.",
    apply,
);

pub type Paths = BTreeMap<Id, Vec<P2>>;

enum Target<'a> {
    Wire,
    Carrier(Option<&'a crate::model::RunType>),
}

#[derive(Clone, Copy)]
struct Rect {
    lo: P2,
    hi: P2,
}
impl Rect {
    // Grid edges can lie on the expanded boundary, never inside it.
    fn crosses(self, a: P2, b: P2) -> bool {
        a.0.max(b.0) > self.lo.0 && a.0.min(b.0) < self.hi.0 && a.1.max(b.1) > self.lo.1 && a.1.min(b.1) < self.hi.1
    }
}

#[derive(Default)]
pub struct Obstacles(Vec<(Id, Rect, f64, f64)>);
impl Obstacles {
    pub fn collect(m: &Model) -> Self {
        Self::collect_for(m, true)
    }

    fn collect_for(m: &Model, openings: bool) -> Self {
        let mut solids = Vec::new();
        let index = walls::Index::new(m);
        let mut add = |id, ring: &[P2], bottom: f64, top: f64| {
            let Some(&first) = ring.first() else { return };
            let mut r = Rect { lo: first, hi: first };
            for &P2(x, y) in ring {
                r.lo = P2(r.lo.0.min(x), r.lo.1.min(y));
                r.hi = P2(r.hi.0.max(x), r.hi.1.max(y));
            }
            solids.push((id, r, bottom, top));
        };
        for (&id, e) in m.elements.iter() {
            if e.column().is_some() {
                let (lo, hi) = m.column_span(e);
                add(id, &m.column_outline(e), lo, hi);
                continue;
            }
            let parts = match e {
                Element::Wall(_) => walls::prisms_in(m, id, openings, Some(&index)),
                Element::Beam(_) => {
                    if let Some(g) = m.run_geom(e) {
                        let (ring, bottom, top) = g.prism();
                        vec![walls::Prism { ring, bottom, top, curve: None }]
                    } else {
                        continue;
                    }
                }
                _ => continue,
            };
            for part in parts {
                let lo = part.ring.iter().map(|&q| part.bottom.at(q)).fold(f64::INFINITY, f64::min);
                let hi = part.ring.iter().map(|&q| part.top.at(q)).fold(f64::NEG_INFINITY, f64::max);
                add(id, &part.ring, lo, hi);
            }
        }
        Self(solids)
    }
}

/// The routing grid only opens walls at registered passages. Final fit, fill and
/// sharing are checked on the actual cable after its terminal leads are built.
pub(super) struct CableGrid(Vec<(Rect, f64, f64)>);
impl CableGrid {
    pub(super) fn new(m: &Model, system: &str, margin: f64, closed: &BTreeSet<Id>, request_passages: bool) -> Self {
        let key = super::lines::system_key(system).to_lowercase();
        let mut boxes = Vec::new();
        let ext = P2(margin, margin);
        for (id, r, lo, hi) in Obstacles::collect_for(m, false).0 {
            let full = Rect { lo: r.lo - ext, hi: r.hi + ext };
            let mut pieces = vec![(full, lo - margin, hi + margin)];
            if let Some(w) = m.wall(id)
                && !closed.contains(&id)
                && w.arc.abs() < 1e-6
            {
                // Tentative only. Every real crossing must produce a valid request
                // or use a verified opening, otherwise the wall is closed on retry.
                if request_passages {
                    continue;
                }
                let axis = (w.end - w.start).unit();
                let along_x = axis.1.abs() < 1e-8;
                if along_x || axis.0.abs() < 1e-8 {
                    for p in m
                        .passages
                        .iter()
                        .filter(|p| p.host == m.guid(id) && p.active() && (p.allowed.is_empty() || p.allowed.contains(&key)))
                    {
                        let dz = p.height / 2. - margin;
                        let dx = p.width / 2. - margin;
                        if dx <= 0. || dz <= 0. {
                            continue;
                        }
                        let [x, y, z] = p.at;
                        // The centre is often already occupied. Keep the remaining slots searchable.
                        for c in p.occupied(m) {
                            let mut occupied = full;
                            let half = c.width / 2. + margin;
                            if along_x {
                                occupied.lo.0 = c.at[0] - half;
                                occupied.hi.0 = c.at[0] + half;
                            } else {
                                occupied.lo.1 = c.at[1] - half;
                                occupied.hi.1 = c.at[1] + half;
                            }
                            boxes.push((occupied, c.at[2] - c.height / 2. - margin, c.at[2] + c.height / 2. + margin));
                        }
                        let mut next = Vec::new();
                        for (part, bottom, top) in pieces {
                            let from = bottom.max(z - dz);
                            let to = top.min(z + dz);
                            let (a, b, center) = if along_x { (part.lo.0, part.hi.0, x) } else { (part.lo.1, part.hi.1, y) };
                            if from >= to || center - dx >= b || center + dx <= a {
                                next.push((part, bottom, top));
                                continue;
                            }
                            if bottom < from {
                                next.push((part, bottom, from));
                            }
                            if to < top {
                                next.push((part, to, top));
                            }
                            let mut left = part;
                            let mut right = part;
                            if along_x {
                                left.hi.0 = x - dx;
                                right.lo.0 = x + dx;
                            } else {
                                left.hi.1 = y - dx;
                                right.lo.1 = y + dx;
                            }
                            if center - dx > a {
                                next.push((left, from, to));
                            }
                            if center + dx < b {
                                next.push((right, from, to));
                            }
                        }
                        pieces = next;
                    }
                }
            }
            boxes.extend(pieces);
        }
        Self(boxes)
    }

    pub(super) fn detour(&self, points: &[crate::view3d::P3]) -> Result<Vec<crate::view3d::P3>, String> {
        let a = points[0];
        let b = points[points.len() - 1];
        let xy = |p: crate::view3d::P3| P2(p[0], p[1]);
        let boxes: Vec<_> = self.0.iter().filter(|(_, lo, hi)| a[2] > *lo && a[2] < *hi).map(|(r, _, _)| *r).collect();
        if !points.windows(2).any(|w| boxes.iter().any(|r| r.crosses(xy(w[0]), xy(w[1])))) {
            return Ok(points.to_vec());
        }
        let path = route(xy(a), xy(b), &boxes, (a[0] - b[0]).abs() >= (a[1] - b[1]).abs())?;
        Ok(path.into_iter().map(|p| [p.0, p.1, a[2]]).collect())
    }
}

// Only introduce grid lines for solids which actually obstruct a proposed path.
fn route(a: P2, b: P2, boxes: &[Rect], horizontal: bool) -> Result<Vec<P2>, String> {
    if a.dist(b) <= TOL {
        return Err("Длина участка слишком мала.".into());
    }
    let mut active = Vec::new();
    loop {
        let path = grid(a, b, &active, horizontal).ok_or("Нет свободного прохода. Измените смещение или зазор.")?;
        let count = active.len();
        for &r in boxes {
            if path.windows(2).any(|pair| r.crosses(pair[0], pair[1])) {
                if r.crosses(a, a) || r.crosses(b, b) {
                    return Err("Конец участка попал в препятствие или в зону зазора.".into());
                }
                if active.len() >= 64 {
                    return Err("Слишком много преград. Разделите правку на несколько участков.".into());
                }
                active.push(r);
            }
        }
        if active.len() == count {
            return Ok(path);
        }
    }
}

// Dijkstra on obstacle edges. Two arrival axes per node keep the bend cost local.
fn grid(a: P2, b: P2, boxes: &[Rect], horizontal: bool) -> Option<Vec<P2>> {
    let coordinates = |get: fn(P2) -> f64| {
        let mut v = vec![get(a), get(b)];
        for r in boxes {
            v.extend([get(r.lo), get(r.hi)])
        }
        v.sort_by(f64::total_cmp);
        v.dedup();
        v
    };
    let xs = coordinates(|p| p.0);
    let ys = coordinates(|p| p.1);
    let nx = xs.len();
    let index = |p: P2| Some(ys.iter().position(|&v| v == p.1)? * nx + xs.iter().position(|&v| v == p.0)?);
    let point = |i: usize| P2(xs[i % nx], ys[i / nx]);
    let start = 2 * index(a)? + usize::from(!horizontal);
    let goal = index(b)?;
    let mut cost = vec![(u64::MAX, u64::MAX, usize::MAX); 2 * nx * ys.len()];
    let mut parent = vec![start; cost.len()];
    cost[start] = (0, 0, 0);
    let mut queue = BinaryHeap::from([Reverse((cost[start], start))]);
    while let Some(Reverse((distance, state))) = queue.pop() {
        if distance != cost[state] {
            continue;
        }
        let i = state / 2;
        if i == goal {
            let mut path = vec![b];
            let mut k = state;
            while k != start {
                let prev = parent[k];
                if prev != start && prev % 2 != k % 2 {
                    path.push(point(prev / 2))
                }
                k = prev;
            }
            path.push(a);
            path.reverse();
            return Some(path);
        }
        let p = point(i);
        for (axis, step) in [(0, 1isize), (0, -1), (1, nx as isize), (1, -(nx as isize))] {
            let Some(j) = i.checked_add_signed(step) else { continue };
            if j >= nx * ys.len() || (axis == 0 && i / nx != j / nx) {
                continue;
            }
            let q = point(j);
            if boxes.iter().any(|r| r.crosses(p, q)) {
                continue;
            }
            let next = 2 * j + axis;
            // Among shortest paths return to the original axis as soon as it is clear.
            let off_axis = match axis {
                0 => a.1 == b.1 && p.1 != a.1,
                _ => a.0 == b.0 && p.0 != a.0,
            };
            let length = (p.dist(q) * 1000.).round() as u64;
            let d = (distance.0 + length, distance.1 + if off_axis { length } else { 0 }, distance.2 + usize::from(axis != state % 2));
            if d < cost[next] {
                cost[next] = d;
                parent[next] = state;
                queue.push(Reverse((d, next)));
            }
        }
    }
    None
}

pub fn plan(m: &Model, ids: &[Id], by: P2, end: Option<bool>, clearance: Option<f64>) -> Result<Paths, String> {
    let obstacles = clearance.map(|_| Obstacles::collect(m)).unwrap_or_default();
    obstacles.paths(m, ids, by, end, clearance)
}

impl Obstacles {
    pub fn paths(&self, m: &Model, ids: &[Id], by: P2, end: Option<bool>, clearance: Option<f64>) -> Result<Paths, String> {
        self.plan_paths(m, ids, by, end, clearance, Target::Wire)
    }

    pub fn carrier_paths(
        &self,
        m: &Model,
        ids: &[Id],
        by: P2,
        end: Option<bool>,
        clearance: Option<f64>,
        name: Option<&str>,
    ) -> Result<Paths, String> {
        let section =
            name.map(|n| m.types.runs.get("cablecarrier").and_then(|types| types.get(n)).ok_or("Неизвестное сечение КНС")).transpose()?;
        self.plan_paths(m, ids, by, end, clearance, Target::Carrier(section))
    }

    fn plan_paths(
        &self,
        m: &Model,
        ids: &[Id],
        by: P2,
        end: Option<bool>,
        clearance: Option<f64>,
        target: Target<'_>,
    ) -> Result<Paths, String> {
        let carriers = matches!(target, Target::Carrier(_));
        if ids.is_empty() || (end.is_some() && ids.len() != 1) {
            return Err("Выберите участки кабеля или один конец.".into());
        }
        if clearance.is_some_and(|v| !(0.0..=MAX_COORD).contains(&v)) {
            return Err("Проверьте зазор.".into());
        }
        let selected: BTreeSet<_> = ids.iter().copied().collect();
        let mut joints = BTreeMap::<Guid, Vec<(P2, f64)>>::new();
        let mut trunks = Vec::new();
        for &id in ids {
            if carriers {
                let Some(e @ Element::CableCarrier(r)) = m.elements.get(id) else {
                    return Err("Выберите только участки КНС.".into());
                };
                if r.join {
                    let g = m.run_geom(e).ok_or("Нет оси КНС")?;
                    trunks.push(g);
                }
                continue;
            }
            let Some(Element::Wire(r)) = m.elements.get(id) else { return Err("Выберите участки кабеля.".into()) };
            if let Some(route) = r.route.filter(|_| r.join) {
                for (start, p, z) in [(true, r.start, r.offset), (false, r.end, r.end_offset.unwrap_or(r.offset))] {
                    if end.is_none_or(|s| s == start) {
                        joints.entry(route).or_default().push((p, z + m.elevation(r.level)));
                    }
                }
            }
        }
        let mut result = Paths::new();
        let mut total = 0;
        for (&id, e) in m.elements.iter() {
            let r = match e {
                Element::CableCarrier(r) if carriers => r,
                Element::Wire(r) if !carriers => r,
                _ => continue,
            };
            let base = m.elevation(r.level);
            let z = base + r.offset;
            let z2 = base + r.end_offset.unwrap_or(r.offset);
            let moved = |start, p: P2, h: f64| {
                if selected.contains(&id) {
                    return end.is_none_or(|s| s == start);
                }
                if carriers {
                    return by.length() > 0.
                        && r.join
                        && trunks.iter().any(|g| {
                            let Some(other) = m.run_geom(e) else { return false };
                            let point = if start { other.a } else { other.b };
                            match end {
                                Some(start) => super::carrier_edit::near(point, if start { g.a } else { g.b }),
                                None => super::carrier_edit::on_axis(point, g),
                            }
                        });
                }
                by.length() > 0.
                    && r.join
                    && r.feeder.is_none()
                    && r.route.and_then(|g| joints.get(&g)).is_some_and(|nodes| nodes.iter().any(|&(q, v)| p.dist(q).hypot(h - v) <= TOL))
            };
            let (left, right) = (moved(true, r.start, z), moved(false, r.end, z2));
            if !left && !right {
                continue;
            }
            if m.is_pinned(id)
                || r.feeder.is_some()
                || r.mount.is_some()
                || r.carrier.is_some()
                || r.source.is_some()
                || !r.devices.is_empty()
                || r.connections.iter().any(|l| matches!(m.elements.get(l.device),Some(Element::Component(c)) if c.automatic_junction))
            {
                return Err(format!("Участок №{id} закреплён, связан с КНС или узлом. Измените выбор."));
            }
            let a = if left { r.start + by } else { r.start };
            let b = if right { r.end + by } else { r.end };
            if r.start.dist(r.end) <= TOL {
                if left != right {
                    return Err(format!("№{id} · Выберите стояк целиком."));
                }
                result.insert(id, vec![a, b]);
                continue;
            }
            let mut boxes = Vec::new();
            if let Some(gap) = clearance {
                let g = m.run_geom(e).ok_or("Нет геометрии кабеля")?;
                let (width, depth) = match target {
                    Target::Carrier(Some(t)) if selected.contains(&id) => (t.width, t.depth),
                    _ => (g.width, g.depth),
                };
                let margin = gap + width / 2. + TOL;
                let ext = P2(margin, margin);
                let reach = depth.max(width) / 2. + gap;
                let mut direct = (a.0 == b.0 || a.1 == b.1) && a != b;
                let mut probe = g;
                probe.a = [a.0, a.1, g.a[2]];
                probe.b = [b.0, b.1, g.b[2]];
                probe.width = width + 2. * gap;
                probe.depth = depth + 2. * gap;
                for &(host, rect, lo, hi) in &self.0 {
                    if g.a[2].min(g.b[2]) - reach < hi && g.a[2].max(g.b[2]) + reach > lo {
                        let obstacle = Rect { lo: rect.lo - ext, hi: rect.hi + ext };
                        if direct && obstacle.crosses(a, b) && !super::passages::passable(m, id, host, &probe) {
                            direct = false;
                        }
                        boxes.push(obstacle);
                    }
                }
                if direct {
                    boxes.clear();
                }
            }
            let axis = r.end - r.start;
            let horizontal = axis.0.abs() >= axis.1.abs();
            // If only the far joint moved, keep the original axis at that joint.
            let prefer = if !left && right { !horizontal } else { horizontal };
            let points = route(a, b, &boxes, prefer).map_err(|err| format!("№{id} · {err}"))?;
            if points.windows(2).any(|pair| pair[0].dist(pair[1]) <= TOL) {
                return Err(format!("№{id} · Недостаточно места для поворота."));
            }
            total += points.len() - 1;
            if total > MAX_POINTS {
                return Err("Слишком много участков.".into());
            }
            result.insert(id, points);
        }
        if carriers {
            super::carrier_edit::validate(m, &result)?;
        }
        Ok(result)
    }
}

fn apply(s: &mut Session, p: &Value) -> R {
    let c = "wire_edit";
    only(c, p, &["ids", "by", "end", "clearance", "expected"])?;
    let ids = ids_param(c, &s.model, p)?;
    let end = match string(c, p, "end")?.as_deref() {
        None => None,
        Some("start") => Some(true),
        Some("end") => Some(false),
        _ => return Err(bad(c, "choose start or end")),
    };
    let paths = plan(&s.model, &ids, point_req(c, p, "by")?, end, num(c, p, "clearance")?)?;
    if p.get("expected").is_some_and(|v| v != &json!(paths)) {
        return Err(bad(c, "Проект изменился. Повторите предпросмотр."));
    }
    let mut result = Vec::new();
    for (id, path) in paths {
        let original = s.model.run_of(id).ok_or("missing wire")?.clone();
        let guid = s.model.guid(id);
        let mut current = id;
        let mut offset = original.offset;
        let rise = original.end_offset.unwrap_or(offset) - offset;
        let length: f64 = path.windows(2).map(|q| q[0].dist(q[1])).sum();
        let mut previous: Option<Id> = None;
        for (i, q) in path.windows(2).enumerate() {
            let last = i + 2 == path.len();
            // Use the regular splitter to preserve line order, terminal ownership and GUIDs.
            let next = if last {
                None
            } else {
                let r = s.model.run_of(current).ok_or("missing segment")?;
                let fraction = 1. / (path.len() - i - 1) as f64;
                let at = r.start + (r.end - r.start) * fraction;
                Some(split(s, &json!({"id":current,"fraction":fraction,"to":at}))?["ids"][1].as_u64().ok_or("missing split segment")?)
            };
            let Some(Element::Wire(w)) = s.model_mut().elements.get_mut(current) else { return Err(bad(c, "missing wire")) };
            w.start = q[0];
            w.end = q[1];
            w.offset = offset;
            if !last {
                offset += rise * q[0].dist(q[1]) / length;
            }
            w.end_offset = if last { original.end_offset } else { Some(offset) };
            if path.len() > 2 {
                w.route = Some(original.route.unwrap_or(guid));
            }
            if let Some(prev) = previous {
                let m = &s.model;
                check_split_bend(m, m.elements.get(prev).ok_or("missing segment")?, m.elements.get(current).ok_or("missing segment")?)?;
            }
            result.push(current);
            previous = Some(current);
            if let Some(next) = next {
                current = next;
            }
        }
    }
    Ok(json!({"ids":result}))
}
