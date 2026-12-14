//! Pure geometry. Compiled by SMP and by native regression tests only.
mod beams;
mod coverage;
use crate::detector_input::{Beam, Input};
use crate::geom::{self, P2};
const TOL: f64 = 1.0;
const MAX_DETECTORS: usize = 2000;

pub fn plan(input: &Input) -> Result<Vec<(P2, Option<f64>)>, String> {
    let region = &input.region;
    let Input { reach, margin, heat, remaining, elevations, .. } = *input;
    let clear_of_walls = |at: P2| {
        std::iter::once(&region.outer).chain(&region.holes).flat_map(|ring| geom::ring_edges(ring)).all(|(a, b)| {
            let delta = at - (a + (b - a) * geom::param_on_segment(at, a, b));
            delta.dot(delta) >= margin * margin
        })
    };
    let wall_face = |a, b| {
        input.walls.iter().any(|&(start, end)| geom::dist_to_segment(a, start, end) < 0.001 && geom::dist_to_segment(b, start, end) < 0.001)
    };
    let Some(layout) = beams::layout(&input.beams, region, elevations, reach, heat).map_err(|e| e.to_string())? else {
        let centered = beams::wall_bay(region, reach, margin, remaining, wall_face).map_err(|e| e.to_string())?;
        let points = match centered {
            Some(points) => points,
            None => detector_compartment_grid(region, reach, Some(margin), remaining, clear_of_walls, |at| at)?,
        };
        return Ok(points.into_iter().map(|at| (at, None)).collect());
    };
    let mut out: Vec<(P2, Option<f64>)> = Vec::new();
    for bay in &layout.bays {
        let remaining = remaining - out.len();
        if let Some((points, depth)) = layout.on_beam(bay, margin.max(500.0), remaining).map_err(|e| e.to_string())? {
            for at in points {
                if !out.iter().any(|(point, other)| *other == Some(depth) && point.dist(at) < 1e-6) {
                    out.push((at, Some(depth)));
                }
            }
            continue;
        }
        if let Some(points) = layout.centered(bay, reach, margin, remaining, wall_face).map_err(|e| e.to_string())? {
            out.extend(points.into_iter().map(|at| (at, None)));
            continue;
        }
        let clear = |at| {
            let at = layout.to_world(at);
            layout.clear(at) && clear_of_walls(at)
        };
        let points = detector_compartment_grid(bay, layout.reach, None, remaining, clear, |at| layout.to_world(at))?;
        out.extend(points.into_iter().map(|at| (layout.to_world(at), None)));
    }
    Ok(out)
}

fn detector_compartment_grid(
    region: &geom::Region,
    reach: f64,
    rectangle_margin: Option<f64>,
    remaining: usize,
    clear: impl Fn(P2) -> bool,
    world: impl Fn(P2) -> P2,
) -> Result<Vec<P2>, String> {
    let Some((lo, hi)) = geom::bounds(&region.outer) else { return Err("the ceiling compartment has no boundary".into()) };
    let step = reach * std::f64::consts::SQRT_2;
    let cells = |span: f64| (span / step).ceil().max(1.0);
    let cell_count = cells(hi.0 - lo.0) * cells(hi.1 - lo.1);
    if cell_count > remaining as f64 {
        return Err(format!("this `radius` would need over {MAX_DETECTORS} positions over the room: ask for a bigger one"));
    }
    let edge_count = region.holes.iter().fold(region.outer.len(), |n, hole| n.saturating_add(hole.len()));
    if (cell_count as usize).saturating_mul(edge_count) > 100_000 {
        return Err("the room exceeds the coverage grid limit; divide the area into smaller rooms".into());
    }
    let mut points = region.cover_where(reach, &clear);
    if points.is_empty() {
        let message = if rectangle_margin.is_some() {
            "the grid found no detector position meeting the wall clearance"
        } else {
            "the grid found no detector position meeting wall and beam clearances"
        };
        return Err(message.into());
    }
    region.complete_visible_cover(&mut points, reach, rectangle_margin, remaining, clear, world)?;
    Ok(points)
}
