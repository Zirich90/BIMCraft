//! Check the physical meshes, including trimmed bends and separate suspension rods.
use super::hardware;
use crate::{
    commands::{R, ids_param, only, other},
    engine::{Command, Session},
    model::{Element, Id, MAX_POINTS, Model},
    view3d::{P3, add, dot, mul, ray_triangle, solids_in, sub, tri_box, unit},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(crate) const COMMAND: Command = other(
    "carrier_clashes",
    "Check carrier clashes",
    "{ids?:[carrier id|GUID,…]} check carriers, fittings and supports against local architectural solids; omit ids for the whole project. Contact alone and anchors entering slabs are ignored.",
    report,
);

#[derive(Clone, Debug, Serialize)]
pub struct Hit {
    pub carrier: Id,
    pub obstacle: Id,
    pub kind: &'static str,
    pub at: P3,
}

type Tri = [P3; 3];
const EPS: f64 = 0.01;

struct Shell {
    tris: Vec<Tri>,
    lo: P3,
    hi: P3,
}
impl Shell {
    fn new(tris: Vec<Tri>) -> Self {
        let (lo, hi) = tri_box(&tris);
        Self { tris, lo, hi }
    }
    // Count distinct intersections so a shared triangle edge is one crossing.
    fn inside(&self, p: P3) -> bool {
        if (0..3).any(|i| p[i] <= self.lo[i] + EPS || p[i] >= self.hi[i] - EPS) {
            return false;
        }
        let ray = unit([1., 0.371, 0.583]);
        let mut hits = Vec::new();
        for &tri in &self.tris {
            if let Some((d, _)) = ray_triangle(tri, p, ray) {
                if d.abs() < EPS {
                    return false;
                }
                if d > 0. {
                    hits.push(d)
                }
            }
        }
        hits.sort_by(f64::total_cmp);
        hits.dedup_by(|a, b| (*a - *b).abs() < EPS);
        hits.len() % 2 == 1
    }
    fn penetration(&self, other: &Shell) -> Option<P3> {
        for &[a, b, c] in &self.tris {
            for (start, end) in [(a, b), (b, c), (c, a)] {
                if (0..3).any(|i| start[i].max(end[i]) <= other.lo[i] + EPS || start[i].min(end[i]) >= other.hi[i] - EPS) {
                    continue;
                }
                if other.inside(start) {
                    return Some(start);
                }
                let v = sub(end, start);
                let len = dot(v, v).sqrt();
                if len <= EPS {
                    continue;
                }
                let dir = unit(v);
                for &tri in &other.tris {
                    if let Some((d, _)) = ray_triangle(tri, start, dir)
                        && d >= 0.
                        && d <= len
                    {
                        for t in [d + 2. * EPS, d - 2. * EPS] {
                            let p = add(start, mul(dir, t));
                            if t > 0. && t < len && other.inside(p) {
                                return Some(p);
                            }
                        }
                    }
                }
            }
        }
        None
    }
    fn hit(&self, b: &Shell) -> Option<P3> {
        if (0..3).any(|i| self.hi[i].min(b.hi[i]) - self.lo[i].max(b.lo[i]) <= EPS) {
            return None;
        }
        let middle = std::array::from_fn(|i| (self.hi[i].min(b.hi[i]) + self.lo[i].max(b.lo[i])) / 2.);
        if self.inside(middle) && b.inside(middle) {
            return Some(middle);
        }
        self.penetration(b).or_else(|| b.penetration(self))
    }
}

pub fn check(m: &Model, ids: &[Id]) -> Result<Vec<Hit>, String> {
    let scope: BTreeSet<_> = ids.iter().copied().collect();
    if scope.iter().any(|&id| !matches!(m.elements.get(id), Some(Element::CableCarrier(_)))) {
        return Err("Выберите участки КНС.".into());
    }
    inspect(m, scope)
}

/// Check the same architectural solids for a tentative free cable or loaded carrier.
pub fn check_runs(m: &Model, ids: &[Id]) -> Result<Vec<Hit>, String> {
    if ids.iter().any(|&id| !matches!(m.elements.get(id), Some(Element::Wire(_) | Element::CableCarrier(_)))) {
        return Err("Выберите кабель или КНС.".into());
    }
    inspect(m, ids.iter().copied().collect())
}

fn inspect(m: &Model, scope: BTreeSet<Id>) -> Result<Vec<Hit>, String> {
    if scope.is_empty() {
        return Ok(Vec::new());
    }
    let obstacles: Vec<_> = m
        .elements
        .iter()
        .filter_map(|(&id, e)| {
            matches!(
                e,
                Element::Wall(_)
                    | Element::Floor(_)
                    | Element::Ceiling(_)
                    | Element::Roof(_)
                    | Element::Beam(_)
                    | Element::Column(_)
                    | Element::StructuralColumn(_)
            )
            .then_some((id, e))
        })
        .collect();
    if obstacles.is_empty() {
        return Ok(Vec::new());
    }
    let solids: Vec<_> =
        solids_in(m, &obstacles, Some(&m.wall_index())).into_iter().map(|s| (s.owner(), Shell::new(s.triangles()))).collect();
    let mut hits = Vec::new();
    let mut seen = BTreeSet::new();
    for &carrier in &scope {
        let g = m.elements.get(carrier).and_then(|e| m.run_geom(e)).ok_or("Нет геометрии КНС")?;
        let pieces = if matches!(m.elements.get(carrier), Some(Element::Wire(_))) {
            vec![hardware::Piece { kind: "wire", tris: if g.round { g.tube().0 } else { g.box_triangles() } }]
        } else {
            hardware::pieces(m, carrier, g, Some(&scope))
        };
        for piece in pieces {
            let shape = Shell::new(piece.tris);
            let kind = piece.kind;
            for (id, solid) in &solids {
                if seen.contains(&(carrier, *id, kind))
                    || (kind == "anchor" && matches!(m.elements.get(*id), Some(Element::Floor(_) | Element::Ceiling(_) | Element::Roof(_))))
                {
                    continue;
                }
                if let Some(at) = shape.hit(solid) {
                    if hits.len() >= MAX_POINTS {
                        return Err("Слишком много пересечений. Выберите меньше участков.".into());
                    }
                    seen.insert((carrier, *id, kind));
                    hits.push(Hit { carrier, obstacle: *id, kind, at });
                }
            }
        }
    }
    Ok(hits)
}

fn report(s: &mut Session, p: &Value) -> R {
    let c = "carrier_clashes";
    only(c, p, &["ids"])?;
    let ids = if p.get("ids").is_some() { ids_param(c, &s.model, p)? } else { s.model.rare("cablecarrier") };
    Ok(json!({"hits":check(&s.model,&ids)?}))
}

pub(super) fn clear(m: &Model, host: Id, g: &crate::runs::Geom) -> bool {
    let Some(e) = m.elements.get(host) else { return false };
    let probe = Shell::new(if g.round { g.tube().0 } else { g.box_triangles() });
    solids_in(m, &[(host, e)], Some(&m.wall_index())).into_iter().all(|s| probe.hit(&Shell::new(s.triangles())).is_none())
}
