//! A read-only projection of one model revision. IDs are local to that snapshot.
use super::{route_head, system_key};
use crate::model::{Element, Guid, Id, Model};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Root,
    System(String),
    Line(Id),
    Branch(Id),
    Unlinked,
    Devices,
    Cables,
    Carriers,
    Object(Id),
    SharedCarrier(Id),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub kind: Kind,
    pub children: Vec<Node>,
}

impl Node {
    fn new(kind: Kind) -> Self {
        Self { kind, children: vec![] }
    }

    pub fn object(&self) -> Option<Id> {
        match self.kind {
            Kind::Object(id) | Kind::SharedCarrier(id) => Some(id),
            _ => None,
        }
    }

    /// Physical objects only. A cable includes every segment and its feeders.
    pub fn ids(&self) -> BTreeSet<Id> {
        let mut ids = BTreeSet::new();
        self.collect(&mut ids);
        ids
    }

    fn collect(&self, ids: &mut BTreeSet<Id>) {
        ids.extend(self.object());
        for child in &self.children {
            child.collect(ids);
        }
    }
}

#[derive(Default)]
struct Cable {
    pieces: Vec<Id>,
    carriers: BTreeSet<Id>,
    ends: BTreeSet<Guid>,
}

#[derive(Default)]
struct Group {
    devices: Vec<Id>,
    cables: BTreeSet<Guid>,
    carriers: BTreeSet<Id>,
}

impl Group {
    fn append(mut self, parent: &mut Node, routes: &BTreeMap<Guid, Cable>, shared: &BTreeSet<Id>, m: &Model) {
        let mut devices = Node::new(Kind::Devices);
        let mut seen = BTreeSet::new();
        devices.children.extend(self.devices.into_iter().filter(|id| seen.insert(*id)).map(|id| Node::new(Kind::Object(id))));
        let mut cables = Node::new(Kind::Cables);
        for head in self.cables {
            let (Some(route), Some(id)) = (routes.get(&head), m.elements.id(head)) else { continue };
            let mut cable = Node::new(Kind::Object(id));
            cable.children.extend(route.pieces.iter().filter(|&&piece| piece != id).map(|&piece| Node::new(Kind::Object(piece))));
            cables.children.push(cable);
            self.carriers.extend(&route.carriers);
        }
        let mut carriers = Node::new(Kind::Carriers);
        carriers.children.extend(
            self.carriers.into_iter().map(|id| Node::new(if shared.contains(&id) { Kind::SharedCarrier(id) } else { Kind::Object(id) })),
        );
        parent.children.extend([devices, cables, carriers].into_iter().filter(|n| !n.children.is_empty()));
    }
}

pub fn directory(m: &Model) -> Node {
    let mut routes = BTreeMap::<Guid, Cable>::new();
    let mut equipment = BTreeSet::new();
    let mut unused = BTreeSet::new();
    for (id, g, e) in m.elements.with_guids() {
        match e {
            Element::Wire(w) => {
                let head = route_head(m, w.feeder.as_ref().map_or(g, |f| f.wire));
                let cable = routes.entry(head).or_default();
                cable.pieces.push(id);
                cable.ends.extend(w.connections.iter().map(|c| c.device).chain(w.source).chain(w.devices.iter().copied()));
                cable
                    .carriers
                    .extend(w.carrier.into_iter().chain(w.connections.iter().filter_map(|c| c.carrier)).filter_map(|g| m.elements.id(g)));
            }
            Element::CableCarrier(_) => {
                unused.insert(id);
            }
            Element::ElectricalTerminal(t) => {
                equipment.insert(t.device);
            }
            Element::Component(c) if !c.systems.is_empty() || c.automatic_junction || crate::low_voltage::marking::eligible(m, id) => {
                equipment.insert(g);
            }
            _ => {}
        }
    }
    let mut shared = BTreeSet::new();
    for route in routes.values() {
        equipment.extend(&route.ends);
        for &id in &route.carriers {
            if !unused.remove(&id) {
                shared.insert(id);
            }
        }
    }
    let mut systems = BTreeMap::<String, Node>::new();
    let mut assigned = BTreeSet::new();
    let mut linked = BTreeMap::<Id, BTreeSet<String>>::new();
    for (&id, e) in m.elements.iter() {
        let Element::ElectricalLine(l) = e else { continue };
        let key = l.system_profile().map_or_else(|| system_key(&l.system), |p| p.code().to_owned());
        let mut line = Node::new(Kind::Line(id));
        let mut trunk = Group::default();
        trunk.devices.extend(
            std::iter::once(l.source).chain(l.devices.iter().copied()).chain(l.isolators.iter().copied()).filter_map(|g| m.elements.id(g)),
        );
        let mut spurs = Vec::new();
        let mut by_device = BTreeMap::new();
        for b in &l.branches {
            let Some(from) = m.elements.id(b.from) else { continue };
            let mut spur = Group::default();
            spur.devices.push(from);
            for &g in &b.devices {
                by_device.insert(g, spurs.len());
                spur.devices.extend(m.elements.id(g));
            }
            spurs.push((from, spur));
        }
        let members: BTreeSet<_> = l.members().collect();
        let heads: BTreeSet<_> = l.segments.iter().map(|&g| route_head(m, g)).collect();
        for head in heads {
            let Some(route) = routes.get(&head) else { continue };
            assigned.insert(head);
            // Only a connection to a branch member places a route on a spur.
            // An ambiguous or unlocated route remains at line level.
            let targets: BTreeSet<_> = route.ends.iter().filter_map(|g| by_device.get(g).copied()).collect();
            let group = match targets.first() {
                Some(&index) if targets.len() == 1 => &mut spurs[index].1,
                _ => &mut trunk,
            };
            group.cables.insert(head);
            group.devices.extend(route.ends.iter().filter(|g| !members.contains(g)).filter_map(|g| m.elements.id(*g)));
        }
        trunk.append(&mut line, &routes, &shared, m);
        for (from, spur) in spurs {
            let mut branch = Node::new(Kind::Branch(from));
            spur.append(&mut branch, &routes, &shared, m);
            line.children.push(branch);
        }
        for item in line.ids() {
            linked.entry(item).or_default().insert(key.clone());
        }
        // The camera's horizontal cable is also part of the surveillance system.
        use crate::low_voltage::systems::System;
        if super::super::sks::managed(l)
            && l.members().any(|g| matches!(m.elements.get(g), Some(Element::Component(c))
                if c.systems.contains(&System::Sot) && m.families.get(&c.family).is_some_and(|f| f.category == crate::family::Category::Camera)))
        {
            let sot = System::Sot.code().to_owned();
            for id in line.ids() {
                linked.entry(id).or_default().insert(sot.clone());
            }
            systems.entry(sot.clone()).or_insert_with(|| Node::new(Kind::System(sot))).children.push(line.clone());
        }
        systems.entry(key.clone()).or_insert_with(|| Node::new(Kind::System(key))).children.push(line);
    }
    let mut loose = BTreeMap::<String, Group>::new();
    for (&head, route) in &routes {
        if assigned.contains(&head) {
            continue;
        }
        let Some(Element::Wire(w)) = m.elements.get(head) else { continue };
        let key = system_key(&w.system);
        let group = loose.entry(key.clone()).or_default();
        group.cables.insert(head);
        for id in route.ends.iter().filter_map(|&g| m.elements.id(g)) {
            group.devices.push(id);
            linked.entry(id).or_default().insert(key.clone());
        }
    }
    for g in equipment {
        let (Some(id), Some(Element::Component(c))) = (m.elements.id(g), m.elements.get(g)) else { continue };
        if c.systems.is_empty() && !linked.contains_key(&id) {
            loose.entry(String::new()).or_default().devices.push(id);
        }
        for p in &c.systems {
            if !linked.get(&id).is_some_and(|keys| keys.contains(p.code())) {
                loose.entry(p.code().into()).or_default().devices.push(id);
            }
        }
    }
    for id in unused {
        if let Some(Element::CableCarrier(run)) = m.elements.get(id) {
            loose.entry(system_key(&run.system)).or_default().carriers.insert(id);
        }
    }
    for (key, group) in loose {
        let mut node = Node::new(Kind::Unlinked);
        group.append(&mut node, &routes, &shared, m);
        systems.entry(key.clone()).or_insert_with(|| Node::new(Kind::System(key))).children.push(node);
    }
    Node { kind: Kind::Root, children: systems.into_values().collect() }
}
