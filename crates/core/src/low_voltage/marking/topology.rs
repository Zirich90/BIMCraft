use crate::low_voltage::sks;
use crate::model::{Element, Id, Model};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkKind {
    Line,
    Port,
    PatchPort,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Network {
    pub source: Id,
    pub line: Id,
    pub position: usize,
    pub kind: NetworkKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_address: Option<u32>,
}

#[derive(Clone, Copy)]
pub(super) struct Connection {
    pub(super) network: Network,
    stage: u8,
}

impl Connection {
    pub(super) fn key(self) -> (Id, Option<Id>, usize, u8, Id) {
        let Network { source, kind, line, position, .. } = self.network;
        (source, (kind == NetworkKind::Line).then_some(line), position, self.stage, line)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub source: Id,
    pub line: Option<Id>,
    #[serde(default)]
    pub reverse: bool,
}

pub fn routes(m: &Model, preferred: &[Id]) -> Vec<Route> {
    let mut choices = Vec::new();
    for (&id, e) in m.elements.iter() {
        if let Element::ElectricalLine(line) = e
            && !sks::managed(line)
            && let Some(source) = m.elements.id(line.source)
        {
            let rank = if preferred.contains(&id) {
                0
            } else if line.members().any(|g| m.elements.id(g).is_some_and(|i| preferred.contains(&i))) {
                1
            } else {
                2
            };
            choices.push((rank, source, Some(id)));
        }
    }
    let mut ports = BTreeMap::new();
    for row in sks::rows(&sks::links(m)) {
        if let Some(origin) = row.switch.or(row.patch) {
            let hit = preferred.iter().any(|&id| {
                row.front_line == Some(id)
                    || row.rear_line == Some(id)
                    || [row.switch, row.patch, row.outlet].into_iter().flatten().any(|e| e.device == id)
            });
            let rank = ports.entry(origin.device).or_insert(2);
            if hit {
                *rank = 0;
            }
        }
    }
    choices.extend(ports.into_iter().map(|(id, rank)| (rank, id, None)));
    choices.sort_unstable();
    choices.into_iter().map(|(_, source, line)| Route { source, line, reverse: false }).collect()
}

pub(super) fn connections(m: &Model, route: Option<Route>) -> BTreeMap<Id, Connection> {
    let mut best = BTreeMap::<Id, (i8, Connection)>::new();
    let mut add = |device, network, stage, priority| {
        let candidate = Connection { network, stage };
        let best = best.entry(device).or_insert((priority, candidate));
        if priority < best.0 || priority == best.0 && compare(candidate, best.1, route).is_lt() {
            *best = (priority, candidate);
        }
    };
    for (&line_id, element) in m.elements.iter() {
        let Element::ElectricalLine(line) = element else { continue };
        if sks::managed(line) {
            continue;
        }
        let Some(source) = m.elements.id(line.source) else { continue };
        if route.is_some_and(|r| r.source != source || r.line != Some(line_id)) {
            continue;
        }
        let addresses: BTreeMap<_, _> = line.addressing.iter().flat_map(|data| &data.assigned).map(|a| (a.device, a.address)).collect();
        let primary: std::collections::BTreeSet<_> =
            line.addressing.iter().flat_map(|data| data.settings.primary.iter().copied()).collect();
        let order = if route.is_some_and(|r| r.reverse) {
            if let Some((_, join)) = line.ring() {
                // Keep the incoming trunk and visit each spur at its own junction.
                let mut backwards = line.clone();
                let start = line.devices.iter().position(|&g| g == join).map_or(0, |i| i + 1);
                backwards.devices[start..].reverse();
                backwards.order(m)
            } else {
                let mut order = line.order(m);
                order.reverse();
                order
            }
        } else {
            line.order(m)
        };
        for (index, guid) in order.into_iter().enumerate() {
            if let Some(device) = m.elements.id(guid) {
                let network = Network {
                    source,
                    line: line_id,
                    position: index + 1,
                    kind: NetworkKind::Line,
                    line_address: addresses.get(&guid).copied(),
                };
                add(device, network, 0, if primary.contains(&guid) { -1 } else { 2 });
            }
        }
    }
    for row in sks::rows(&sks::links(m)) {
        let Some(origin) = row.switch.or(row.patch) else { continue };
        if route.is_some_and(|r| r.line.is_some() || r.source != origin.device) {
            continue;
        }
        let kind = if row.switch.is_some() { NetworkKind::Port } else { NetworkKind::PatchPort };
        let network = |line| Network { source: origin.device, line, position: origin.port, kind, line_address: None };
        if let (Some(switch), Some(front)) = (row.switch, row.front_line) {
            add(switch.device, network(front), 0, 0);
        }
        if let (Some(patch), Some(cable)) = (row.patch, row.front_line.or(row.rear_line)) {
            add(patch.device, network(cable), 1, if row.switch.is_some() { 1 } else { 3 });
        }
        if let (Some(outlet), Some(cable)) = (row.outlet, row.rear_line.or(row.front_line)) {
            add(outlet.device, network(cable), 2, if row.switch.is_some() { 1 } else { 3 });
        }
    }
    best.into_iter().map(|(id, (_, connection))| (id, connection)).collect()
}

pub(super) fn compare(a: Connection, b: Connection, route: Option<Route>) -> std::cmp::Ordering {
    if route.is_some_and(|r| r.reverse && r.line.is_none()) {
        b.network.position.cmp(&a.network.position).then_with(|| a.key().cmp(&b.key()))
    } else {
        a.key().cmp(&b.key())
    }
}
