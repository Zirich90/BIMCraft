//! Resolve a cable connection at the device, including the system of a named terminal.
use super::lines::{RouteSystems, route_head, route_members, system_key};
use crate::engine::Session;
use crate::family::{Category, ConnectorKind};
use crate::model::{Component, Element, Guid, Id, Model};

pub fn terminal_occupied(m: &Model, terminal: Guid, except: Option<(Id, u8)>) -> bool {
    m.elements.iter().any(|(&id,e)| matches!(e,Element::Wire(w) if w.feeder.is_none() && w.connections.iter().any(|c| c.terminal == Some(terminal) && except != Some((id,c.end)))))
}

pub fn device_system(m: &Model, device: &Component) -> Option<&'static str> {
    if let [profile] = device.systems.as_slice() {
        return Some(profile.code());
    }
    if !device.systems.is_empty() {
        return None;
    }
    match m.families.get(&device.family)?.category {
        Category::SmokeDetector | Category::HeatDetector | Category::CallPoint => Some("sps"),
        Category::Outlet => Some("power"),
        Category::Equipment if m.component_connectors(device).iter().any(|(c, _, _)| c.kind == ConnectorKind::Power) => Some("power"),
        _ => None,
    }
}

pub(super) fn connect(s: &mut Session, wire: Id, device: Id, end: u8, explicit: Option<Guid>) -> Result<Option<Guid>, String> {
    let m = &s.model;
    let Some(Element::Component(c)) = m.elements.get(device) else {
        return Err("Выберите прибор.".into());
    };
    let head = route_head(m, m.guid(wire));
    let systems = RouteSystems::for_model(m);
    let routed = systems.system(head)?;
    let default = device_system(m, c);
    let mut selected = None;
    let mut system = None;
    let mut has_ports = false;
    for (_, guid, element) in m.elements.with_guids() {
        let Element::ElectricalTerminal(t) = element else { continue };
        if t.device != m.guid(device) {
            continue;
        }
        has_ports = true;
        if explicit.is_some_and(|g| g != guid) || t.network_port.is_some() || terminal_occupied(m, guid, Some((wire, end))) {
            continue;
        }
        let candidate = if t.system.is_empty() { default.map(str::to_owned) } else { Some(system_key(&t.system)) };
        if candidate.as_deref().zip(routed).is_some_and(|(a, b)| a != b) {
            continue;
        }
        if selected.is_some() {
            return Err("Есть несколько свободных клемм. Выберите нужную в свойствах прибора.".into());
        }
        selected = Some(guid);
        system = candidate;
    }
    if has_ports && selected.is_none() {
        return Err("Свободная совместимая клемма отсутствует. Проверьте систему и занятость порта.".into());
    }
    if !has_ports {
        system = default.map(str::to_owned);
    }
    if let Some(name) = system {
        if routed.is_some_and(|v| v != name) {
            return Err("Система кабеля несовместима с портом прибора.".into());
        }
        if routed.is_none() {
            for member in route_members(m, head) {
                if let Some(Element::Wire(w)) = s.model_mut().elements.get_mut(member) {
                    w.system.clone_from(&name);
                }
            }
        }
    } else if !c.systems.is_empty() && !routed.is_some_and(|r| c.systems.iter().any(|p| p.code() == r)) {
        return Err("Укажите систему кабеля или назначьте систему клемме.".into());
    }
    Ok(selected)
}

/// A route can be drawn before it is assigned to a logical line.
pub(super) fn line_ids(m: &Model, wire: Id) -> Vec<Id> {
    let head = route_head(m, m.guid(wire));
    m.elements
        .iter()
        .filter_map(|(&id, e)| matches!(e,Element::ElectricalLine(l) if l.segments.iter().any(|&g|route_head(m,g)==head)).then_some(id))
        .collect()
}

pub fn tee_hint(m: &Model, main: Id, branch: Option<Id>, source: Option<&str>) -> Result<String, String> {
    let systems = RouteSystems::for_model(m);
    let name = systems.system(route_head(m, m.guid(main)))?.ok_or("У магистрали не задана система")?;
    let lines = line_ids(m, main);
    if let Some(branch) = branch {
        let a = line_ids(m, branch);
        if !lines.is_empty() && !a.is_empty() && (a != lines || lines.len() != 1) {
            return Err("Кабели относятся к разным линиям".into());
        }
        if systems.system(route_head(m, m.guid(branch)))? != Some(name) {
            return Err(format!("Проверьте систему ветви · магистраль {name}"));
        }
    }
    if let Some(source) = source
        && system_key(source) != name
    {
        return Err(format!("Подключение недоступно · {source} / {name}"));
    }
    let mark = lines
        .first()
        .and_then(|id| match m.elements.get(*id) {
            Some(Element::ElectricalLine(l)) => Some(l.mark_prefix.as_str()),
            _ => None,
        })
        .filter(|s| !s.is_empty());
    Ok(format!("{} · {}", mark.map_or_else(|| format!("Кабель {main}"), str::to_owned), name))
}
