//! Derived carrier hardware: no independent objects to duplicate during split, copy or undo.
mod mount;
use super::carrier_edit::{Part, near, parts};
use super::support_catalogue::{Load, Span, stock};
use crate::{
    model::{Element, Id, MAX_POINTS, Model, Run, TOL},
    render::Rgb,
    runs::Geom,
    view3d::{P3, Solid, add, cross, dot, mul, sub, unit},
};
pub use mount::Mode;
use mount::{Mount, layout};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Supports {
    #[serde(default)]
    pub mode: Mode,
    pub pitch: f64,
    pub drop: f64,
}
impl Default for Supports {
    fn default() -> Self {
        Self { mode: Mode::Fixed, pitch: 1500., drop: 300. }
    }
}
pub(super) fn check(r: &Run, category: &str) -> Result<(), String> {
    if r.supports.is_some() && category != "cablecarrier" {
        return Err("Крепления применимы только к КНС.".into());
    }
    if category == "cablecarrier" {
        let cfg = r.supports.unwrap_or_default();
        if cfg.mode != Mode::Fixed
            && (r.mount.is_some()
                || r.section_roll.abs() > 1e-9
                || r.start.dist(r.end) <= TOL
                || (r.end_offset.unwrap_or(r.offset) - r.offset).abs() > TOL)
        {
            return Err("Для подбора основания выберите свободный горизонтальный участок КНС.".into());
        }
        let length = r.start.dist(r.end).hypot(r.end_offset.unwrap_or(r.offset) - r.offset);
        if !(100. ..=20000.).contains(&cfg.pitch) || !(50. ..=10000.).contains(&cfg.drop) || length / cfg.pitch > MAX_POINTS as f64 - 1. {
            return Err("Проверьте шаг (100–20000 мм), вылет (50–10000 мм) и количество креплений.".into());
        }
    }
    Ok(())
}

#[derive(Serialize)]
pub struct Row {
    pub kind: &'static str,
    pub name: String,
    pub quantity: usize,
    pub elements: Vec<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub article: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
}

// Ceiling hangers are a default only for free level trays. Conduits
// can share a suspended rail when the designer explicitly requests it.
fn supported(m: &Model, r: &Run, g: Geom) -> bool {
    super::assemblies::support(m, r).is_some()
        || (r.mount.is_none() && (g.vertical() || (!g.round && g.roll.abs() < 1e-9 && (g.a[2] - g.b[2]).abs() <= TOL)))
}

fn stations(g: Geom, cfg: Supports, nodes: &[P3], edge: f64) -> Vec<P3> {
    let length = g.length();
    let dir = g.frame().0;
    let gap = (g.width * 1.6).max(150.).min(cfg.pitch * 0.4).min(edge);
    let mut stops = vec![0., length];
    stops.extend(nodes.iter().map(|&p| dot(sub(p, g.a), dir)).filter(|&d| d > TOL && d < length - TOL));
    stops.sort_by(f64::total_cmp);
    stops.dedup_by(|a, b| (*a - *b).abs() <= TOL);
    let mut points = Vec::new();
    for w in stops.windows(2) {
        let span = w[1] - w[0];
        let n = (((span - 2. * gap) / cfg.pitch).ceil().max(0.) as usize).min(MAX_POINTS);
        for i in 0..=n {
            let d = if n == 0 { span / 2. } else { gap + (span - 2. * gap) * i as f64 / n as f64 };
            points.push(add(g.a, mul(dir, w[0] + d)));
        }
    }
    points
}

fn section(g: Geom) -> String {
    if g.round { format!("Ø{}", g.width) } else { format!("{}×{}", g.width, g.depth) }
}

fn arms(m: &Model, p: &Part) -> Vec<(Id, Geom, P3)> {
    let mut out = Vec::new();
    for &id in &p.ids {
        if let Some(g) = m.elements.get(id).and_then(|e| m.run_geom(e)) {
            for end in [g.a, g.b] {
                if !near(end, p.at) {
                    out.push((id, g, end));
                }
            }
        }
    }
    out
}

#[derive(Serialize)]
pub struct Missing {
    pub carrier: Id,
    pub at: P3,
}

fn bend_product<'a>(m: &'a Model, legs: &[(Id, Geom, P3)], at: P3) -> Option<(&'a str, &'a str)> {
    let [(a, geom_a, end_a), (b, geom_b, end_b)] = legs else { return None };
    let (a, b) = (m.run_of(*a)?, m.run_of(*b)?);
    if geom_a.round
        || geom_b.round
        || a.type_name != b.type_name
        || (end_a[2] - at[2]).abs() > TOL
        || (end_b[2] - at[2]).abs() > TOL
        || dot(unit(sub(*end_a, at)), unit(sub(*end_b, at))).abs() > 1e-6
    {
        return None;
    }
    let field = |run: &'a Run, name| run.params.get(name)?.as_str().map(str::trim).filter(|s| !s.is_empty());
    let article = field(a, "Артикул угла 90")?;
    let manufacturer = field(a, "Изготовитель угла 90")?;
    (field(b, "Артикул угла 90")? == article && field(b, "Изготовитель угла 90")? == manufacturer).then_some((article, manufacturer))
}

pub fn schedule(m: &Model, ids: &[Id]) -> Vec<Row> {
    bill(m, ids).0
}

pub fn bill(m: &Model, ids: &[Id]) -> (Vec<Row>, Vec<Missing>) {
    let (items, missing, _) = takeoff(m, ids);
    (items, missing)
}

pub fn takeoff(m: &Model, ids: &[Id]) -> (Vec<Row>, Vec<Missing>, Vec<Load>) {
    partitioned(m, ids, &BTreeMap::new())
}
pub(super) fn partitioned(m: &Model, ids: &[Id], sections: &BTreeMap<Id, String>) -> (Vec<Row>, Vec<Missing>, Vec<Load>) {
    if ids.is_empty() {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let mut missing = Vec::new();
    let defaults = stock();
    let products = if m.support_products.is_empty() { &defaults } else { &m.support_products };
    let mut loads = Vec::new();
    let mut groups = BTreeMap::new();
    let selected: BTreeSet<_> = ids.iter().copied().collect();
    let mut nodes = BTreeMap::<Id, Vec<P3>>::new();
    let mut record = |kind, name: String, qty: usize, hosts: &[Id], article: Option<&str>, manufacturer: Option<&str>| {
        let article = article.map(str::to_owned);
        let manufacturer = manufacturer.map(str::to_owned);
        let row = groups
            .entry((hosts.iter().min().and_then(|id| sections.get(id)), kind, name.clone(), article.clone(), manufacturer.clone()))
            .or_insert_with(|| Row { kind, name, quantity: 0, elements: Vec::new(), article, manufacturer });
        row.quantity += qty;
        row.elements.extend(hosts);
    };
    for p in parts(m, ids) {
        let legs = arms(m, &p);
        let mut types = p.types.clone();
        types.sort();
        types.dedup();
        let label = match p.kind {
            "bend" if legs.len() == 2 => {
                let [a, b] = [0, 1].map(|i| unit(sub(legs[i].2, p.at)));
                format!("Угол {:.0}°", (-dot(a, b)).clamp(-1., 1.).acos().to_degrees())
            }
            "tee" => "Тройник".into(),
            _ => "Переходник".into(),
        };
        for &id in &p.ids {
            nodes.entry(id).or_default().push(p.at);
        }
        let product = if p.kind == "bend" { bend_product(m, &legs, p.at) } else { None };
        let (article, manufacturer) = product.unzip();
        record(p.kind, format!("{label} · {}", types.join(" / ")), 1, &p.ids, article, manufacturer);
    }
    for id in selected {
        let Some(e @ Element::CableCarrier(r)) = m.elements.get(id) else { continue };
        let Some(g) = m.run_geom(e) else { continue };
        let cfg = super::assemblies::support(m, r).unwrap_or_default();
        if !supported(m, r, g) {
            continue;
        }
        let mounts = layout(m, g, cfg, super::assemblies::edge(m, r), &nodes.remove(&id).unwrap_or_default());
        let span = Span::new(m, id, g);
        let station = |i: usize| dot(sub(mounts[i].0, g.a), g.frame().0);
        for (i, (at, mount)) in mounts.iter().enumerate() {
            let (kind, length, label) = match mount {
                Mount::Clamp => ("clamp", cfg.drop, format!("Хомут стояка {} с кронштейном {} мм", section(g), cfg.drop)),
                Mount::Hanger(rods) => {
                    for &(d, _) in rods {
                        record("rod", format!("Шпилька подвеса {} мм", (d * 10.).round() / 10.), 1, &[id], None, None);
                    }
                    record("anchor", "Анкер подвеса".into(), 2, &[id], None, None);
                    ("rail", g.width + 100., format!("Траверса {} мм", g.width + 100.))
                }
                Mount::Console { distance, .. } => {
                    record("anchor", "Анкер консоли".into(), 2, &[id], None, None);
                    let len = distance + g.width / 2. + 25.;
                    ("console", len, format!("Консоль настенная {} мм", (len * 10.).round() / 10.))
                }
                Mount::Missing => {
                    missing.push(Missing { carrier: id, at: *at });
                    continue;
                }
            };
            let start = if i == 0 { 0. } else { (station(i - 1) + station(i)) / 2. };
            let end = if i + 1 == mounts.len() { g.length() } else { (station(i) + station(i + 1)) / 2. };
            let load = span.load(products, kind, length, *at, [start, end]);
            let name = match (kind, load.length_mm) {
                ("console", Some(mm)) => format!("Консоль настенная {mm} мм"),
                _ => label,
            };
            record(kind, name, 1, &[id], load.article.as_deref(), load.manufacturer.as_deref());
            loads.push(load);
        }
    }
    (
        groups
            .into_values()
            .map(|mut row| {
                row.elements.sort_unstable();
                row.elements.dedup();
                row
            })
            .collect(),
        missing,
        loads,
    )
}

const STEEL: Rgb = Rgb(150, 163, 175);
const JOINT: Rgb = Rgb(94, 132, 156);
const N: usize = 16;

fn body(g: Geom) -> Vec<[P3; 3]> {
    if g.round { g.tube().0 } else { g.box_triangles() }
}

fn ring(at: P3, axis: P3, normal: P3, g: Geom) -> [P3; N] {
    let u = unit(cross(normal, axis));
    let v = cross(axis, u);
    std::array::from_fn(|i| {
        let (y, x) = (std::f64::consts::TAU * i as f64 / N as f64).sin_cos();
        let k = if g.round { 0.5 } else { 0.5 / x.abs().max(y.abs()) };
        add(at, add(mul(u, x * k * (g.width + 6.)), mul(v, y * k * (g.depth + 6.))))
    })
}

fn sweep(sections: &[(P3, [P3; N])]) -> Vec<[P3; 3]> {
    let mut tris = Vec::new();
    for (k, pair) in sections.windows(2).enumerate() {
        let [(start, a), (end, b)] = [pair[0], pair[1]];
        for i in 0..N {
            let j = (i + 1) % N;
            if k == 0 {
                tris.push([start, a[j], a[i]])
            }
            tris.extend([[a[i], a[j], b[j]], [a[i], b[j], b[i]]]);
            if k + 2 == sections.len() {
                tris.push([end, b[i], b[j]])
            }
        }
    }
    tris
}

fn fitting(m: &Model, p: &Part, id: Id, g: &mut Geom, out: &mut Vec<Piece>) {
    let mut legs = arms(m, p);
    if legs.len() < 2 {
        return;
    }
    legs.sort_by(|a, b| b.1.width.total_cmp(&a.1.width).then(b.1.depth.total_cmp(&a.1.depth)));
    let (_, wide, a) = legs[0];
    let (_, small, b) = legs[legs.len() - 1];
    let at = p.at;
    let u = unit(sub(a, at));
    let v = unit(sub(b, at));
    let reach = legs.iter().map(|l| dot(sub(l.2, at), unit(sub(l.2, at))) * 0.42).fold((wide.width * 1.4).max(60.), f64::min);
    let point = |d, k| add(at, mul(d, reach * k));
    let transition = wide.width != small.width || wide.depth != small.depth || wide.round != small.round;
    let straight = dot(u, v) < -0.9999 && legs.len() == 2;
    let mut mesh = Vec::new();
    if p.kind == "bend" || (p.kind == "reducer" && straight) {
        for &(owner, _, end) in &legs {
            if owner == id {
                let to = point(unit(sub(end, at)), 1.);
                if near(at, g.a) {
                    g.a = to;
                } else if near(at, g.b) {
                    g.b = to;
                }
            }
        }
    }
    if p.ids.first() != Some(&id) {
        return;
    }
    match p.kind {
        "bend" => {
            let mut normal = unit(cross(u, v));
            if normal[2] < 0. {
                normal = mul(normal, -1.)
            }
            let a = point(u, 1.);
            let b = point(v, if transition { 0.72 } else { 1. });
            let sections: Vec<_> = (0..=12)
                .map(|i| {
                    let t = i as f64 / 12.;
                    let left = add(mul(a, 1. - t), mul(at, t));
                    let right = add(mul(at, 1. - t), mul(b, t));
                    let center = add(mul(left, 1. - t), mul(right, t));
                    let tangent = unit(sub(right, left));
                    let up = if normal[2].abs() > 0.9 { normal } else { cross(tangent, normal) };
                    (center, ring(center, tangent, up, wide))
                })
                .collect();
            mesh = sweep(&sections);
        }
        "tee" => {
            for (_, leg, end) in legs {
                mesh.extend(body(Geom {
                    a: at,
                    b: point(unit(sub(end, at)), if transition && leg.width == small.width { 0.54 } else { 1. }),
                    width: leg.width + 8.,
                    depth: leg.depth + 8.,
                    ..leg
                }));
            }
        }
        "reducer" => {
            let axis = if straight { mul(u, -1.) } else { v };
            let start = if straight { point(u, 1.) } else { point(v, if legs.len() == 3 { 0.54 } else { 0.72 }) };
            let end = point(v, 1.);
            let up = small.frame().2;
            mesh = sweep(&[(start, ring(start, axis, up, wide)), (end, ring(end, axis, up, small))]);
        }
        _ => {}
    }
    out.push(Piece { kind: p.kind, tris: mesh });
}

pub(super) struct Piece {
    pub kind: &'static str,
    pub tris: Vec<[P3; 3]>,
}

pub(crate) fn solids(m: &Model, id: Id, g: Geom, color: Rgb, out: &mut Vec<Solid>) -> bool {
    let Some(r) = m.run_of(id) else { return false };
    let fittings = parts(m, &[id]);
    if fittings.is_empty() && !supported(m, r, g) {
        return false;
    }
    for Piece { kind, tris } in assemble(m, id, r, g, fittings) {
        let color = match kind {
            "carrier" => color,
            "support" | "anchor" => STEEL,
            _ => JOINT,
        };
        if !tris.is_empty() {
            out.push(Solid::Mesh { owner: id, color, tex: 0, tris, caps: 0, round: false, cut: true, vis: 0 });
        }
    }
    true
}

pub(super) fn pieces(m: &Model, id: Id, g: Geom, scope: Option<&BTreeSet<Id>>) -> Vec<Piece> {
    let Some(r) = m.run_of(id) else { return Vec::new() };
    let mut fittings = parts(m, &[id]);
    if let Some(ids) = scope {
        for part in &mut fittings {
            part.ids.sort_by_key(|v| !ids.contains(v));
        }
    }
    assemble(m, id, r, g, fittings)
}

fn assemble(m: &Model, id: Id, r: &Run, g: Geom, fittings: Vec<Part>) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut straight = g;
    for p in &fittings {
        fitting(m, p, id, &mut straight, &mut out);
    }
    out.push(Piece { kind: "carrier", tris: body(straight) });
    if !supported(m, r, g) {
        return out;
    }
    let cfg = super::assemblies::support(m, r).unwrap_or_default();
    let nodes: Vec<_> = fittings.iter().map(|p| p.at).collect();
    let (_, side, up) = g.frame();
    for (at, mount) in layout(m, g, cfg, super::assemblies::edge(m, r), &nodes) {
        let mut beam = |kind, a, b, width, depth, round| {
            out.push(Piece { kind, tris: body(Geom { a, b, width, depth, round, roll: 0., square_ends: true }) })
        };
        match mount {
            Mount::Clamp => {
                let a = add(at, [0., 0., -16.]);
                let b = add(at, [0., 0., 16.]);
                beam("support", a, b, g.width + 10., g.depth + 10., g.round);
                let from = add(at, mul(up, g.depth / 2.));
                let to = add(from, mul(up, cfg.drop));
                beam("support", from, to, 30., 30., false);
                beam("support", to, add(to, mul(up, 8.)), 70., 90., false);
            }
            Mount::Missing => {}
            Mount::Console { direction, distance } => {
                let wall = add(at, mul(direction, distance));
                let plate = add(wall, mul(direction, -8.));
                beam("support", plate, wall, 60., 140., false);
                beam("support", add(at, mul(direction, -g.width / 2. - 25.)), plate, 32., 20., false);
                for z in [-48., 48.] {
                    let end = add(plate, [0., 0., z]);
                    beam("anchor", add(end, mul(direction, -12.)), end, 20., 20., true);
                }
            }
            Mount::Hanger(rods) => {
                let base = at;
                let edge = |k| add(base, mul(side, k));
                let half = g.width / 2. + 50.;
                beam("support", edge(-half), edge(half), 32., 20., false);
                for (k, (d, normal)) in [-1., 1.].into_iter().zip(rods) {
                    let bottom = edge((half - 22.) * k);
                    let top = add(bottom, [0., 0., d]);
                    for (kind, a, b, width) in [
                        ("support", bottom, top, 10.),
                        ("anchor", top, add(top, [0., 0., if cfg.mode == Mode::Fixed { 25. } else { -25. }]), 22.),
                    ] {
                        let mut tris = body(Geom { a, b, width, depth: width, round: true, roll: 0., square_ends: true });
                        // Cut the contact cap in the actual bearing plane, not a horizontal plane through the rod axis.
                        for p in tris.iter_mut().flatten().filter(|p| (p[2] - top[2]).abs() < 1e-6) {
                            p[2] -= dot(sub(*p, top), normal) / normal[2];
                        }
                        out.push(Piece { kind, tris });
                    }
                }
            }
        }
    }
    out
}

// Preview uses the same stations, fittings and penetration exclusions as the bill.
pub(super) fn preview_supports(m: &Model, id: Id, c: &super::assemblies::Card) -> Result<usize, String> {
    let Some(e @ Element::CableCarrier(r)) = m.elements.get(id) else { return Err("Выберите КНС.".into()) };
    let g = m.run_geom(e).ok_or("Нет геометрии КНС.")?;
    let mut cfg = r.supports.unwrap_or_default();
    if c.pitch_mm > 0 {
        cfg.pitch = f64::from(c.pitch_mm);
    }
    if g.length() > cfg.pitch * 9999. {
        return Err("Слишком много опор.".into());
    }
    let nodes: Vec<_> = parts(m, &[id]).into_iter().filter(|p| p.ids.contains(&id)).map(|p| p.at).collect();
    let stations = layout(m, g, cfg, c.edge(), &nodes);
    for (_, mount) in &stations {
        let actual = match mount {
            Mount::Missing => return Err("Нет основания для части креплений.".into()),
            Mount::Console { distance, .. } => {
                if c.arm_mm().is_some_and(|len| distance + g.width / 2. > f64::from(len)) {
                    return Err("Вылета кронштейна недостаточно для расстояния от стены.".into());
                }
                "console"
            }
            Mount::Hanger(_) => "rail",
            Mount::Clamp => "clamp",
        };
        if c.support_kind().is_some_and(|kind| kind != actual) {
            return Err("Тип опоры не соответствует расположению трассы.".into());
        }
    }
    if stations.is_empty() {
        return Err("Нет мест для установки креплений.".into());
    }
    Ok(stations.len())
}
