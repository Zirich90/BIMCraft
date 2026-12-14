//! A port's load follows explicit terminal links and automatic junctions only.
use crate::model::{Element, Guid, Model};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct Load {
    pub devices: BTreeSet<Guid>,
    pub missing: Vec<Guid>,
    pub known: f64,
}

pub fn connected_load(model: &Model, port: Guid) -> Load {
    let mut result = Load::default();
    let Some(Element::ElectricalTerminal(source)) = model.elements.get(port) else { return result };
    let mut routes = BTreeMap::<Guid, Vec<_>>::new();
    let mut boxes = BTreeMap::<Guid, Vec<Guid>>::new();
    let mut pending = Vec::new();
    let mut terminals = BTreeMap::<Guid, BTreeSet<Guid>>::new();
    for (_, guid, element) in model.elements.with_guids() {
        match element {
            Element::Wire(w) if w.feeder.is_none() => {
                let head = w.route.unwrap_or(guid);
                for link in &w.connections {
                    if link.terminal == Some(port) {
                        pending.push(head);
                    }
                    if matches!(model.elements.get(link.device),Some(Element::Component(c)) if c.automatic_junction) {
                        boxes.entry(link.device).or_default().push(head);
                    }
                    routes.entry(head).or_default().push(link);
                }
            }
            Element::ElectricalLine(line) if line.source == source.device && line.terminals.contains(&port) => {
                result.devices.extend(line.members().chain(line.isolators.iter().copied()));
                for &terminal in &line.terminals {
                    if let Some(Element::ElectricalTerminal(t)) = model.elements.get(terminal) {
                        terminals.entry(t.device).or_default().insert(terminal);
                    }
                }
            }
            _ => {}
        }
    }
    while let Some(head) = pending.pop() {
        let Some(links) = routes.remove(&head) else { continue };
        for link in links {
            if let Some(connected) = boxes.get(&link.device) {
                pending.extend(connected);
                continue;
            }
            result.devices.insert(link.device);
            if let Some(terminal) = link.terminal {
                terminals.entry(link.device).or_default().insert(terminal);
            }
        }
    }
    result.devices.remove(&source.device);
    // Old logical lines may identify a device without identifying its terminal.
    // Infer only a unique compatible input; ambiguous loads stay unknown.
    let mut inputs = BTreeMap::<Guid, Vec<Option<f64>>>::new();
    for (_, guid, element) in model.elements.with_guids() {
        let Element::ElectricalTerminal(t) = element else { continue };
        if !result.devices.contains(&t.device)
            || t.purpose != source.purpose
            || (!t.system.is_empty() && !source.system.is_empty() && t.system != source.system)
            || terminals.get(&t.device).is_some_and(|ports| !ports.contains(&guid))
        {
            continue;
        }
        inputs.entry(t.device).or_default().push(t.load_ma);
    }
    for &device in &result.devices {
        match inputs.get(&device).map(Vec::as_slice) {
            Some([Some(ma)]) => result.known += ma,
            _ => result.missing.push(device),
        }
    }
    result
}

mod dynamic;
pub use dynamic::{LineReport, Topology, line_report};

// Keep the port identity for the source total. Two inputs on one device are ambiguous within a line.
pub(super) fn inputs<'a>(
    m: &'a Model,
    line: &crate::model::ElectricalLine,
) -> BTreeMap<Guid, Option<(Guid, &'a crate::model::ElectricalTerminal)>> {
    let mut inputs = BTreeMap::new();
    for &g in &line.terminals {
        if let Some(Element::ElectricalTerminal(t)) = m.elements.get(g)
            && t.device != line.source
            // The second transit terminal carries the line, not another device load.
            && !(line.isolators.contains(&t.device) && t.standby_ma.is_none() && t.fire_ma.is_none())
        {
            inputs.entry(t.device).and_modify(|v| *v = None).or_insert(Some((g, t)));
        }
    }
    inputs
}
