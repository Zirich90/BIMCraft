//! One pass over project objects, independent of directory branches.
use super::*;
use bimcraft_core::{
    family::Category,
    low_voltage::{
        line_faults,
        zone_geometry::{self, Assignment},
    },
    model::{ElectricalLine, FireZoneKind},
};

impl Collect<'_> {
    pub(super) fn faults(&mut self, id: Id, line: &ElectricalLine) {
        let report = line_faults(self.model, line);
        let Some(cases) = report["faults"].as_array() else {
            let why = crate::low_voltage_ui::fault_review::reason(&report["reason"]);
            self.add(3, Skipped, msg!("Line faults"), why, &[id]).detail = Some(Detail::Fault(id, None, false));
            self.report.model = Check::Unchecked;
            return;
        };
        for case in cases {
            let (severity, why) = match case["status"].as_str() {
                Some("pass") => continue,
                Some("fail") => (Error, msg!("Fault check failed")),
                _ => {
                    self.report.model = Check::Unchecked;
                    (Skipped, msg!("Detection zone assignments are missing or ambiguous."))
                }
            };
            let Some(wire) = case["wire"].as_u64() else { continue };
            let short = case["kind"] == "short";
            let label = if short { msg!("Short circuit") } else { msg!("Open circuit") };
            self.add(3, severity, label, format!("#{wire} · {}", t(why)), &[id, wire]).detail = Some(Detail::Fault(id, Some(wire), short));
        }
    }

    pub(super) fn fire_zones(&mut self, sound: &Panel) {
        let m = self.model;
        let zones = m.rare("fire_zone");
        let assigned: BTreeSet<_> = zones
            .iter()
            .filter_map(|&id| match m.elements.get(id)? {
                Element::FireZone(z) if z.kind == FireZoneKind::Detection => Some(z.notify.iter().copied()),
                _ => None,
            })
            .flatten()
            .collect();
        let mut seen = BTreeSet::new();
        let mut detection_levels = BTreeSet::new();
        let mut notified = BTreeSet::new();
        let mut uncertain = BTreeSet::new();
        for id in zones {
            let Some(Element::FireZone(z)) = m.elements.get(id) else { continue };
            let detection = z.kind == FireZoneKind::Detection;
            let kind = if detection { 8 } else { 9 };
            self.systems.entry(id).or_default().insert(if detection { "sps" } else { "soue" }.into());
            if detection && z.notify.is_empty() || !detection && !assigned.contains(&m.guid(id)) {
                let why = if detection { msg!("No notification target") } else { msg!("No detection source") };
                let row = self.add(10, Warning, why, &z.name, &[id]);
                row.systems.extend(["sps".into(), "soue".into()]);
                row.detail = Some(Detail::Matrix);
            }
            if !detection {
                self.has_calculations = true;
                for gap in sound.gaps(m, id) {
                    self.missing_inputs();
                    self.add(11, Skipped, "", format!("{gap} · {}", z.name), &[id]).detail = Some(Detail::Sound(m.guid(id)));
                }
            }
            for key in zone_geometry::zone_levels(m, z) {
                let Some(level) = m.elements.id(key) else { continue };
                let detail = Some(Detail::Zone(id, level));
                let Some(r) = zone_geometry::review(m, id, key) else { continue };
                if detection {
                    detection_levels.insert(key);
                } else if r.incomplete || !r.unresolved.is_empty() {
                    uncertain.insert(key);
                } else {
                    notified.extend(
                        r.devices
                            .iter()
                            .filter_map(|(&device, d)| (!d.zones.is_empty() || d.assignment == Assignment::Boundary).then_some(device)),
                    );
                }
                let name = if z.unit.is_some() { format!("{} · #{}", z.name, level) } else { z.name.clone() };
                if r.incomplete || !r.unresolved.is_empty() || detection && r.samples == 0 {
                    self.report.model = Check::Unchecked;
                    let why = if detection {
                        msg!("Coverage unavailable: check room boundaries, field limits and zone size.")
                    } else {
                        msg!("Composition unavailable: check room boundaries.")
                    };
                    let ids: Vec<_> = std::iter::once(id).chain(r.invalid_fields.iter().copied()).collect();
                    self.add(kind, Skipped, why, &name, &ids).detail = detail;
                } else if detection && !r.gaps.is_empty() {
                    let count = tf(msg!("Uncovered points: {} of {}"), &[&r.gaps.len().to_string(), &r.samples.to_string()]);
                    self.add(kind, Warning, "", format!("{count} · {name}"), &[id]).detail = detail;
                } else if !detection && !r.devices.values().any(|d| d.zones.contains(&id)) {
                    self.add(kind, Warning, msg!("No notification devices in this zone."), &name, &[id]).detail = detail;
                }
                for (device, d) in r.devices {
                    let why = if d.assignment == Assignment::Boundary {
                        msg!("Device on zone boundary")
                    } else if !detection || d.assignment == Assignment::Unknown {
                        continue;
                    } else if d.zones.is_empty() {
                        msg!("No zone")
                    } else if d.zones.len() > 1 && d.zones.contains(&id) {
                        msg!("Multiple zones")
                    } else {
                        continue;
                    };
                    if seen.insert((device, why)) {
                        let row = self.add(kind, Warning, why, d.mark, &[device]);
                        row.systems.insert(if detection { "sps" } else { "soue" }.into());
                        row.detail = detail;
                    }
                }
            }
        }

        // A floor without any zones never appears in the per-zone reviews.
        for (id, _, e) in m.elements.with_guids() {
            let Element::Component(c) = e else { continue };
            if !c.is_placed() {
                continue;
            }
            let Some(family) = m.families.get(&c.family) else { continue };
            let (kind, why, system) = match family.category {
                Category::SmokeDetector | Category::HeatDetector if !detection_levels.contains(&c.level) => (8, msg!("No zone"), "sps"),
                Category::Speaker | Category::Sounder | Category::ExitSign if !notified.contains(&id) && !uncertain.contains(&c.level) => {
                    (9, msg!("Outside notification zones"), "soue")
                }
                _ => continue,
            };
            self.add(kind, Warning, why, "", &[id]).systems.insert(system.into());
        }
    }
}
