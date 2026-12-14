//! A read-only snapshot of a logical line, its installed runs and its source.
use super::inputs;
use crate::low_voltage::{calc, route_head, sks};
use crate::model::{ElectricalLine, Element, Id, Model};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(PartialEq, Debug)]
pub enum Topology {
    Radial,
    Ring,
    Branched,
    Unverified,
}

pub struct Point {
    pub device: Id,
    pub port: Option<Id>,
    pub ma: [Option<f64>; 2],
    pub length_m: Option<f64>,
}

pub struct LineReport {
    pub source: Id,
    pub source_lines: Vec<Id>,
    pub source_ma: [Option<f64>; 2],
    pub modes: Value,
    pub points: Vec<Point>,
    pub topology: Topology,
}

// Wire order in a file is unrelated to current direction. Match each complete
// route by its two contacts and include its physical leads, without stock reserve.
fn lengths(m: &Model, line: &ElectricalLine) -> Option<Vec<f64>> {
    let mut runs = BTreeMap::new();
    for &g in &line.segments {
        runs.entry(route_head(m, g)).or_insert((0., Vec::new()));
    }
    if runs.len() != line.devices.len() || runs.is_empty() {
        return None;
    }
    for (_, g, e) in m.elements.with_guids() {
        let Element::Wire(w) = e else { continue };
        let owner = w.feeder.as_ref().map_or(g, |f| f.wire);
        if let Some((length, ends)) = runs.get_mut(&route_head(m, owner)) {
            *length += m.run_geom(e)?.length();
            if w.feeder.is_none() {
                for c in &w.connections {
                    if c.terminal.is_some_and(|t| !line.terminals.contains(&t)) {
                        return None;
                    }
                    ends.push(c.device);
                }
            }
        }
    }
    let mut pairs = BTreeMap::new();
    for (length, ends) in runs.values() {
        let &[a, b] = ends.as_slice() else { return None };
        if *length <= 0. || pairs.insert((a.min(b), a.max(b)), *length / 1000.).is_some() {
            return None;
        }
    }
    line.members().zip(&line.devices).map(|(a, &b)| pairs.remove(&(a.min(b), a.max(b)))).collect()
}

pub fn line_report(m: &Model, id: Id) -> Option<LineReport> {
    let Element::ElectricalLine(line) = m.elements.get(id)? else { return None };
    if sks::managed(line) {
        return None;
    }
    let source = m.elements.id(line.source)?;
    let modes = calc::line_load(m, &json!({"id":id})).ok()?;
    let mut source_lines = Vec::new();
    let mut source_ma = [Some(0.); 2];
    let mut counted = BTreeSet::new();
    let mut points = Vec::new();
    for (&other, e) in m.elements.iter() {
        let Element::ElectricalLine(l) = e else { continue };
        if l.source != line.source || sks::managed(l) {
            continue;
        }
        source_lines.push(other);
        let ports = inputs(m, l);
        for device in l.members().skip(1).chain(l.isolators.iter().copied()) {
            let port = ports.get(&device).copied().flatten();
            let ma = port.map_or([None; 2], |(_, t)| [t.standby_ma, t.fire_ma]);
            if other == id {
                points.push(Point { device: m.elements.id(device)?, port: port.and_then(|(g, _)| m.elements.id(g)), ma, length_m: None });
            }
            if port.is_none_or(|(g, _)| counted.insert(g)) {
                for (sum, current) in source_ma.iter_mut().zip(ma) {
                    *sum = sum.zip(current).map(|(a, b)| a + b);
                }
            }
        }
    }
    let topology = if line.ring_to.is_some() {
        Topology::Ring
    } else if !line.branches.is_empty() || !line.isolators.is_empty() {
        Topology::Branched
    } else if let Some(lengths) = lengths(m, line) {
        for (point, length) in points.iter_mut().zip(lengths) {
            point.length_m = Some(length);
        }
        Topology::Radial
    } else {
        Topology::Unverified
    };
    Some(LineReport { source, source_lines, source_ma, modes, points, topology })
}

impl LineReport {
    pub fn voltage(&self, mode: usize, source_v: f64, ohm_per_km: f64, min_v: f64) -> Result<Value, String> {
        if self.topology != Topology::Radial || mode > 1 {
            return Err("Expected a radial route and a valid operating mode".into());
        }
        let segments = self
            .points
            .iter()
            .map(|p| json!({"length_m":p.length_m,"ohm_per_km":ohm_per_km,"min_v":min_v,"load_ma":p.ma[mode]}))
            .collect::<Vec<_>>();
        bimcraft_design_calculations::voltage(&json!({"source_v":source_v,"segments":segments}))
    }

    pub fn battery(&self, source_a: f64, end_capacity_percent: f64, load_factor: f64, installed_ah: f64) -> Result<Value, String> {
        let [standby, fire] = self.source_ma.map(|ma| ma.map(|v| v / 1000.));
        bimcraft_design_calculations::battery(
            &json!({"standby_a":standby,"fire_a":fire,"source_a":source_a,"end_capacity_percent":end_capacity_percent,"load_factor":load_factor,"installed_ah":installed_ah}),
        )
    }
}
