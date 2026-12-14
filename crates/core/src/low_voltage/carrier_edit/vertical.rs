//! A rectangular elevation change around the actual intersected solids.
use super::{Paths, commit, parts};
use crate::{
    commands::{R, edit, ids_param, num, only, string},
    engine::{Command, Session},
    geom::P2,
    low_voltage::carrier_clashes,
    model::{Element, Justify, TOL},
    view3d::{dot, solids_in, sub},
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(crate) const VERTICAL: Command = edit(
    "carrier_vertical",
    "Vertical bypass",
    &[],
    "{ids:[one carrier id|GUID],direction?:auto|up|down,clearance?:mm} Route a free horizontal carrier and its cables above or below clashes, preserving the endpoints. Auto tries the smaller rise first.",
    apply,
);

fn apply(s: &mut Session, p: &Value) -> R {
    let c = "carrier_vertical";
    only(c, p, &["ids", "direction", "clearance"])?;
    let ids = ids_param(c, &s.model, p)?;
    let [id] = ids.as_slice() else { return Err("Выберите один участок КНС.".into()) };
    let m = &s.model;
    let Some(e @ Element::CableCarrier(r)) = m.elements.get(*id) else { return Err("Выберите КНС.".into()) };
    let g = m.run_geom(e).ok_or("Нет геометрии КНС")?;
    if m.is_pinned(*id)
        || r.mount.is_some()
        || r.justify != Justify::Centre
        || g.vertical()
        || (g.a[2] - g.b[2]).abs() > 1e-6
        || g.roll.abs() > 1e-6
    {
        return Err("Нужен свободный горизонтальный участок с привязкой по центру.".into());
    }
    let gap = num(c, p, "clearance")?.unwrap_or(150.);
    if !(0.0..=100000.).contains(&gap) {
        return Err("Проверьте зазор.".into());
    }
    let hits = carrier_clashes::check(m, &ids)?;
    let obstacles: BTreeSet<_> = hits.iter().map(|h| h.obstacle).collect();
    if obstacles.is_empty() {
        return Err("Участок не пересекает строительные конструкции.".into());
    }
    let hosts: Vec<_> = obstacles.iter().filter_map(|&id| Some((id, m.elements.get(id)?))).collect();
    let axis = g.frame().0;
    let (mut a, mut b, mut low, mut high) = (g.length(), 0_f64, f64::INFINITY, f64::NEG_INFINITY);
    for solid in solids_in(m, &hosts, Some(&m.wall_index())) {
        for q in solid.triangles().into_iter().flatten() {
            let d = dot(sub(q, g.a), axis);
            a = a.min(d);
            b = b.max(d);
            low = low.min(q[2]);
            high = high.max(q[2]);
        }
    }
    let pad = gap + g.width.max(g.depth) / 2. + 50. + TOL;
    a -= pad;
    b += pad;
    if a <= TOL || b >= g.length() - TOL || b - a <= TOL {
        return Err("Между препятствием и концами не хватает места для отводов.".into());
    }
    if parts(m, &ids).iter().any(|part| part.kind == "tee" && (a - TOL..=b + TOL).contains(&dot(sub(part.at, g.a), axis))) {
        return Err("В зоне обхода расположен тройник. Разделите трассу.".into());
    }
    let at = |t| r.start + P2(axis[0], axis[1]) * t;
    let path = vec![r.start, at(a), at(a), at(b), at(b), r.end];
    let paths = Paths::from([(*id, path)]);
    super::validate(m, &paths)?;
    let up = (high - g.a[2] + g.depth / 2. + gap + 21.).max(g.depth + 50.);
    let drop = r.supports.unwrap_or_default().drop;
    let down = (low - g.a[2] - gap - (drop + 26.).max(g.depth / 2. + 10.)).min(-g.depth - 50.);
    let mut options = match string(c, p, "direction")?.as_deref().unwrap_or("auto") {
        "up" => vec![up],
        "down" => vec![down],
        "auto" => vec![up, down],
        _ => return Err("Выберите auto, up или down.".into()),
    };
    options.sort_by(|a, b| a.abs().total_cmp(&b.abs()));
    let mut errors = Vec::new();
    for dz in options {
        if !dz.is_finite() || dz.abs() <= TOL {
            continue;
        }
        let mut trial = Session::new();
        trial.model = s.model.clone();
        match commit(&mut trial, paths.clone(), &ids, None, true, Some(dz)).and_then(|v| {
            trial.model.check()?;
            Ok(v)
        }) {
            Ok(mut v) => {
                v["dz"] = json!(dz);
                v["profile"] = json!([[0., g.a[2]], [a, g.a[2]], [a, g.a[2] + dz], [b, g.a[2] + dz], [b, g.a[2]], [g.length(), g.a[2]]]);
                s.model = trial.model;
                return Ok(v);
            }
            Err(err) => errors.push(err),
        }
    }
    Err(format!("Нет свободного вертикального обхода. {}", errors.join(" ")))
}
