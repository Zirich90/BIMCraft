//! The host extracts geometry and checks results before any model edit.
use crate::{
    detector_input::{Beam, Input},
    engine::Session,
    geom::{self, P2, Region},
    model::{Element, Guid, Model, TOL},
};

#[allow(clippy::too_many_arguments)]
pub(super) fn plan(
    session: &Session,
    model: &Model,
    region: &Region,
    level: Guid,
    elevations: (f64, f64),
    reach: f64,
    margin: f64,
    heat: bool,
    remaining: usize,
) -> Result<Vec<(P2, Option<f64>)>, String> {
    let Some((lo, hi)) = geom::bounds(&region.outer) else { return Err("the ceiling compartment has no boundary".into()) };
    let overlaps = |a: P2, b: P2| a.0 <= hi.0 + TOL && a.1 <= hi.1 + TOL && b.0 >= lo.0 - TOL && b.1 >= lo.1 - TOL;
    let walls = model
        .face_lines(level)
        .into_iter()
        .filter(|&(a, b)| overlaps(P2(a.0.min(b.0), a.1.min(b.1)), P2(a.0.max(b.0), a.1.max(b.1))))
        .collect();
    let mut beams = Vec::new();
    for element in model.elements.values().filter(|e| matches!(e, Element::Beam(_))) {
        let Some(beam) = model.run_geom(element) else { continue };
        let (bottom, top) = beam.z_span();
        if bottom >= elevations.1 - TOL || top < elevations.1 - TOL {
            continue;
        }
        let footprint = beam.footprint();
        if !geom::bounds(&footprint).is_some_and(|(a, b)| overlaps(a, b)) {
            continue;
        }
        beams.push(Beam {
            bottom,
            footprint,
            direction: P2(beam.b[0] - beam.a[0], beam.b[1] - beam.a[1]).unit(),
            horizontal: !beam.round && beam.roll.abs() <= 1e-9 && (beam.a[2] - beam.b[2]).abs() <= TOL,
        });
    }
    let input = Input { region: region.clone(), walls, beams, elevations, reach, margin, heat, remaining };
    let Some(planner) = &session.detector_planner else {
        #[cfg(any(test, feature = "detector-test-reference"))]
        return crate::detector_grid::plan(&input);
        #[cfg(not(any(test, feature = "detector-test-reference")))]
        return Err(
            "Для автоматической расстановки и адаптации установите или обновите SMP «Пожарные извещатели» (0.2.0 или новее).".into()
        );
    };
    let reply = planner(&serde_json::to_value(&input).map_err(|e| e.to_string())?)?;
    let invalid = "invalid detector positions from SMP";
    if !reply.as_array().is_some_and(|a| !a.is_empty() && a.len() <= remaining) {
        return Err(invalid.into());
    }
    let points: Vec<(P2, Option<f64>)> = serde_json::from_value(reply).map_err(|_| invalid)?;
    for (i, &(at, depth)) in points.iter().enumerate() {
        if !at.is_finite()
            || !region.contains(at)
            || depth.is_some_and(|d| {
                d <= 0.0
                    || d >= elevations.1 - elevations.0
                    || !input.beams.iter().any(|beam| (elevations.1 - beam.bottom - d).abs() < 1e-6 && geom::contains(&beam.footprint, at))
            })
            || points[..i].iter().any(|(p, _)| p.dist(at) < 1e-6)
        {
            return Err(invalid.into());
        }
    }
    Ok(points)
}
