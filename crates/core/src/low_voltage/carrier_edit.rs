//! Carrier joints are derived from physical axes. No separate fitting elements can go stale.
mod vertical;
use super::orthogonal::{Obstacles, Paths};
use crate::{
    commands::{R, bad, edit, flag, ids_param, modify, num, only, other, point_req, split, string},
    engine::{Command, Session},
    model::{Element, Id, Model, TOL},
    runs::Geom,
    view3d::{P3, add, dot, mul, sub, unit},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
pub(crate) use vertical::VERTICAL;

pub(crate) const EDIT: Command = edit(
    "carrier_edit",
    "Edit carrier with cables",
    &[],
    "{ids:[carrier id|GUID,…],by:[dx,dy],end?:start|end,clearance?:mm,type?:carrier type,expected?:paths,bypass?:bool} For a verified bypass supply by:[0,0], clearance and bypass:true. Move joined carriers with their cables. Resize only selected members. Return fittings and peak capacity used per resulting segment.",
    apply,
);
pub(crate) const PARTS: Command = other(
    "carrier_parts",
    "Carrier fittings",
    "{} list physical elbows, tees and section transitions and peak capacity used per carrier",
    report,
);

pub(super) fn near(a: P3, b: P3) -> bool {
    let d = sub(a, b);
    dot(d, d) <= TOL * TOL
}
pub(super) fn on_axis(p: P3, g: &Geom) -> bool {
    let v = sub(g.b, g.a);
    near(p, add(g.a, mul(v, (dot(sub(p, g.a), v) / dot(v, v)).clamp(0., 1.))))
}

#[derive(Serialize, Clone, Debug)]
pub struct Part {
    pub kind: &'static str,
    pub at: P3,
    pub ids: Vec<Id>,
    pub types: Vec<String>,
}

// Test only nodes with an actual end. Two passing runs never create a fitting.
pub fn parts(m: &Model, scope: &[Id]) -> Vec<Part> {
    let runs: Vec<_> = m
        .elements
        .iter()
        .filter_map(|(&id, e)| {
            let Element::CableCarrier(r) = e else { return None };
            if !r.join {
                return None;
            }
            Some((id, m.run_geom(e)?, r.type_name.as_str()))
        })
        .collect();
    let mut nodes: Vec<_> = runs.iter().flat_map(|(_, g, _)| [g.a, g.b]).collect();
    nodes.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])).then(a[2].total_cmp(&b[2])));
    let mut seen: Vec<P3> = Vec::new();
    let mut result = Vec::new();
    let selected: BTreeSet<_> = scope.iter().copied().collect();
    // When inspecting a single run, retain only endpoints along that run.
    if !selected.is_empty() && selected.len() < runs.len() / 2 {
        let focus: Vec<_> = runs.iter().filter(|(id, _, _)| selected.contains(id)).map(|(_, g, _)| g).collect();
        nodes.retain(|p| focus.iter().any(|g| on_axis(*p, g)));
    }
    nodes.dedup();
    let mut arms = vec![Vec::new(); nodes.len()];
    for &(id, g, name) in &runs {
        let lo = nodes.partition_point(|p| p[0] < g.a[0].min(g.b[0]) - TOL);
        let hi = nodes.partition_point(|p| p[0] <= g.a[0].max(g.b[0]) + TOL);
        for (p, list) in nodes[lo..hi].iter().zip(&mut arms[lo..hi]) {
            if !on_axis(*p, &g) {
                continue;
            }
            for q in [g.a, g.b] {
                if !near(*p, q) {
                    list.push((id, unit(sub(q, *p)), (g.width, g.depth, g.round), name));
                }
            }
        }
    }
    for (at, legs) in nodes.into_iter().zip(arms) {
        if !(2..=3).contains(&legs.len()) || (!selected.is_empty() && !legs.iter().any(|l| selected.contains(&l.0))) {
            continue;
        }
        if seen.iter().rev().take_while(|p| at[0] - p[0] <= TOL).any(|&p| near(p, at)) {
            continue;
        }
        seen.push(at);
        let ids: BTreeSet<_> = legs.iter().map(|l| l.0).collect();
        if ids.len() < 2 {
            continue;
        }
        let mut emit = |kind| {
            result.push(Part {
                kind,
                at,
                ids: ids.iter().copied().collect(),
                types: ids.iter().filter_map(|id| legs.iter().find(|l| l.0 == *id).map(|l| l.3.to_owned())).collect(),
            })
        };
        let cosine = dot(legs[0].1, legs[1].1);
        if legs.len() == 3 {
            if !(0..3).any(|i| dot(legs[i].1, legs[(i + 1) % 3].1) < -0.9999 && dot(legs[i].1, legs[(i + 2) % 3].1).abs() < 0.9999) {
                continue;
            }
            emit("tee");
        } else if cosine > 0.9999 {
            continue;
        } else if cosine > -0.9999 {
            emit("bend");
        }
        if legs.iter().any(|l| l.2 != legs[0].2) {
            emit("reducer");
        }
    }
    result
}

pub(super) fn validate(m: &Model, paths: &Paths) -> Result<(), String> {
    for (&id, e) in m.elements.iter() {
        let Element::Wire(w) = e else { continue };
        let Some(host) = w.carrier.and_then(|g| m.elements.id(g)).filter(|h| paths.contains_key(h)) else { continue };
        if m.is_pinned(id) {
            return Err(format!("Кабель №{id} закреплён."));
        }
        if paths[&host].len() > 2 && (w.feeder.is_some() || w.source.is_some() || !w.devices.is_empty()) {
            return Err(format!("Кабель №{id} нельзя разделить в месте поворота."));
        }
    }
    Ok(())
}

pub fn capacity_used(m: &Model, id: Id, peak: f64, name: &str) -> Result<f64, String> {
    let settings = m.carrier_settings.as_ref();
    let profile = settings.map(|s| s.profile).unwrap_or_default();
    let area = m.carrier_capacity(name, profile, settings.map_or(100., |s| s.fill_percent))?;
    if area <= 0. {
        return Err(format!("КНС №{id} · Нет доступного сечения."));
    }
    Ok(100. * peak / area)
}

fn summary(m: &Model, ids: &[Id], strict: bool) -> R {
    let peaks = m.carrier_sections();
    let envelopes = m.carrier_envelopes();
    let profile = m.carrier_settings.as_ref().map(|s| s.profile).unwrap_or_default();
    let mut fill = Vec::new();
    for &id in ids {
        let Some(Element::CableCarrier(r)) = m.elements.get(id) else { return Err("Нет участка КНС".into()) };
        let g = m.guid(id);
        let peak = peaks.get(&g).copied().unwrap_or_default();
        let used = capacity_used(m, id, peak, &r.type_name);
        if strict {
            let percent = used.as_ref().map_err(Clone::clone)?;
            if *percent > 100. + 1e-8
                || !m.carrier_type_fits(&r.type_name, envelopes.get(&g).copied().unwrap_or_default(), profile)
                || !m.carrier_compartments_fit(&r.type_name, r, profile)
            {
                return Err(format!("КНС №{id} · Кабели не помещаются. Выберите большее сечение."));
            }
        }
        fill.push(json!({"id":id,"peak_mm2":peak,"capacity_used_percent":used.ok()}));
    }
    Ok(json!({"ids":ids,"parts":parts(m,ids),"fill":fill}))
}

fn report(s: &mut Session, p: &Value) -> R {
    only("carrier_parts", p, &[])?;
    let ids: Vec<_> = s.model.elements.iter().filter_map(|(&id, e)| matches!(e, Element::CableCarrier(_)).then_some(id)).collect();
    let mut reply = summary(&s.model, &ids, false)?;
    let (items, missing, loads) = super::hardware::takeoff(&s.model, &ids);
    reply["accessories"] = json!(items);
    reply["unsupported"] = json!(missing);
    reply["loads"] = json!(loads);
    Ok(reply)
}

fn apply(s: &mut Session, p: &Value) -> R {
    let c = "carrier_edit";
    only(c, p, &["ids", "by", "end", "clearance", "type", "expected", "bypass"])?;
    let ids = ids_param(c, &s.model, p)?;
    let end = match string(c, p, "end")?.as_deref() {
        None => None,
        Some("start") => Some(true),
        Some("end") => Some(false),
        _ => return Err(bad(c, "choose start or end")),
    };
    let name = string(c, p, "type")?;
    let clearance = num(c, p, "clearance")?;
    let bypass = flag(c, p, "bypass")?;
    let by = point_req(c, p, "by")?;
    if bypass && (by.length() > 0. || end.is_some() || clearance.is_none()) {
        return Err(bad(c, "Для обхода сохраните концы участка и укажите зазор."));
    }
    let obstacles = clearance.map(|_| Obstacles::collect(&s.model)).unwrap_or_default();
    let paths = obstacles.carrier_paths(&s.model, &ids, by, end, clearance, name.as_deref())?;
    if p.get("expected").is_some_and(|v| v != &json!(paths)) {
        return Err(bad(c, "Повторите предпросмотр."));
    }
    if bypass {
        for node in parts(&s.model, &ids).into_iter().filter(|p| p.kind == "tee") {
            let pt = crate::geom::P2(node.at[0], node.at[1]);
            for id in node.ids {
                if let Some(path) = paths.get(&id)
                    && !path.windows(2).any(|w| crate::geom::dist_to_segment(pt, w[0], w[1]) <= TOL)
                {
                    return Err("Обход разорвёт тройник. Разделите участок в точке ответвления.".into());
                }
            }
        }
    }
    commit(s, paths, &ids, name, bypass, None)
}

fn commit(s: &mut Session, paths: Paths, ids: &[Id], name: Option<String>, bypass: bool, rise: Option<f64>) -> R {
    let mut result = Vec::new();
    let mut changes = Vec::new();
    for (id, path) in paths {
        let r = s.model.run_of(id).ok_or("Нет участка КНС")?;
        let resize = name.as_ref().filter(|n| ids.contains(&id) && **n != r.type_name);
        if resize.is_some() && r.size_locked {
            return Err(format!("КНС №{id} · Размер зафиксирован."));
        }
        let mut current = id;
        let mut lengths: Vec<_> = path.windows(2).map(|w| w[0].dist(w[1])).collect();
        let offset = r.offset;
        if let Some(dz) = rise {
            let middle = lengths[2];
            let ratio = middle / (middle + 2. * dz.abs());
            lengths[1] = dz.abs() * ratio;
            lengths[2] = middle * ratio;
            lengths[3] = lengths[1];
        } else if bypass {
            // Keep entries on unchanged straight spans fixed. Only redistribute
            // the cable between the departure and return of each detour.
            let mut from = 0;
            for to in 1..path.len() {
                if crate::geom::dist_to_segment(path[to], r.start, r.end) > 1e-6 {
                    continue;
                }
                if to > from + 1 {
                    let factor = path[from].dist(path[to]) / lengths[from..to].iter().sum::<f64>();
                    for length in &mut lengths[from..to] {
                        *length *= factor;
                    }
                }
                from = to;
            }
        }
        let mut remaining: f64 = lengths.iter().sum();
        for (i, (q, length)) in path.windows(2).zip(lengths).enumerate() {
            let next = if i + 2 < path.len() {
                Some(split(s, &json!({"id":current,"fraction":length/remaining}))?["ids"][1].as_u64().ok_or("Нет второй части КНС")?)
            } else {
                None
            };
            let mut change = json!({"id":current,"start":q[0],"end":q[1]});
            if let Some(dz) = rise {
                let heights = [0., 0., dz, dz, 0., 0.];
                change["offset"] = json!(offset + heights[i]);
                change["end_offset"] = json!(offset + heights[i + 1]);
                if i == 1 || i == 3 {
                    change["supports"] = Value::Null;
                }
            }
            if let Some(n) = resize {
                change["type"] = json!(n);
            }
            changes.push(change);
            result.push(current);
            remaining -= length;
            if let Some(n) = next {
                current = n;
            }
        }
    }
    // Capture the straight, already split runs so a tail follows the last piece,
    // even when the original cable now spans several new carrier segments.
    let before = s.model.clone();
    let hosts: BTreeSet<_> = result.iter().map(|&id| before.guid(id)).collect();
    let cables: Vec<_> = before
        .elements
        .iter()
        .filter_map(|(&id, e)| matches!(e,Element::Wire(w) if w.carrier.is_some_and(|h|hosts.contains(&h))).then_some(id))
        .collect();
    for change in changes {
        modify(s, &change)?;
    }
    super::wire_geometry::move_route_joints(&before, s.model_mut(), &cables)?;
    if bypass {
        if let Some(hit) = super::carrier_clashes::check(&s.model, &result)?.first() {
            return Err(format!("Осталось пересечение с №{}. Измените зазор или крепления.", hit.obstacle));
        }
        let missing = super::hardware::bill(&s.model, &result).1;
        if !missing.is_empty() {
            return Err(format!("После обхода без основания останется опор: {}. Проверьте монтаж.", missing.len()));
        }
    }
    summary(&s.model, &result, true)
}
