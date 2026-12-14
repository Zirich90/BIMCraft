//! Direct field in a single notification zone. See docs/low-voltage.md.
use super::*;

pub const PLANE: f64 = 1500.;

pub struct Source {
    pub id: Id,
    pub key: Guid,
    pub at: P2,
    pub z: f64,
}

pub struct Field {
    pub sources: Vec<Source>,
    pub regions: Vec<Region>,
    walls: Vec<(Id, Vec<P2>)>,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Gap {
    Outside,
    Empty,
    Background,
    Level(Id),
    Near(Id),
    Wall(Id),
}

#[derive(Debug)]
pub struct Prediction {
    pub signal: f64,
    pub contrast: f64,
}

impl Source {
    pub fn distance_m(&self, at: P2) -> f64 {
        self.at.dist(at).hypot(self.z - PLANE) / 1000.
    }

    pub fn contribution(&self, at: P2, reference: f64) -> f64 {
        reference - 20. * self.distance_m(at).log10()
    }
}

impl Field {
    pub fn new(model: &Model, id: Id) -> Option<Self> {
        let Element::FireZone(zone) = model.elements.get(id)? else { return None };
        if zone.kind != FireZoneKind::Notification || !(zone.base_offset..=zone.base_offset + zone.height).contains(&PLANE) {
            return None;
        }
        let review = review(model, id, zone.level)?;
        if review.incomplete || !review.unresolved.is_empty() || review.regions.is_empty() {
            return None;
        }
        let mut sources = Vec::new();
        for (id, device) in review.devices {
            if device.zones.is_empty() {
                continue;
            }
            let Element::Component(c) = model.elements.get(id)? else { return None };
            let category = model.families.get(&c.family)?.category;
            if !matches!(category, Category::Sounder | Category::Speaker) {
                continue;
            }
            let z = c.offset + model.component_contact_height(c, notification_face(category)?);
            sources.push(Source { id, key: model.guid(id), at: c.at, z });
        }
        let (lo, hi) = bounds(&review.regions)?;
        let index = model.wall_index();
        let walls = model
            .lookup()
            .referrers(&zone.level)
            .filter_map(|id| {
                if model.wall(id)?.level != zone.level {
                    return None;
                }
                let ring = crate::walls::outline_in(model, id, Some(&index));
                let (a, b) = geom::bounds(&ring)?;
                (a.0 <= hi.0 && a.1 <= hi.1 && b.0 >= lo.0 && b.1 >= lo.1).then_some((id, ring))
            })
            .collect();
        Some(Self { sources, regions: review.regions, walls })
    }

    pub fn bounds(&self) -> Option<(P2, P2)> {
        bounds(&self.regions)
    }

    /// A partial energy sum would hide missing inputs or unknown transmission.
    pub fn predict(&self, at: P2, background: Option<f64>, levels: &BTreeMap<Guid, f64>) -> Result<Prediction, Gap> {
        if !self.regions.iter().any(|r| r.contains(at)) {
            return Err(Gap::Outside);
        }
        if self.sources.is_empty() {
            return Err(Gap::Empty);
        }
        let background = background.filter(|x| (0.0..=200.).contains(x)).ok_or(Gap::Background)?;
        let mut energy = 0.;
        for source in &self.sources {
            let reference = levels.get(&source.key).copied().filter(|x| (0.0..=200.).contains(x)).ok_or(Gap::Level(source.id))?;
            if source.distance_m(at) < 1. {
                return Err(Gap::Near(source.id));
            }
            for (id, ring) in &self.walls {
                if geom::contains(ring, at)
                    || geom::contains(ring, source.at)
                    || geom::ring_edges(ring).any(|(a, b)| {
                        geom::crossing(source.at, at, a, b).is_some()
                            || geom::dist_to_segment(a, source.at, at) <= TOL
                            || geom::dist_to_segment(at, a, b) <= TOL
                            || geom::dist_to_segment(source.at, a, b) <= TOL
                    })
                {
                    return Err(Gap::Wall(*id));
                }
            }
            energy += 10_f64.powf(source.contribution(at, reference) / 10.);
        }
        let signal = 10. * energy.log10();
        Ok(Prediction { signal, contrast: signal - background })
    }
}

fn bounds(regions: &[Region]) -> Option<(P2, P2)> {
    geom::bounds(&regions.iter().flat_map(|r| r.outer.iter().copied()).collect::<Vec<_>>())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soue_acoustics_reference_cases() {
        let key = Guid::new();
        let second = Guid::new();
        let levels = BTreeMap::from([(key, 90.), (second, 90.)]);
        let mut field = Field {
            sources: vec![Source { id: 1, key, at: P2(0., 0.), z: PLANE }],
            regions: vec![Region { outer: vec![P2(-100., -100.), P2(6000., -100.), P2(6000., 6000.), P2(-100., 6000.)], holes: vec![] }],
            walls: vec![],
        };
        let at = P2(2000., 0.);
        let check = |f: &Field, p: P2, expected: f64| {
            let result = f.predict(p, Some(60.), &levels).unwrap();
            assert!((result.signal - expected).abs() < 0.001);
            assert!((result.contrast - (expected - 60.)).abs() < 0.001);
        };
        check(&field, P2(1000., 0.), 90.);
        check(&field, at, 83.9794);
        field.sources[0].z += 3000.;
        check(&field, P2(4000., 0.), 76.0206);
        field.sources[0].z = PLANE;
        field.sources.push(Source { id: 2, key: second, at: P2(4000., 0.), z: PLANE });
        check(&field, at, 86.9897);
        assert_eq!(field.predict(at, None, &levels).unwrap_err(), Gap::Background);
        assert_eq!(field.predict(at, Some(60.), &[(key, 90.)].into()).unwrap_err(), Gap::Level(2));
        assert_eq!(field.predict(P2(999., 0.), Some(60.), &levels).unwrap_err(), Gap::Near(1));
        field.walls.push((3, vec![P2(3000., -100.), P2(3100., -100.), P2(3100., 100.), P2(3000., 100.)]));
        assert_eq!(field.predict(at, Some(60.), &levels).unwrap_err(), Gap::Wall(3));
        field.sources.clear();
        assert_eq!(field.predict(at, Some(60.), &levels).unwrap_err(), Gap::Empty);
    }
}
