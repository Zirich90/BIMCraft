//! Build the exact batch the editor previews. All writes still go through the existing commands.
use super::{Element, Guid, Id, Model, RouteSystems, Session, System, route_head, system_key, terminal};
use crate::low_voltage::{network::directory::directory, ports::device_system};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub const NOTE: &str = "Network note";
#[derive(Debug)]
pub struct Preview {
    pub commands: Vec<(&'static str, Value)>,
    pub model: Arc<Model>,
}

#[derive(Default, Clone, PartialEq)]
pub struct Changes {
    pub note: Option<String>,
    pub primary: Option<System>,
    pub additional: Option<Vec<System>>,
    pub system: Option<System>,
    pub cable: Option<String>,
    pub reserve: Option<f64>,
}

#[derive(Default)]
pub struct Group {
    pub devices: BTreeSet<Id>,
    pub cables: BTreeSet<Id>,
    pub segments: BTreeSet<Id>,
    pub skipped: usize,
}

impl Group {
    pub fn new(m: &Model, selection: &[Id]) -> Self {
        let mut group = Self::default();
        let objects = directory(m).ids();
        let mut heads = BTreeSet::new();
        for id in selection.iter().copied().collect::<BTreeSet<_>>() {
            match m.elements.get(id) {
                Some(Element::Component(_)) if objects.contains(&id) => {
                    group.devices.insert(id);
                }
                Some(Element::Wire(w)) => {
                    heads.insert(route_head(m, w.feeder.as_ref().map_or(m.guid(id), |f| f.wire)));
                }
                _ => group.skipped += 1,
            }
        }
        group.cables.extend(heads.iter().filter_map(|g| m.elements.id(*g)));
        for (id, g, e) in m.elements.with_guids() {
            if matches!(e,Element::Wire(w) if w.feeder.is_none() && heads.contains(&w.route.unwrap_or(g))) {
                group.segments.insert(id);
            }
        }
        group
    }

    pub fn preview(&self, m: &Arc<Model>, edit: &Changes) -> Result<Preview, String> {
        let mut batch = Vec::new();
        let guids = |ids: &BTreeSet<Id>| ids.iter().map(|id| m.guid(*id)).collect::<Vec<_>>();
        if let Some(note) = &edit.note {
            if m.parameters.get(NOTE).is_some_and(|p| p.read_only) {
                return Err("Примечание сети доступно только для чтения.".into());
            }
            let ids: Vec<_> = self
                .devices
                .iter()
                .chain(&self.segments)
                .copied()
                .filter(|&id| {
                    m.elements.get(id).and_then(Element::params).and_then(|p| p.get(NOTE)).and_then(Value::as_str).unwrap_or_default()
                        != note
                })
                .map(|id| m.guid(id))
                .collect();
            if !ids.is_empty() {
                if !m.parameters.contains_key(NOTE) {
                    batch.push(("parameter", json!({"name":NOTE,"categories":["component","wire"],"kind":"text"})));
                }
                batch.push(("modify", json!({"ids":ids,"params":{(NOTE):note}})));
            }
        }
        if edit.primary.is_some() || edit.additional.is_some() {
            let mut by_systems = BTreeMap::<Vec<System>, Vec<Guid>>::new();
            for &id in &self.devices {
                let Some(Element::Component(c)) = m.elements.get(id) else { continue };
                let Some(primary) = edit.primary.or_else(|| c.systems.first().copied()) else {
                    if edit.additional.as_ref().is_some_and(|v| !v.is_empty()) {
                        return Err(format!("#{id} · Сначала задайте основную систему учёта."));
                    }
                    continue;
                };
                let extra = edit.additional.as_deref().unwrap_or_else(|| c.systems.get(1..).unwrap_or_default());
                let mut systems = vec![primary];
                systems.extend(extra.iter().copied().filter(|s| *s != primary));
                if systems != c.systems {
                    by_systems.entry(systems).or_default().push(m.guid(id));
                }
            }
            for (systems, ids) in by_systems {
                batch.push(("modify", json!({"ids":ids,"systems":systems})));
            }
        }
        if self.segments.iter().filter_map(|id| m.run_of(*id)).any(|w| {
            edit.system.is_some_and(|s| s.code() != w.system)
                || edit.cable.as_ref().is_some_and(|c| *c != w.cable)
                || edit.reserve.is_some_and(|r| r != w.reserve)
        }) {
            let mut fields = json!({});
            if let Some(system) = edit.system {
                fields["system"] = json!(system.code());
            }
            if let Some(cable) = &edit.cable {
                fields["cable"] = json!(cable);
            }
            if let Some(reserve) = edit.reserve {
                fields["reserve"] = json!(reserve);
            }
            fields["ids"] = json!(guids(&self.segments));
            batch.push(("modify", fields));
        }
        let mut trial = Session::new();
        trial.model = Arc::clone(m);
        trial.transaction("Preview", |s| {
            for (cmd, params) in &batch {
                s.execute(cmd, params)?;
            }
            self.check_links(&s.model)
        })?;
        Ok(Preview { commands: batch, model: trial.model })
    }

    fn check_links(&self, m: &Model) -> Result<(), String> {
        let routes = RouteSystems::for_model(m);
        let selected = |g| m.elements.id(g).is_some_and(|id| self.devices.contains(&id));
        for (id, g, e) in m.elements.with_guids() {
            match e {
                Element::ElectricalLine(line) => {
                    let Some(profile) = line.system_profile() else { continue };
                    for device in line.members().chain(line.isolators.iter().copied()).filter(|&d| selected(d)) {
                        if let Some(Element::Component(c)) = m.elements.get(device)
                            && !c.systems.is_empty()
                            && !c.systems.contains(&profile)
                        {
                            return Err(format!(
                                "#{} · Добавьте систему {} линии #{id} к прибору.",
                                m.elements.id(device).unwrap_or_default(),
                                profile.code()
                            ));
                        }
                    }
                    if line.segments.iter().any(|&s| m.elements.id(s).is_some_and(|i| self.segments.contains(&i)))
                        || line.members().any(selected)
                    {
                        for &port in &line.terminals {
                            if let Some(t) = terminal(m, port)
                                && !t.system.is_empty()
                                && system_key(&t.system) != profile.code()
                            {
                                return Err(format!("#{id} · Порт «{}» несовместим с системой линии {}.", t.name, profile.code()));
                            }
                        }
                    }
                }
                Element::Wire(w) if w.feeder.is_none() => {
                    let wire = self.segments.contains(&id);
                    if !wire
                        && !w.connections.iter().any(|c| selected(c.device))
                        && !w.source.is_some_and(selected)
                        && !w.devices.iter().any(|&d| selected(d))
                    {
                        continue;
                    }
                    let system = routes.system(route_head(m, g)).map_err(|e| {
                        for (&line_id, element) in m.elements.iter() {
                            if let Element::ElectricalLine(line) = element
                                && line.segments.iter().any(|&s| route_head(m, s) == route_head(m, g))
                            {
                                return format!(
                                    "#{id} · Система кабеля «{}» не совпадает с системой «{}» линии #{line_id}.",
                                    w.system,
                                    crate::low_voltage::network_reports::network_name(line)
                                );
                            }
                        }
                        format!("#{id} · {e}")
                    })?;
                    let Some(system) = system else { continue };
                    let ends = w
                        .connections
                        .iter()
                        .map(|c| (c.device, c.terminal))
                        .chain(w.source.into_iter().chain(w.devices.iter().copied()).map(|d| (d, None)));
                    for (device, port) in ends {
                        let Some(Element::Component(c)) = m.elements.get(device) else { continue };
                        let device_id = m.elements.id(device).unwrap_or_default();
                        if let Some(t) = port.and_then(|p| terminal(m, p))
                            && !t.system.is_empty()
                        {
                            if system_key(&t.system) != system {
                                return Err(format!(
                                    "#{id} · Система кабеля {system} несовместима с портом «{}» ({}) прибора #{device_id}.",
                                    t.name, t.system
                                ));
                            }
                        } else if device_system(m, c).is_some_and(|s| s != system)
                            || (!c.systems.is_empty() && !c.systems.iter().any(|p| p.code() == system))
                        {
                            return Err(format!("#{id} · Система кабеля {system} несовместима с прибором #{device_id}."));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}
