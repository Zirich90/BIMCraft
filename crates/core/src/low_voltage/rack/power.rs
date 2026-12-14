//! Rack supply is a view of actual AC terminals and cables, without a second connection database.
use super::{Component, Element, Id, Kind, Layout, Model, Session, component, grid, members};
use crate::commands::{R, edit, element_id, only, other, type_param};
use crate::engine::Command;
use crate::low_voltage::{device_path, lines};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub mod loads;
pub mod poe;
pub const UPS: &str = "Rack UPS";
pub const PDU: &str = "Rack PDU";
pub const UPS_RU: &str = "ИБП 19″";
pub const PDU_RU: &str = "Блок розеток PDU 19″";
pub fn output_count(family: &str) -> usize {
    match family {
        UPS | UPS_RU => 4,
        PDU | PDU_RU => 8,
        _ => 0,
    }
}
pub fn label(name: &str, ru: bool) -> &str {
    match name {
        UPS if ru => UPS_RU,
        PDU if ru => PDU_RU,
        _ => name,
    }
}
pub(super) fn provision(s: &mut Session, id: Id, family: &str, active: bool) -> Result<(), String> {
    let n = output_count(family);
    if !active && n == 0 {
        return Ok(());
    }
    let ru = s.model.language.code() == "ru";
    for i in 0..=n {
        let name = if i == 0 { if ru { "Ввод A" } else { "Input A" }.to_owned() } else { format!("OUT {i:02}") };
        lines::electrical_terminal(s, &json!({"device":id,"system":"power","purpose":"ac","name":name,"output":i>0}))?;
    }
    Ok(())
}
const CMD: &str = "rack_supply";
pub(crate) const CONNECT: Command = edit(
    CMD,
    "Connect rack power",
    &[],
    "{from:output terminal,to:input terminal,type?:wire type} connect two AC jacks of different devices in one 19-inch cabinet",
    connect,
);
pub(crate) const INFO: Command =
    other("rack_power", "Rack power", "{cabinet:id|GUID} AC ports, sources, connected watts, PoE budgets and UPS runtime", info);

#[derive(Clone, Debug, Serialize)]
pub struct Port {
    pub id: Id,
    pub device: Id,
    pub name: String,
    pub output: bool,
    pub busy: bool,
    pub peer: Option<Id>,
    pub cable: Option<Id>,
}
#[derive(Default)]
pub struct Circuit {
    pub ports: BTreeMap<Id, Port>,
    upstream: BTreeMap<Id, Vec<Id>>,
}
impl Circuit {
    pub fn read(m: &Model) -> Self {
        let mut result = Self::default();
        let mut routes = BTreeMap::<_, Vec<_>>::new();
        let mut logical = BTreeSet::new();
        for (&id, e) in m.elements.iter() {
            match e {
                Element::ElectricalTerminal(t) if t.purpose == "ac" && t.system == "power" && t.network_port.is_none() => {
                    if let (Some(device), Some(output)) = (m.elements.id(t.device), t.output) {
                        result.ports.insert(id, Port { id, device, name: t.name.clone(), output, busy: false, peer: None, cable: None });
                    }
                }
                Element::Wire(w) if w.feeder.is_none() => {
                    for c in &w.connections {
                        if let Some(port) = c.terminal.and_then(|g| m.elements.id(g)) {
                            routes.entry(w.route.unwrap_or_else(|| m.guid(id))).or_default().push((port, id));
                        }
                    }
                }
                Element::ElectricalLine(line) => logical.extend(line.terminals.iter().copied()),
                _ => {}
            }
        }
        for p in result.ports.values_mut() {
            p.busy = logical.contains(&m.guid(p.id));
        }
        for ends in routes.values() {
            for &(port, _) in ends {
                if let Some(p) = result.ports.get_mut(&port) {
                    p.busy = true;
                }
            }
            let [(a, first), (b, last)] = ends.as_slice() else { continue };
            let (Some(x), Some(y)) = (result.ports.get(a), result.ports.get(b)) else { continue };
            if x.output == y.output {
                continue;
            }
            let (src, dst) = if x.output { (x.device, y.device) } else { (y.device, x.device) };
            result.upstream.entry(dst).or_default().push(src);
            for (id, peer) in [(a, b), (b, a)] {
                if let Some(p) = result.ports.get_mut(id) {
                    p.peer = Some(*peer);
                    if first == last {
                        p.cable = Some(*first);
                    }
                }
            }
        }
        result
    }
    pub fn on(&self, id: Id) -> impl Iterator<Item = &Port> {
        self.ports.values().filter(move |p| p.device == id)
    }
    fn ancestors(&self, start: Id) -> BTreeSet<Id> {
        let mut todo = vec![start];
        let mut found = BTreeSet::new();
        while let Some(id) = todo.pop() {
            if found.insert(id)
                && let Some(parents) = self.upstream.get(&id)
            {
                todo.extend(parents);
            }
        }
        found
    }
    pub fn status(&self, m: &Model, id: Id) -> &'static str {
        let Some(sources) = self.upstream.get(&id) else {
            return if self.on(id).any(|p| !p.output && p.busy) { "unverified" } else { "unconnected" };
        };
        let mut seen = BTreeSet::new();
        let mut backed = 0;
        let mut missing = false;
        for &source in sources {
            let chain = self.ancestors(source);
            if !chain.is_disjoint(&seen) {
                return "common_source";
            }
            let mut ups = false;
            for &v in &chain {
                let Ok(c) = component(m, v) else { continue };
                match c.family.as_str() {
                    UPS | UPS_RU => ups = true,
                    PDU | PDU_RU if !self.upstream.contains_key(&v) => missing = true,
                    _ => {}
                }
            }
            seen.extend(chain);
            backed += usize::from(ups);
        }
        if missing {
            "unfed"
        } else if sources.len() > 1 {
            if backed == sources.len() { "separate_ups" } else { "two_feeds" }
        } else if backed == 1 {
            "ups"
        } else {
            "single"
        }
    }
    pub fn valid_pair(&self, from: &Port, to: &Port) -> Result<(), String> {
        if !from.output || to.output {
            return Err("Выберите выход и ввод питания".into());
        }
        if from.busy || to.busy {
            return Err("Разъём уже занят".into());
        }
        if self.ancestors(from.device).contains(&to.device) {
            return Err("Замкнутая цепь питания".into());
        }
        if self.upstream.get(&to.device).is_some_and(|v| v.contains(&from.device)) {
            return Err("Выберите другой источник для второго ввода".into());
        }
        Ok(())
    }
}
pub(super) fn check(m: &Model) -> Result<(), String> {
    let graph = Circuit::read(m);
    for (&id, parents) in &graph.upstream {
        if let Ok(c) = component(m, id)
            && matches!(c.rack, Some(Layout::Member { .. }))
            && parents.iter().any(|p| graph.ancestors(*p).contains(&id))
        {
            return Err("Замкнутая цепь питания в шкафу".into());
        }
    }
    Ok(())
}
fn info(s: &mut Session, p: &Value) -> R {
    only("rack_power", p, &["cabinet"])?;
    let m = &s.model;
    let id = element_id("rack_power", m, &p["cabinet"])?;
    if grid(m, component(m, id)?).is_none_or(|g| g.kind != Kind::Rack) {
        return Err("Select a rack".into());
    }
    let graph = Circuit::read(m);
    let devices = members(m, m.guid(id))
        .filter_map(|(device, _, _, slot, _)| {
            let ports = graph.on(device).collect::<Vec<_>>();
            (!ports.is_empty()).then(|| json!({"device":device,"slot":slot,"ports":ports,"status":graph.status(m,device)}))
        })
        .collect::<Vec<_>>();
    Ok(json!({"devices":devices,"loads":loads::report(m,m.guid(id),&graph)}))
}
fn connect(s: &mut Session, p: &Value) -> R {
    only(CMD, p, &["from", "to", "type"])?;
    let m = &s.model;
    let graph = Circuit::read(m);
    let port = |key: &str| graph.ports.get(&element_id(CMD, m, &p[key])?).ok_or_else(|| "Нужны клеммы питания переменного тока".to_owned());
    let (a, b) = (port("from")?, port("to")?);
    graph.valid_pair(a, b)?;
    let (src, dst) = (component(m, a.device)?, component(m, b.device)?);
    let Some(Layout::Member { cabinet, .. }) = src.rack else { return Err("Выберите прибор в шкафу".into()) };
    if !super::front::shared(src, dst)
        || m.elements.id(cabinet).and_then(|i| component(m, i).ok()).and_then(|c| grid(m, c)).is_none_or(|g| g.kind != Kind::Rack)
    {
        return Err("Оба прибора должны быть в одной стойке".into());
    }
    let contact = |c: &Component, end: &Port| -> Result<_, String> {
        let [lo, hi] = super::bounds(m, c)?;
        let ids = graph.on(end.device).map(|p| p.id).collect::<Vec<_>>();
        let n = ids.iter().position(|i| *i == end.id).ok_or("Missing port")?;
        let point = [lo[0] + (hi[0] - lo[0]) * (n as f64 + 0.5) / ids.len() as f64, hi[1], (lo[2] + hi[2]) / 2.];
        Ok((m.fixed_wire_contact(c, point), json!({"device":end.device,"terminal":end.id,"point":point})))
    };
    let (start, from) = contact(src, a)?;
    let (end, to) = contact(dst, b)?;
    let params = json!({"system":"power","type":type_param(CMD,p,m,"wire")?,"level":src.level,"start_connection":from,"end_connection":to});
    device_path::make_wire_path(s, &params, &[start, end])
}

// Keep external runs, branches and routed feeds visible. Only a direct lead wholly
// inside a single cabinet belongs exclusively to the cabinet view and 3D.
pub fn internal(m: &Model, id: Id) -> bool {
    let Some(Element::Wire(w)) = m.elements.get(id) else { return false };
    let [a, b] = w.connections.as_slice() else { return false };
    if w.system != "power" || w.route.is_some() || w.carrier.is_some() || w.mount.is_some() || w.feeder.is_some() {
        return false;
    }
    for c in &w.connections {
        if c.dynamic || c.landing.is_some() || c.carrier.is_some() || c.surface.is_some() {
            return false;
        }
        let Some(Element::ElectricalTerminal(t)) = c.terminal.and_then(|g| m.elements.get(g)) else { return false };
        if t.purpose != "ac" || t.system != "power" {
            return false;
        }
    }
    let (Some(Element::Component(x)), Some(Element::Component(y))) = (m.elements.get(a.device), m.elements.get(b.device)) else {
        return false;
    };
    super::front::shared(x, y)
}

pub(super) fn follow(m: &mut Model) -> Result<(), String> {
    let mut changes = Vec::new();
    for (&id, e) in m.elements.iter() {
        let Element::Wire(w) = e else { continue };
        if !internal(m, id) {
            continue;
        }
        let mut run = w.clone();
        for c in &w.connections {
            let Some(Element::Component(device)) = m.elements.get(c.device) else { continue };
            let [x, y, z] = m.fixed_wire_contact(device, c.point);
            let offset = z - m.elevation(w.level);
            if c.end == 0 {
                run.start = super::P2(x, y);
                run.offset = offset;
            } else {
                run.end = super::P2(x, y);
                run.end_offset = Some(offset);
            }
        }
        if &run != w {
            if m.is_pinned(id) {
                return Err("Кабель питания закреплён".into());
            }
            changes.push((id, run));
        }
    }
    for (id, run) in changes {
        m.elements.insert(id, Element::Wire(run));
    }
    Ok(())
}
