//! Horizontal 19-inch guides. The actual wire legs drive both the journal and the cord schedule.
use super::{Element, Guid, Id, Layout, Model, P2, component, front, members};
use crate::{
    low_voltage::sks::{self, Endpoint, Link},
    view3d::P3,
};

pub const FAMILY: &str = "Cable organizer";
pub const RU: &str = "Кабельный организатор";
pub fn is_guide(name: &str) -> bool {
    matches!(name, FAMILY | RU)
}

fn guides(m: &Model) -> impl Iterator<Item = (Guid, Guid, u16, u16)> + '_ {
    m.elements.with_guids().filter_map(|(_, g, e)| {
        let Element::Component(c) = e else { return None };
        let Layout::Member { cabinet, slot, span, .. } = c.rack? else { return None };
        is_guide(&c.family).then_some((g, cabinet, slot, span))
    })
}
pub(super) fn changed(m: &Model, before: &Model) -> bool {
    guides(m).ne(guides(before))
}

pub(crate) struct Path {
    pub points: Vec<P3>,
    pub locals: [P3; 2],
    guide: Option<(Id, f32)>,
}
fn distance(a: P3, b: P3) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}
pub(crate) fn path(m: &Model, ends: [Endpoint; 2]) -> Option<Path> {
    if !front::direct(m, ends[0], ends[1]) {
        return None;
    }
    let contact = |e: Endpoint| {
        let c = component(m, e.device).ok()?;
        let local = front::contact(m, c, e.device, e.port)?;
        Some((local, m.fixed_wire_contact(c, local)))
    };
    let (first, a) = contact(ends[0])?;
    let (last, b) = contact(ends[1])?;
    let Layout::Member { cabinet, .. } = component(m, ends[0].device).ok()?.rack? else { return None };
    let mut best = f64::INFINITY;
    let mut path = Path { points: vec![a, b], locals: [first, last], guide: None };
    for (id, c, _, slot, span) in members(m, cabinet) {
        if !is_guide(&c.family) {
            continue;
        }
        let [lo, hi] = super::bounds(m, c).ok()?;
        // Follow the retaining bar just in front of the common mounting plane.
        let z = m.fixed_wire_contact(c, [0., lo[1], (lo[2] + hi[2]) / 2.])[2];
        let (sin, cos) = c.angle.to_radians().sin_cos();
        let bend = |p: P3| [p[0] + 15. * sin, p[1] - 15. * cos, z];
        let (u, v) = (bend(a), bend(b));
        let length = distance(a, u) + distance(u, v) + distance(v, b);
        if length < best {
            best = length;
            path.points = if distance(u, v) < 1. { vec![a, u, b] } else { vec![a, u, v, b] };
            path.guide = Some((id, f32::from(slot) + f32::from(span - 1) / 2.));
        }
    }
    Some(path)
}

// A user-shaped cable or a route on a carrier must not be overwritten when a rack changes.
fn matches_path(m: &Model, segments: &[Guid], path: &Path) -> bool {
    segments.len() + 1 == path.points.len()
        && segments.iter().zip(path.points.windows(2)).all(|(&g, p)| {
            let Some(Element::Wire(w)) = m.elements.get(g) else { return false };
            let base = m.elevation(w.level);
            distance([w.start.0, w.start.1, base + w.offset], p[0]) < 0.01
                && distance([w.end.0, w.end.1, base + w.end_offset.unwrap_or(w.offset)], p[1]) < 0.01
        })
}
pub fn guide(m: &Model, link: &Link) -> Option<(Id, f32)> {
    if !link.routed {
        return None;
    }
    let Element::ElectricalLine(line) = m.elements.get(link.id)? else { return None };
    if line.segments.len() < 2 {
        return None;
    }
    let path = path(m, link.ends)?;
    path.guide.filter(|_| matches_path(m, &line.segments, &path))
}

pub(super) fn follow(m: &mut Model, before: &Model) -> Result<(), String> {
    for link in sks::links(m) {
        if !link.routed {
            continue;
        }
        let Some(new) = path(m, link.ends) else { continue };
        let Some(Element::ElectricalLine(line)) = m.elements.get(link.id) else { continue };
        let mut segments = line.segments.clone();
        let Some(&head) = segments.first() else { continue };
        if matches_path(m, &segments, &new) {
            continue;
        }
        if segments.len() > 1 && !path(before, link.ends).is_some_and(|old| old.guide.is_some() && matches_path(m, &segments, &old)) {
            continue;
        }
        let mut runs = Vec::new();
        for &g in &segments {
            if let Some(Element::Wire(w)) = m.elements.get(g) {
                runs.push(w.clone());
            }
        }
        if runs.len() != segments.len()
            || runs.iter().any(|w| {
                w.carrier.is_some()
                    || w.mount.is_some()
                    || w.feeder.is_some()
                    || w.connections.iter().any(|c| c.carrier.is_some() || c.landing.is_some() || c.dynamic || c.surface.is_some())
            })
        {
            continue;
        }
        let ends = runs.iter().flat_map(|w| w.connections.iter().cloned()).collect::<Vec<_>>();
        if ends.len() != 2 {
            continue;
        }
        let Some(mut first) = ends.iter().find(|v| v.end == 0).cloned() else { continue };
        let Some(mut last) = ends.iter().find(|v| v.end == 1).cloned() else { continue };
        if first.device != m.guid(link.ends[0].device) || last.device != m.guid(link.ends[1].device) {
            continue;
        }
        if segments.iter().filter_map(|g| m.elements.id(*g)).any(|id| m.is_pinned(id)) {
            return Err("Patch cord is pinned".into());
        }
        [first.point, last.point] = new.locals;
        let count = new.points.len() - 1;
        for (i, p) in new.points.windows(2).enumerate() {
            let mut leg = runs.get(i).unwrap_or(&runs[0]).clone();
            let z = m.elevation(leg.level);
            leg.connections.clear();
            if i == 0 {
                leg.connections.push(first.clone())
            }
            if i + 1 == count {
                leg.connections.push(last.clone())
            }
            leg.route = (count > 1).then_some(head);
            leg.start = P2(p[0][0], p[0][1]);
            leg.end = P2(p[1][0], p[1][1]);
            leg.offset = p[0][2] - z;
            leg.end_offset = Some(p[1][2] - z);
            if let Some(g) = segments.get(i) {
                let id = m.elements.id(*g).ok_or("Missing patch segment")?;
                m.elements.insert(id, Element::Wire(leg));
            } else {
                let id = m.insert(Element::Wire(leg));
                segments.push(m.guid(id));
            }
        }
        for g in segments.drain(count..) {
            if let Some(id) = m.elements.id(g) {
                m.elements.remove(id);
            }
        }
        if let Some(Element::ElectricalLine(line)) = m.elements.get_mut(link.id) {
            line.segments = segments;
        }
    }
    Ok(())
}

/// Spread overlapping leads inside the guide on elevations only. Physical lengths use its centreline.
pub fn lanes<'a>(m: &Model, links: impl Iterator<Item = &'a Link>) -> std::collections::BTreeMap<Id, f32> {
    use std::collections::BTreeMap;
    let mut groups = BTreeMap::new();
    for link in links {
        if let Some((id, slot)) = guide(m, link) {
            groups.entry(id).or_insert_with(|| (slot, Vec::new())).1.push(link.id);
        }
    }
    let mut result = BTreeMap::new();
    for (slot, ids) in groups.into_values() {
        let count = ids.len() as f32;
        for (i, id) in ids.into_iter().enumerate() {
            result.insert(id, slot + 0.58 * ((i as f32 + 0.5) / count - 0.5));
        }
    }
    result
}
