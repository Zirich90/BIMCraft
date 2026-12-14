//! Physical cable routes and their ownership by logical lines. Never infer links from proximity.
pub mod directory;
#[cfg(test)]
mod directory_tests;
pub mod group;
#[cfg(test)]
mod group_tests;
use super::{
    lines::{ElectricalLine, ElectricalTerminal, RouteSystems, system_key},
    route_head,
    systems::System,
};
use crate::{
    commands::{R, edit, flag, only},
    engine::{Command, Session},
    model::{Element, Guid, Id, MAX_POINTS, Model},
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const NETWORK: Command = edit(
    "electrical_network",
    "Review Cable Network",
    &[],
    "{apply?:bool} audit physical routes, report line membership and unresolved connections. Apply creates only unambiguous port lines in one undo step",
    review,
);

#[derive(Default)]
struct Route {
    pieces: Vec<Guid>,
    ports: Vec<Guid>,
    boxes: BTreeSet<Guid>,
    manual: BTreeSet<Id>,
    unnamed: bool,
    length: f64,
}

#[derive(Default)]
struct Network {
    routes: BTreeMap<Guid, Route>,
    candidates: BTreeMap<Guid, ElectricalLine>,
    automatic: BTreeMap<Guid, Id>,
    reasons: BTreeMap<Guid, &'static str>,
}

fn terminal(m: &Model, g: Guid) -> Option<&ElectricalTerminal> {
    match m.elements.get(g)? {
        Element::ElectricalTerminal(t) => Some(t),
        _ => None,
    }
}

pub fn is_output(m: &Model, t: &ElectricalTerminal) -> bool {
    if let Some(output) = t.output {
        return output;
    }
    t.limit_ma.is_some()
        || (matches!(t.purpose.as_str(), "als" | "dc")
            && matches!(m.elements.get(t.device),Some(Element::Component(c)) if c.family=="Fire Alarm Panel" || c.family==m.language.word("Fire Alarm Panel")))
}

impl Network {
    fn collect(m: &Model, measure: bool) -> Self {
        let mut net = Self::default();
        let mut lengths = BTreeMap::<Guid, f64>::new();
        let mut occupied = BTreeSet::new();
        let mut manual_pairs = BTreeSet::new();
        let mut trunks = BTreeMap::<Guid, Vec<Guid>>::new();
        let systems = RouteSystems::for_model(m);
        for (id, g, e) in m.elements.with_guids() {
            match e {
                Element::Wire(w) => {
                    let owner = w.feeder.as_ref().map_or(g, |f| f.wire);
                    let head = route_head(m, owner);
                    if measure {
                        *lengths.entry(head).or_default() += m.run_geom(e).map_or(0., |v| v.length());
                    }
                    if w.feeder.is_some() {
                        continue;
                    }
                    let r = net.routes.entry(head).or_default();
                    r.pieces.push(g);
                    for link in &w.connections {
                        if matches!(m.elements.get(link.device),Some(Element::Component(c)) if c.automatic_junction) {
                            r.boxes.insert(link.device);
                        } else if let Some(port) = link.terminal {
                            r.ports.push(port);
                        } else {
                            r.unnamed = true;
                        }
                    }
                }
                Element::ElectricalLine(l) if l.automatic => {
                    for g in &l.segments {
                        net.automatic.insert(route_head(m, *g), id);
                    }
                }
                Element::ElectricalLine(l) => {
                    occupied.extend(l.terminals.iter().copied());
                    if let Some(profile) = l.system_profile() {
                        manual_pairs.extend(l.members().skip(1).map(|device| (l.source, device, profile)));
                    }
                    for g in &l.segments {
                        net.routes.entry(route_head(m, *g)).or_default().manual.insert(id);
                    }
                }
                _ => {}
            }
        }
        for (&head, r) in &mut net.routes {
            r.length = lengths.get(&head).copied().unwrap_or_default();
            if r.ports.len() == 2 {
                for &b in &r.boxes {
                    trunks.entry(b).or_default().push(head);
                }
            }
        }
        // A spur has one named load and one explicit junction on a unique trunk.
        let mut spurs = BTreeMap::<Guid, Vec<Guid>>::new();
        for (&h, r) in &net.routes {
            if r.ports.len() == 1
                && r.boxes.len() == 1
                && let Some(b) = r.boxes.first()
                && let Some([main]) = trunks.get(b).map(Vec::as_slice)
            {
                spurs.entry(*main).or_default().push(h);
            }
        }
        for (&h, r) in &net.routes {
            if !r.manual.is_empty() {
                continue;
            }
            let result = (|| {
                if r.unnamed {
                    return Err("unnamed");
                }
                if r.ports.len() < 2 {
                    return Err(if r.boxes.is_empty() { "open" } else { "junction" });
                }
                let [a, b] = r.ports.as_slice() else { return Err("ambiguous") };
                let profile = systems.system(h).ok().flatten().and_then(System::named).filter(|p| *p != System::Sks).ok_or("system")?;
                let compatible = |g| {
                    terminal(m, g).filter(|t| {
                        t.network_port.is_none()
                            && !t.purpose.is_empty()
                            && !occupied.contains(&g)
                            && system_key(&t.system) == profile.code()
                    })
                };
                let (ta, tb) = (compatible(*a).ok_or("port")?, compatible(*b).ok_or("port")?);
                if ta.device == tb.device || ta.purpose != tb.purpose {
                    return Err("port");
                }
                let (source, input, out_port, in_port) = match (is_output(m, ta), is_output(m, tb)) {
                    (true, false) => (ta, tb, *a, *b),
                    (false, true) => (tb, ta, *b, *a),
                    _ => return Err("source"),
                };
                if manual_pairs.contains(&(source.device, input.device, profile)) {
                    return Err("manual_link");
                }
                let mut line = ElectricalLine {
                    automatic: true,
                    source: source.device,
                    devices: vec![input.device],
                    terminals: vec![out_port, in_port],
                    segments: r.pieces.clone(),
                    profile: Some(profile),
                    system: profile.code().to_owned(),
                    branches: vec![],
                    ring_to: None,
                    mark_prefix: source.name.clone(),
                    diagram_color: None,
                    ugo_color: None,
                    isolators: vec![],
                    locked_marks: vec![],
                    addressing: None,
                };
                let mut seen = BTreeSet::from([source.device, input.device]);
                for &spur in spurs.get(&h).into_iter().flatten() {
                    let branch = &net.routes[&spur];
                    let port = branch.ports[0];
                    if !branch.manual.is_empty() || branch.unnamed || systems.system(spur).ok().flatten() != Some(profile.code()) {
                        continue;
                    }
                    let Some(t) = compatible(port) else { continue };
                    if is_output(m, t)
                        || t.purpose != source.purpose
                        || manual_pairs.contains(&(source.device, t.device, profile))
                        || !seen.insert(t.device)
                    {
                        continue;
                    }
                    line.branches.push(super::lines::ElectricalBranch { from: source.device, devices: vec![t.device] });
                    line.terminals.push(port);
                    line.segments.extend(&branch.pieces);
                }
                if line.segments.len() > MAX_POINTS || line.terminals.len() > MAX_POINTS {
                    return Err("limit");
                }
                Ok(line)
            })();
            match result {
                Ok(line) => {
                    net.candidates.insert(h, line);
                }
                Err(reason) => {
                    net.reasons.insert(h, reason);
                }
            }
        }
        net
    }

    fn apply(&self, m: &mut Model, before: Option<&Model>) {
        let mut keep = BTreeSet::new();
        for (&head, line) in &self.candidates {
            let existing = self.automatic.get(&head).copied();
            if let Some(id) = existing {
                keep.insert(id);
                if let Some(Element::ElectricalLine(old)) = m.elements.get(id)
                    && !m.is_pinned(id)
                {
                    let mut line = line.clone();
                    line.addressing.clone_from(&old.addressing);
                    super::addresses::retain(&mut line);
                    if *old != line {
                        m.elements.insert(id, Element::ElectricalLine(line));
                    }
                }
            } else if before.is_none_or(|old| {
                line.segments.iter().any(|&g| match (old.elements.get(g), m.elements.get(g)) {
                    (Some(Element::Wire(a)), Some(Element::Wire(b))) => a.connections != b.connections || a.route != b.route,
                    _ => true,
                }) || line.terminals.iter().any(|&g| old.elements.get(g) != m.elements.get(g))
            }) {
                keep.insert(m.insert(Element::ElectricalLine(line.clone())));
            }
        }
        let obsolete: Vec<_> = m
            .elements
            .iter()
            .filter_map(|(&id, e)| {
                matches!(e,Element::ElectricalLine(l) if l.automatic && !keep.contains(&id) && !m.is_pinned(id)).then_some(id)
            })
            .collect();
        for id in obsolete {
            m.elements.remove(id);
        }
    }

    fn report(&self, m: &Model) -> Value {
        let mut ready = BTreeSet::new();
        for l in self.candidates.values() {
            ready.extend(l.segments.iter().map(|&g| route_head(m, g)));
        }
        let mut rows = Vec::new();
        let mut unassigned = 0;
        let mut available = 0;
        for (&h, r) in &self.routes {
            let Some(Element::Wire(w)) = m.elements.get(h) else { continue };
            let line = r.manual.first().or_else(|| self.automatic.get(&h));
            let status = if r.manual.len() > 1 {
                "multiple"
            } else if !r.manual.is_empty() {
                "manual"
            } else if line.is_some() {
                "automatic"
            } else {
                unassigned += 1;
                if ready.contains(&h) {
                    available += 1;
                    "ready"
                } else {
                    self.reasons.get(&h).copied().unwrap_or("ambiguous")
                }
            };
            let mark = line.and_then(|id| match m.elements.get(*id) {
                Some(Element::ElectricalLine(l)) => Some(&l.mark_prefix),
                _ => None,
            });
            let ports: Vec<_> = r
                .ports
                .iter()
                .filter_map(|&g| terminal(m, g).map(|t| json!({"id":m.elements.id(g),"device":m.elements.id(t.device),"name":t.name})))
                .collect();
            rows.push(json!({"wire":m.elements.id(h),"guid":h,"line":line,"mark":mark,"system":w.system,"status":status,"ports":ports,
                "length_mm":r.length,"reserve_percent":w.reserve,"total_mm":r.length*(1.+w.reserve/100.)}));
        }
        rows.sort_by_key(|v| v["wire"].as_u64());
        json!({"rows":rows,"unassigned":unassigned,"ready":available})
    }
}

fn review(s: &mut Session, p: &Value) -> R {
    only(NETWORK.id, p, &["apply"])?;
    let mut net = Network::collect(&s.model, true);
    if flag(NETWORK.id, p, "apply")? && net.candidates.keys().any(|g| !net.automatic.contains_key(g)) {
        net.apply(s.model_mut(), None);
        net = Network::collect(&s.model, true);
    }
    Ok(net.report(&s.model))
}

pub(crate) fn follow(m: &mut Model, before: &Model, command: &str) {
    if matches!(
        command,
        "wire"
            | "carrier_edit"
            | "wire_edit"
            | "wire_connect"
            | "wire_tee"
            | "electrical_terminal"
            | "move"
            | "delete"
            | "split"
            | "attach_carrier_wires"
    ) && (!m.rare("electricalterminal").is_empty() || !before.rare("electricalterminal").is_empty())
    {
        Network::collect(m, false).apply(m, Some(before));
    }
}

pub fn report(m: &Model) -> Value {
    Network::collect(m, true).report(m)
}
