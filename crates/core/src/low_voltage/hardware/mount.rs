//! The bill, clash review and mesh consume the same station decisions.
use super::{Geom, Model, P3, Supports, add, mul, stations};
use crate::{
    model::Element,
    view3d::{dot, ray_triangle, solids_in},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Fixed,
    Auto,
    Wall,
}

pub(super) enum Mount {
    Clamp,
    Hanger([(f64, P3); 2]),
    Console { direction: P3, distance: f64 },
    Missing,
}

struct Face {
    wall: bool,
    tri: [P3; 3],
}

fn hit(faces: &[Face], origin: P3, dir: P3, wall: bool) -> Option<(f64, P3)> {
    faces
        .iter()
        .filter_map(|f| {
            let (d, n) = ray_triangle(f.tri, origin, dir)?;
            (d >= 0.).then_some((d, f.wall == wall && (!wall || dot(n, dir).abs() > 0.99999), n))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .filter(|v| v.1)
        .map(|v| (v.0, v.2))
}

pub(super) fn layout(m: &Model, g: Geom, cfg: Supports, edge: f64, nodes: &[P3]) -> Vec<(P3, Mount)> {
    let mut faces = Vec::new();
    if cfg.mode != Mode::Fixed {
        let hosts: Vec<_> = m
            .elements
            .iter()
            .filter_map(|(&id, e)| {
                matches!(e, Element::Wall(_) | Element::Floor(_) | Element::Beam(_) | Element::Roof(_)).then_some((id, e))
            })
            .collect();
        for solid in solids_in(m, &hosts, Some(&m.wall_index())) {
            let wall = matches!(m.elements.get(solid.owner()), Some(Element::Wall(_)));
            let spread = (g.width / 2. + 50.).max(1250.);
            faces.extend(
                solid
                    .triangles()
                    .into_iter()
                    .filter(|tri| {
                        !(0..2).any(|i| {
                            tri.iter().all(|p| p[i] < g.a[i].min(g.b[i]) - spread) || tri.iter().all(|p| p[i] > g.a[i].max(g.b[i]) + spread)
                        })
                    })
                    .map(|tri| Face { wall, tri }),
            );
        }
    }
    let (axis, side, up) = g.frame();
    let choose = |base: P3| {
        if g.vertical() {
            return Mount::Clamp;
        }
        if cfg.mode == Mode::Fixed {
            return Mount::Hanger([(cfg.drop, [0., 0., 1.]); 2]);
        }
        if cfg.mode == Mode::Auto {
            let rods = [-1., 1.].map(|k| {
                let from = add(base, mul(side, k * (g.width / 2. + 28.)));
                let (d, n) = hit(&faces, from, [0., 0., 1.], false)?;
                if d < g.depth + 10. || d > 10000. || n[2].abs() < 0.5 {
                    return None;
                }
                // Check that the anchor footprint does not straddle an opening or a step.
                for x in [-11., 11.] {
                    for y in [-11., 11.] {
                        let (z, _) = hit(&faces, add(from, [x, y, 0.]), [0., 0., 1.], false)?;
                        if (z - d + (x * n[0] + y * n[1]) / n[2]).abs() > 0.01 {
                            return None;
                        }
                    }
                }
                Some((d, n))
            });
            if let [Some(a), Some(b)] = rods {
                return Mount::Hanger([a, b]);
            }
        }
        // The entire backplate needs a flat bearing surface, including near openings.
        let wall = [side, mul(side, -1.)]
            .into_iter()
            .filter_map(|dir| {
                let (d, _) = hit(&faces, base, dir, true)?;
                if d < g.width / 2. + 10. || d > 1200. {
                    return None;
                }
                for x in [-30., 30.] {
                    for z in [-70., 70.] {
                        let origin = add(add(base, mul(axis, x)), [0., 0., z]);
                        if (hit(&faces, origin, dir, true)?.0 - d).abs() > 0.01 {
                            return None;
                        }
                    }
                }
                Some((dir, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        wall.map_or(Mount::Missing, |(direction, distance)| Mount::Console { direction, distance })
    };
    let mut stops = nodes.to_vec();
    let mut exclusions = Vec::new();
    for p in m.passages.iter().filter(|p| p.active()) {
        if p.routes.iter().any(|r| m.elements.get(*r).and_then(|e| m.run_geom(e)).is_some_and(|run| run.a == g.a && run.b == g.b)) {
            stops.push(p.at);
            if let Some(Element::Wall(w)) = m.elements.get(p.host) {
                let n = (w.end - w.start).unit().perp();
                exclusions.push((p.at, n, m.thickness(w) / 2. + 40.));
            }
        }
    }
    stations(g, cfg, &stops, edge)
        .into_iter()
        .filter(|at| exclusions.iter().all(|(p, n, d)| ((at[0] - p[0]) * n.0 + (at[1] - p[1]) * n.1).abs() > *d))
        .map(|at| {
            let base = if g.vertical() { at } else { add(at, mul(up, -g.depth / 2. - 10.)) };
            (base, choose(base))
        })
        .collect()
}
