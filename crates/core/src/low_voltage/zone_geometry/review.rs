//! Read-only, level-specific review of fire zones.
use super::*;
use crate::low_voltage::{coverage, marking, zones};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Assignment {
    Inside,
    Included,
    Excluded,
    Outside,
    Boundary,
    WrongSpace,
    WrongHeight,
    Unknown,
}

pub struct DeviceReview {
    pub mark: String,
    pub at: P2,
    pub assignment: Assignment,
    pub zones: Vec<Id>,
    pub links: Vec<Id>,
}

#[derive(Default)]
pub struct Review {
    pub devices: BTreeMap<Id, DeviceReview>,
    pub regions: Vec<Region>,
    pub gaps: Vec<P2>,
    pub samples: usize,
    pub unresolved: Vec<Guid>,
    pub invalid_fields: Vec<Id>,
    pub incomplete: bool,
}

fn classify(zone: &FireZone, projection: &Projection<'_>, regions: &[Region], device: &crate::model::Component, z: f64) -> Assignment {
    let at = device.at;
    if device.detector_space != zone.space {
        Assignment::WrongSpace
    } else if !(zone.base_offset - TOL..=zone.base_offset + zone.height + TOL).contains(&z) {
        Assignment::WrongHeight
    } else if regions.iter().any(|r| r.edge_distance(at) <= TOL) {
        Assignment::Boundary
    } else if projection.excluded.iter().any(|r| r.contains(at)) {
        Assignment::Excluded
    } else if !projection.contains(at) {
        Assignment::Outside
    } else if geom::contains(projection.boundary, at) {
        Assignment::Inside
    } else {
        Assignment::Included
    }
}

/// Candidate zones include boundary contacts. Only unique, interior assignments contribute a field.
pub fn review(model: &Model, id: Id, level: Guid) -> Option<Review> {
    let Element::FireZone(selected) = model.elements.get(id)? else { return None };
    if !zone_levels(model, selected).contains(&level) {
        return None;
    }
    if selected.kind == FireZoneKind::Notification {
        return Some(notification_review(model, id, selected));
    }
    let rooms = Rooms::new(model);
    let lookup = model.lookup();
    let mut result = Review::default();
    let mut detectors = BTreeMap::new();
    for key in lookup.referrers(&level) {
        let Some(Element::Component(c)) = model.elements.get(key) else { continue };
        if c.level != level || !c.is_placed() {
            continue;
        }
        let Some(limits) = model.families.get(&c.family).and_then(|f| zones::detector_limits(f.category)) else { continue };
        detectors.insert(key, (c, c.offset + model.component_contact_height(c, "bottom"), limits));
        result.devices.insert(
            key,
            DeviceReview {
                mark: marking::document_mark(model, c).unwrap_or_default(),
                at: c.at,
                assignment: Assignment::Unknown,
                zones: vec![],
                links: vec![],
            },
        );
    }
    for key in model.rare("fire_zone") {
        let Some(Element::FireZone(zone)) = model.elements.get(key) else { continue };
        if zone.kind != FireZoneKind::Detection || (zone.level != level && !on_additional_level(model, zone, level)) {
            continue;
        }
        let p = Projection::on_level(&rooms, model, zone, level, &mut result.unresolved);
        let Ok(regions) = regions_where(p.rings(), |at| p.contains(at)) else {
            result.incomplete = true;
            continue;
        };
        for (&device, row) in &mut result.devices {
            let (c, z, _) = &detectors[&device];
            let assignment = classify(zone, &p, &regions, c, *z);
            if matches!(assignment, Assignment::Inside | Assignment::Included | Assignment::Boundary) {
                row.zones.push(key);
            }
            if key == id {
                row.assignment = assignment;
            }
        }
        if key == id {
            result.regions = regions;
        }
    }
    if result.incomplete || !result.unresolved.is_empty() {
        for row in result.devices.values_mut() {
            row.assignment = Assignment::Unknown;
            row.zones.clear();
        }
        return Some(result);
    }
    let mut eligible = BTreeSet::new();
    for (&device, row) in &result.devices {
        if row.zones != [id] || row.assignment == Assignment::Boundary {
            continue;
        }
        let (c, _, limits) = &detectors[&device];
        if selected.height > limits.height
            || (limits.heat && selected.height > 6000.)
            || c.params.get("radius").is_some_and(|v| !v.as_f64().is_some_and(|r| r > 0. && r <= limits.radius))
        {
            result.invalid_fields.push(device);
        } else {
            eligible.insert(device);
        }
    }
    let fields = coverage::equipment_coverage(model, |device, _, _| eligible.contains(&device));
    for field in &fields {
        eligible.remove(&field.id);
    }
    result.invalid_fields.extend(eligible);
    if !result.invalid_fields.is_empty() {
        return Some(result);
    }
    // Cap both the grid and point-in-polygon work on large or fragmented plans.
    let mut budget = 50_000_000usize;
    let edges = fields.iter().map(|f| f.ring.len()).sum::<usize>();
    for region in &result.regions {
        let Some((lo, hi)) = geom::bounds(&region.outer) else { continue };
        let nx = ((hi.0 - lo.0) / 250.).ceil() as usize;
        let ny = ((hi.1 - lo.1) / 250.).ceil() as usize;
        let work = nx.saturating_mul(ny).saturating_mul((edges + region.outer.len()).max(1000));
        if work > budget {
            result.incomplete = true;
            result.gaps.clear();
            result.samples = 0;
            break;
        }
        budget -= work;
        for i in 0..nx {
            for j in 0..ny {
                let at = lo + P2((i as f64 + 0.5) * (hi.0 - lo.0) / nx as f64, (j as f64 + 0.5) * (hi.1 - lo.1) / ny as f64);
                if region.contains(at) {
                    result.samples += 1;
                    if !fields.iter().any(|f| geom::contains(&f.ring, at)) {
                        result.gaps.push(at);
                    }
                }
            }
        }
    }
    Some(result)
}

fn notification_review(model: &Model, id: Id, zone: &FireZone) -> Review {
    let mut result = Review::default();
    let rooms = Rooms::new(model);
    let projection = Projection::new(&rooms, model, zone, &mut result.unresolved);
    if let Ok(regions) = regions_where(projection.rings(), |at| projection.contains(at)) {
        result.regions = regions;
    } else {
        result.incomplete = true;
    }
    let lookup = model.lookup();
    let members = members(model, zone, zone.level, &projection, lookup.referrers(&zone.level));
    for key in lookup.referrers(&zone.level) {
        let Some(Element::Component(device)) = model.elements.get(key) else { continue };
        if device.level != zone.level || !device.is_placed() {
            continue;
        }
        let Some(face) = model.families.get(&device.family).and_then(|f| notification_face(f.category)) else { continue };
        let assignment = if result.unresolved.is_empty() {
            let z = device.offset + model.component_contact_height(device, face);
            classify(zone, &projection, &result.regions, device, z)
        } else {
            Assignment::Unknown
        };
        let guid = model.guid(key);
        let mut links: Vec<_> = lookup
            .referrers(&guid)
            .filter(|&other| match model.elements.get(other) {
                Some(Element::ElectricalLine(line)) => {
                    line.source == guid || line.devices.contains(&guid) || line.branches.iter().any(|b| b.devices.contains(&guid))
                }
                Some(Element::Wire(wire)) => {
                    wire.source == Some(guid) || wire.devices.contains(&guid) || wire.connections.iter().any(|c| c.device == guid)
                }
                _ => false,
            })
            .collect();
        links.sort_unstable();
        links.dedup();
        result.devices.insert(
            key,
            DeviceReview {
                mark: marking::document_mark(model, device).unwrap_or_default(),
                at: device.at,
                assignment,
                zones: (assignment != Assignment::Unknown && members.binary_search(&key).is_ok()).then_some(id).into_iter().collect(),
                links,
            },
        );
    }
    result
}
