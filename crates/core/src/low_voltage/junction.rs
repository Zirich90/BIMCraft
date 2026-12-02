//! A deliberate equipment connection between separate cable routes.
use super::lines::{route_head, wire_connect};
use crate::commands::{R, bad, edit, element_id, only, split};
use crate::engine::{Command, Session};
use crate::model::{Element, Id, Model, TOL};
use crate::view3d::{add, dot, mul, sub};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const CMD: &str = "wire_tee";
const FAMILY: &str = "Распаячная коробка";
pub(crate) const WIRE_TEE: Command = edit(
    CMD,
    "Cable Tee",
    &[],
    "{main: wire id|GUID, branch: wire id|GUID} connect the nearest end of the branch to the trunk, splitting it and placing or reusing its junction box",
    tee,
);

pub(super) fn snapped_tee(s: &mut Session, main: &Value, branch: &Value) -> R {
    let geometry = |value| {
        let id = element_id(CMD, &s.model, value)?;
        s.model.elements.get(id).and_then(|e| s.model.run_geom(e)).ok_or_else(|| bad(CMD, "missing cable axis"))
    };
    let trunk = geometry(main)?;
    let tip = geometry(branch)?.b;
    let d = sub(trunk.b, trunk.a);
    let t = (dot(sub(tip, trunk.a), d) / dot(d, d)).clamp(0.0, 1.0);
    let gap = sub(tip, add(trunk.a, mul(d, t)));
    if dot(gap, gap) > TOL * TOL {
        return Err(bad(CMD, "the cable end must snap to the trunk axis"));
    }
    tee(s, &json!({"main":main,"branch":branch}))
}

fn tee(s: &mut Session, p: &Value) -> R {
    only(CMD, p, &["main", "branch"])?;
    let m = &s.model;
    let wire = |key| {
        let id = element_id(CMD, m, &p[key])?;
        let Some(e @ Element::Wire(w)) = m.elements.get(id) else { return Err(bad(CMD, "select two cable segments")) };
        if w.feeder.is_some() || m.is_pinned(id) {
            return Err(bad(CMD, "select editable main cable segments"));
        }
        Ok((id, w, m.run_geom(e).ok_or_else(|| bad(CMD, "missing cable axis"))?))
    };
    let (main, trunk, axis) = wire("main")?;
    let (branch, spur, leg) = wire("branch")?;
    if trunk.level != spur.level || route_head(m, m.guid(main)) == route_head(m, m.guid(branch)) {
        return Err(bad(CMD, "select separate routes on one storey"));
    }
    super::ports::tee_hint(m, main, Some(branch), None).map_err(|e| bad(CMD, e))?;
    let direction = sub(axis.b, axis.a);
    let branch_axis = sub(leg.b, leg.a);
    let dist2 = |a, b| {
        let d = sub(a, b);
        dot(d, d)
    };
    let project = |end| {
        let fraction = dot(sub(end, axis.a), direction) / dot(direction, direction);
        let point = add(axis.a, mul(direction, fraction.clamp(0.0, 1.0)));
        (dist2(end, point), fraction, point)
    };
    let (a, b) = (project(leg.a), project(leg.b));
    if (a.0.sqrt() - b.0.sqrt()).abs() <= TOL {
        return Err(bad(CMD, "the branch must have one end pointing towards the trunk"));
    }
    let (end, (_, fraction, point), tip) = if a.0 < b.0 { (0, a, leg.a) } else { (1, b, leg.b) };
    if !(0.0..=1.0).contains(&fraction) || dot(sub(point, tip), branch_axis) * (if end == 0 { -1.0 } else { 1.0 }) < -TOL * leg.length() {
        return Err(bad(CMD, "the end must approach the trunk from one side"));
    }
    let branch_head = route_head(m, m.guid(branch));
    if super::route_members(m, branch_head)
        .into_iter()
        .filter(|&g| g != m.guid(branch))
        .filter_map(|g| m.run_geom(m.elements.get(g)?))
        .any(|g| dist2(tip, g.a).min(dist2(tip, g.b)) <= TOL * TOL)
    {
        return Err(bad(CMD, "select a free end segment of the branch"));
    }
    let existing = trunk.connections.iter().find_map(|link| {
        let Element::Component(box_) = m.elements.get(link.device)? else { return None };
        (box_.automatic_junction && dist2(point, m.fixed_wire_contact(box_, link.point)) <= TOL * TOL)
            .then(|| m.elements.id(link.device))
            .flatten()
    });
    let level = trunk.level;
    let elevation = m.elevation(level);
    let (box_id, continuation) = if let Some(box_id) = existing {
        (box_id, None)
    } else {
        if fraction.min(1.0 - fraction) * axis.length() <= TOL {
            return Err(bad(CMD, "choose an interior point of the trunk for a new tee"));
        }
        if !m.families.contains_key(FAMILY) {
            crate::commands::family(
                s,
                &json!({"name":FAMILY,"category":"equipment","types":{"100 × 100":{}},
                "forms":[{"profile":[[-50,-50],[50,-50],[50,50],[-50,50]],"from":-25,"to":25}],
                "symbols":[{"line":[[-50,-50],[50,-50]]},{"line":[[50,-50],[50,50]]},{"line":[[50,50],[-50,50]]},{"line":[[-50,50],[-50,-50]]}]}),
            )?;
        }
        let placed =
            crate::commands::component(s, &json!({"family":FAMILY,"at":[point[0],point[1]],"offset":point[2]-elevation,"level":level}))?;
        let id = element_id(CMD, &s.model, &placed["id"])?;
        if let Some(Element::Component(box_)) = s.model_mut().elements.get_mut(id) {
            box_.automatic_junction = true;
        }
        // Connecting before splitting keeps both pieces in the same journal route.
        wire_connect(s, &json!({"wire":main,"device":id,"point":[0,0,0],"end":1}))?;
        let cut = split(s, &json!({"id":main,"fraction":fraction}))?;
        let next = element_id(CMD, &s.model, &cut["ids"][1])?;
        for (wire, end) in [(main, 1), (next, 0)] {
            if !s
                .model
                .elements
                .get(wire)
                .and_then(Element::run)
                .is_some_and(|r| r.connections.iter().any(|c| c.device == s.model.guid(id)))
            {
                wire_connect(s, &json!({"wire":wire,"device":id,"point":[0,0,0],"end":end}))?;
            }
        }
        (id, Some(next))
    };
    wire_connect(s, &json!({"wire":branch,"device":box_id,"point":[0,0,0],"end":end}))?;
    Ok(json!({"box":box_id,"main":main,"continuation":continuation,"branch":branch}))
}

/// Only reconsider boxes whose connected route is being removed. Unrelated components and manually placed boxes stay.
pub(crate) fn expand_deletion(m: &Model, ids: &mut Vec<Id>) {
    let gone: BTreeSet<_> = ids.iter().map(|&id| m.guid(id)).collect();
    let lookup = m.lookup();
    let mut affected = BTreeSet::new();
    for &id in ids.iter() {
        if matches!(m.elements.get(id), Some(Element::Wire(_))) {
            let route = m.guid(id);
            for member in lookup
                .referrers(&route)
                .filter(|&id| matches!(m.elements.get(id),Some(Element::Wire(w)) if w.route==Some(route)))
                .map(|id| m.guid(id))
                .chain([route])
            {
                if let Some(Element::Wire(piece)) = m.elements.get(member) {
                    affected.extend(piece.connections.iter().map(|c| c.device));
                }
            }
        }
    }
    for g in affected {
        if gone.contains(&g) || !matches!(m.elements.get(g),Some(Element::Component(c)) if c.automatic_junction) {
            continue;
        }
        let mut routes = BTreeSet::new();
        let mut other_use = false;
        for id in lookup.referrers(&g) {
            if gone.contains(&m.guid(id)) {
                continue;
            }
            match m.elements.get(id) {
                Some(Element::Wire(w)) if w.feeder.is_none() && w.connections.iter().any(|c| c.device == g) => {
                    let head = route_head(m, m.guid(id));
                    if !gone.contains(&head) {
                        routes.insert(head);
                    }
                }
                Some(e) if e.run().and_then(|r| r.feeder.as_ref()).is_some_and(|f| f.device == g) => {}
                _ => other_use = true,
            }
        }
        if !other_use
            && routes.len() < 2
            && let Some(id) = m.elements.id(g)
            && !m.is_pinned(id)
        {
            ids.push(id);
        }
    }
}
