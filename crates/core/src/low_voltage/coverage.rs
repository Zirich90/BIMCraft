//! Horizontal equipment coverage for the plan and 3D overlays. Walls cut the displayed field at the device height.

use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};

use crate::family::{Category, Val};
use crate::geom::{self, P2};
use crate::model::{Component, Element, Guid, Id, MAX_COORD, Model, TOL};

pub(crate) const RANGE: &str = bimcraft_i18n::msg!("Coverage Range");
pub(crate) const ANGLE: &str = bimcraft_i18n::msg!("Horizontal Field of View");

/// One detector's coverage disk: where it stands, the radius it protects and whether it is a heat detector.
pub struct Coverage {
    pub detector: Guid,
    pub level: Guid,
    pub at: P2,
    pub radius: f64,
    pub heat: bool,
}

/// The coverage of every placed smoke/heat detector: the SP 484 default radius (smoke 6400 mm, heat 3500 mm), overridden
/// by a device `radius` parameter when present. The hidden-space 1.5x rule is validated where detectors are laid, not
/// recomputed here, so the overlay shows the nominal protected disk.
pub fn detector_coverage(m: &Model) -> Vec<Coverage> {
    let mut out = Vec::new();
    for (_, guid, element) in m.elements.with_guids() {
        let Element::Component(c) = element else { continue };
        if !c.is_placed() {
            continue;
        }
        let Some(family) = m.families.get(&c.family) else { continue };
        let Some(limits) = super::zones::detector_limits(family.category) else { continue };
        let radius = fire_radius(c, limits.radius);
        out.push(Coverage { detector: guid, level: c.level, at: c.at, radius, heat: limits.heat });
    }
    out
}

pub struct EquipmentCoverage {
    pub id: Id,
    pub level: Guid,
    pub ring: Vec<P2>,
    pub directional: bool,
}

/// Use the solid walls of the supplied view model, including walls from loaded architectural links.
pub fn equipment_coverage(m: &Model, mut show: impl FnMut(Id, Guid, P2) -> bool) -> Vec<EquipmentCoverage> {
    let devices = m
        .elements
        .iter()
        .filter_map(|(&id, element)| {
            let Element::Component(device) = element else { return None };
            if !device.is_placed() || !show(id, device.level, device.at) {
                return None;
            }
            let field = field_of(m, device)?;
            Some((id, device.level, field))
        })
        .collect::<Vec<_>>();
    if devices.is_empty() {
        return Vec::new();
    }
    let index = crate::walls::Index::new(m);
    let walls: Vec<_> = m
        .elements
        .iter()
        .filter_map(|(&id, element)| {
            let Element::Wall(wall) = element else { return None };
            Some((id, m.base_z(wall), m.top_z(wall), crate::walls::reach(m, wall)))
        })
        .collect();
    let mut sliced = BTreeMap::new();
    devices
        .into_iter()
        .filter_map(|(id, level, field)| {
            let [x, y, z] = field.source;
            let from = P2(x, y);
            let r = field.range;
            let mut blockers = Vec::new();
            for &(wall, bottom, top, bounds) in &walls {
                if z < bottom - TOL
                    || z > top + TOL
                    || bounds.is_some_and(|[x0, y0, x1, y1]| x + r < x0 || x - r > x1 || y + r < y0 || y - r > y1)
                {
                    continue;
                }
                let slices = sliced.entry((wall, z.to_bits())).or_insert_with(|| crate::view3d::wall_section(m, wall, z, &index));
                if slices.iter().any(|ring| geom::contains(ring, from)) {
                    return None;
                }
                blockers
                    .extend(slices.iter().flat_map(|ring| geom::ring_edges(ring)).filter(|&(a, b)| geom::dist_to_segment(from, a, b) <= r));
            }
            Some(EquipmentCoverage { id, level, ring: boundary(field, &blockers), directional: field.sweep < TAU })
        })
        .collect()
}

#[derive(Clone, Copy)]
struct Field {
    source: [f64; 3],
    range: f64,
    start: f64,
    sweep: f64,
}

fn field_of(m: &Model, device: &Component) -> Option<Field> {
    let family = m.families.get(&device.family)?;
    let frame = m.component_placement(device);
    if let Some(limits) = super::zones::detector_limits(family.category) {
        let range = fire_radius(device, limits.radius);
        let mounting = m.component_contact_height(device, "bottom");
        // A sample just in front of the mounting base remains on the detector side of its host.
        let source = frame.place([0.0, 0.0, mounting - TOL]);
        return Some(Field { source, range, start: -PI, sweep: TAU });
    }
    if !matches!(family.category, Category::Camera | Category::MotionDetector) {
        return None;
    }
    let values = family.values(&device.type_name, &device.params).ok();
    let number = |key| {
        let local = m.language.word(key);
        device.params.get(local).or_else(|| device.params.get(key)).and_then(serde_json::Value::as_f64).or_else(|| {
            match values.as_ref().and_then(|v| v.get(local).or_else(|| v.get(key)))? {
                Val::Number(value) => Some(*value),
                _ => None,
            }
        })
    };
    let range = number(RANGE).filter(|r| *r > 0.0 && *r <= MAX_COORD)?;
    let sweep = number(ANGLE).filter(|a| *a > 0.0 && *a <= 360.0)?.to_radians();
    let mounting = number(bimcraft_i18n::msg!("Mounting Height")).unwrap_or_default();
    let front = frame.axes[1];
    let direction = P2(front[0], front[1]) * if device.mirrored { 1.0 } else { -1.0 };
    if direction.length() <= 1e-9 {
        return None;
    }
    let source = frame.place([0.0, if device.mirrored { TOL } else { -TOL }, mounting]);
    Some(Field { source, range, start: direction.1.atan2(direction.0) - sweep / 2.0, sweep })
}

fn fire_radius(device: &Component, default: f64) -> f64 {
    device.params.get("radius").and_then(|v| v.as_f64()).filter(|r| *r > 0.0 && *r <= MAX_COORD).unwrap_or(default)
}

fn boundary(field: Field, walls: &[(P2, P2)]) -> Vec<P2> {
    let origin = P2(field.source[0], field.source[1]);
    let mut angles: Vec<_> = (0..=64).map(|i| field.sweep * f64::from(i) / 64.0).collect();
    // Follow both sides of each wall end or jamb, even when an opening is narrower than the regular ray spacing.
    for (a, b) in walls {
        for point in [a, b] {
            let d = *point - origin;
            let angle = d.1.atan2(d.0) - field.start;
            for delta in [-1e-8, 0.0, 1e-8] {
                let relative = (angle + delta).rem_euclid(TAU);
                if relative <= field.sweep {
                    angles.push(relative);
                }
            }
        }
    }
    angles.sort_unstable_by(f64::total_cmp);
    angles.dedup_by(|a, b| (*a - *b).abs() < 1e-10);
    let mut ring = Vec::with_capacity(angles.len() + 1);
    if field.sweep < TAU {
        ring.push(origin);
    }
    ring.extend(angles.into_iter().map(|angle| {
        let (sin, cos) = (field.start + angle).sin_cos();
        let ray = P2(cos, sin);
        let limit = origin + ray * field.range;
        geom::ray_hit(origin, ray, walls.iter().copied()).filter(|hit| origin.dist(*hit) < field.range).unwrap_or(limit)
    }));
    ring
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Session;
    use serde_json::json;

    #[test]
    fn a_fire_detector_sees_through_the_wall_opening_only_at_its_height() {
        let mut s = Session::new();
        let wall = s.execute("wall", &json!({"points":[[4000,-6000],[4000,6000]],"height":3500})).unwrap()["ids"][0].clone();
        let detector =
            s.execute("component", &json!({"family":"Smoke Detector","at":[2000,0],"offset":-1200})).unwrap()["id"].as_u64().unwrap();
        let sees = |s: &Session, at| {
            let covers = equipment_coverage(&s.model, |id, _, _| id == detector);
            geom::contains(&covers[0].ring, at)
        };
        assert!(sees(&s, P2(3700.0, 0.0)));
        assert!(!sees(&s, P2(6000.0, 0.0)));
        s.execute("door", &json!({"wall":wall,"offset":6000})).unwrap();
        assert!(sees(&s, P2(6000.0, 0.0)));
        assert!(!sees(&s, P2(6000.0, 2400.0)));
        s.execute("modify", &json!({"id":detector,"offset":0})).unwrap();
        assert!(!sees(&s, P2(6000.0, 0.0)), "the lintel blocks the detector above the opening");
    }

    #[test]
    fn directional_devices_need_optics_and_face_their_rotated_sector() {
        for family in ["Camera", "Motion Detector"] {
            let mut s = Session::new();
            s.execute("wall", &json!({"points":[[4000,-6000],[4000,6000]],"height":3500})).unwrap();
            let out = s.execute("component", &json!({"family":family,"at":[2000,0],"angle":90})).unwrap();
            let id = out["id"].as_u64().unwrap();
            let coverage = |s: &Session| equipment_coverage(&s.model, |id_, _, _| id_ == id);
            assert!(coverage(&s).is_empty(), "the project must supply the angle and range");
            s.execute("modify", &json!({"id":id,"params":{(RANGE):10000,(ANGLE):100}})).unwrap();
            let result = coverage(&s);
            assert!(geom::contains(&result[0].ring, P2(3700.0, 0.0)));
            assert!(!geom::contains(&result[0].ring, P2(6000.0, 0.0)), "the wall clips the field");
            assert!(!geom::contains(&result[0].ring, P2(1000.0, 0.0)), "the rear is outside the field");
            s.execute("modify", &json!({"id":id,"angle":270})).unwrap();
            assert!(geom::contains(&coverage(&s)[0].ring, P2(1000.0, 0.0)));
        }
    }

    #[test]
    fn coverage_follows_the_sp484_defaults_and_a_device_override() {
        let mut s = Session::new();
        s.execute("wall", &json!({"points":[[0,0],[8000,0],[8000,6000],[0,6000]],"closed":true})).unwrap();
        let room = s.execute("room", &json!({"point":[4000,3000]})).unwrap()["id"].as_u64().unwrap();
        let smoke = s.execute("detectors", &json!({"room":room,"kind":"smoke"})).unwrap()["ids"][0].as_u64().unwrap();
        let heat = s.execute("detectors", &json!({"room":room,"kind":"heat"})).unwrap()["ids"][0].as_u64().unwrap();
        let coverage = detector_coverage(&s.model);
        let of = |id: u64| coverage.iter().find(|c| c.detector == s.model.guid(id)).unwrap();
        assert_eq!(of(smoke).radius, 6400.0, "smoke protects 6400 mm (SP 484 6.6.16)");
        assert!(!of(smoke).heat);
        assert_eq!(of(heat).radius, 3500.0, "heat protects 3500 mm (SP 484 6.6.15)");
        assert!(of(heat).heat);
        // A device radius parameter overrides the default.
        s.execute("parameter", &json!({"name":"radius","kind":"number","categories":["component"]})).unwrap();
        s.execute("modify", &json!({"id":smoke,"params":{"radius":5000}})).unwrap();
        assert_eq!(detector_coverage(&s.model).iter().find(|c| c.detector == s.model.guid(smoke)).unwrap().radius, 5000.0);
        // Deleting the detector removes its coverage.
        s.execute("delete", &json!({"ids":[heat]})).unwrap();
        assert!(detector_coverage(&s.model).iter().all(|c| c.detector != s.model.guid(heat)));
    }
}
