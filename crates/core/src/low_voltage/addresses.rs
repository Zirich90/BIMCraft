//! SPS addresses are local to a line and independent of terminal or project identifiers.

use super::{lines::ElectricalLine, systems::System};
use crate::{
    commands::{R, bad, edit, element_id, only},
    engine::{Command, Session},
    ids::{Guid, Id},
    model::{Element, MAX_POINTS, Model},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod tests;

pub const COMMAND_ID: &str = "sps_line_addresses";
pub(crate) const COMMAND: Command = edit(
    COMMAND_ID,
    bimcraft_i18n::ui_msg!("SPS Line Addresses"),
    &[],
    "{id:line id|GUID, settings?:{first?:integer, last?:integer, reserved?:[[first,last],…], locks?:[{device:id|GUID,address:integer},…], primary?:[device id|GUID,…]}, apply?:bool}. Preview; apply atomically configures and assigns addresses on one SPS line. Without settings, uses current settings. Supplied settings replace the previous settings. Inclusive bounds 1–999999999 (default 1–127), inclusive non-overlapping reserves, [n,n] for a single number. Locks are assigned first. Source and standalone isolators do not take addresses. Explicit primary choices replace prior choices for those devices, and affect marking {line}, {pos}, {addr}.",
    command,
);

pub const MAX_ADDRESS: u32 = 999_999_999;

/// A line-local address attached to an actual instance, not to its mutable traversal position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Address {
    pub device: Guid,
    pub address: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub first: u32,
    pub last: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reserved: Vec<[u32; 2]>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub locks: Vec<Address>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub primary: Vec<Guid>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { first: 1, last: 127, reserved: vec![], locks: vec![], primary: vec![] }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Addressing {
    pub settings: Settings,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assigned: Vec<Address>,
}

#[derive(Debug, Serialize)]
pub struct Capacity {
    pub used: usize,
    pub free: u32,
    pub reserved: u32,
    pub deficit: usize,
}

#[derive(Debug, Serialize)]
pub struct Row {
    pub id: Id,
    pub device: Guid,
    pub name: String,
    pub before: Option<u32>,
    pub after: Option<u32>,
    pub locked: bool,
    pub primary: bool,
}

#[derive(Debug, Serialize)]
pub struct Plan {
    pub id: Id,
    pub settings: Settings,
    pub rows: Vec<Row>,
    pub capacity: Capacity,
}

#[derive(Debug)]
pub enum PlanError {
    NotSps,
    Bounds,
    TooMany,
    InvalidReservation { range: [u32; 2], bounds: [u32; 2] },
    Overlap { first: [u32; 2], second: [u32; 2] },
    Device(u32),
    Outside { address: u32, bounds: [u32; 2] },
    Reserved(u32),
    Duplicate(u32),
    Primary,
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Self::NotSps => f.write_str("Choose an SPS electrical line"),
            Self::Bounds => write!(f, "Address range must have ordered bounds between 1 and {MAX_ADDRESS}"),
            Self::TooMany => f.write_str("Too many address reservations, locks, or primary choices"),
            Self::InvalidReservation { range: [a, b], bounds: [x, y] } => write!(f, "Reservation {a}–{b} is not inside {x}–{y}"),
            Self::Overlap { first: [a, b], second: [c, d] } => write!(f, "Reservations {a}–{b} and {c}–{d} overlap"),
            Self::Device(address) => {
                write!(f, "Address {address}: a line device must appear once and cannot be the source or a standalone isolator")
            }
            Self::Outside { address, bounds: [a, b] } => write!(f, "Address {address} is outside {a}–{b}"),
            Self::Reserved(address) => write!(f, "Address {address} is reserved"),
            Self::Duplicate(address) => write!(f, "Address {address} is used by more than one device"),
            Self::Primary => f.write_str("Choose each primary device once, from addressed devices on this line"),
        }
    }
}

pub fn is_sps(line: &ElectricalLine) -> bool {
    line.system_profile() == Some(System::Sps)
}

pub fn line(model: &Model, id: Id) -> Option<&ElectricalLine> {
    match model.elements.get(id) {
        Some(Element::ElectricalLine(line)) if is_sps(line) => Some(line),
        _ => None,
    }
}

pub fn members(line: &ElectricalLine) -> impl Iterator<Item = Guid> + '_ {
    line.members().skip(1).filter(|&g| g != line.source)
}

pub(super) fn retain(line: &mut ElectricalLine) {
    if !is_sps(line) {
        line.addressing = None;
    } else if line.addressing.is_some() {
        let members: BTreeSet<_> = members(line).collect();
        if let Some(data) = &mut line.addressing {
            data.settings.primary.retain(|g| members.contains(g));
            data.settings.locks.retain(|a| members.contains(&a.device));
            data.assigned.retain(|a| members.contains(&a.device));
        }
    }
}

fn check_entries(entries: &[Address], settings: &Settings, reserved: &[[u32; 2]], members: &BTreeSet<Guid>) -> Result<(), PlanError> {
    let mut devices = BTreeSet::new();
    let mut numbers = BTreeSet::new();
    for Address { device, address } in entries {
        if !members.contains(device) || !devices.insert(device) {
            return Err(PlanError::Device(*address));
        }
        if *address < settings.first || *address > settings.last {
            return Err(PlanError::Outside { address: *address, bounds: [settings.first, settings.last] });
        }
        let i = reserved.partition_point(|range| range[1] < *address);
        if reserved.get(i).is_some_and(|range| range[0] <= *address) {
            return Err(PlanError::Reserved(*address));
        }
        if !numbers.insert(address) {
            return Err(PlanError::Duplicate(*address));
        }
    }
    Ok(())
}

fn validate(settings: &Settings, devices: &BTreeSet<Guid>) -> Result<Vec<[u32; 2]>, PlanError> {
    if settings.first == 0 || settings.first > settings.last || settings.last > MAX_ADDRESS {
        return Err(PlanError::Bounds);
    }
    if settings.reserved.len() > MAX_POINTS || settings.locks.len() > devices.len() || settings.primary.len() > devices.len() {
        return Err(PlanError::TooMany);
    }
    let mut reserved = settings.reserved.clone();
    reserved.sort_unstable();
    for &[first, last] in &reserved {
        if first < settings.first || first > last || last > settings.last {
            return Err(PlanError::InvalidReservation { range: [first, last], bounds: [settings.first, settings.last] });
        }
    }
    if let Some(pair) = reserved.windows(2).find(|pair| pair[0][1] >= pair[1][0]) {
        return Err(PlanError::Overlap { first: pair[0], second: pair[1] });
    }
    check_entries(&settings.locks, settings, &reserved, devices)?;
    let mut primary = BTreeSet::new();
    if settings.primary.iter().any(|g| !devices.contains(g) || !primary.insert(g)) {
        return Err(PlanError::Primary);
    }
    Ok(reserved)
}

pub(super) fn check(line: &ElectricalLine, primary: &mut BTreeSet<Guid>) -> Result<(), String> {
    let Some(data) = &line.addressing else { return Ok(()) };
    if !is_sps(line) {
        return Err("SPS address settings require a fire alarm line".into());
    }
    let devices = members(line).collect::<BTreeSet<_>>();
    let reserved = validate(&data.settings, &devices).map_err(|err| err.to_string())?;
    if data.assigned.len() > devices.len() {
        return Err("Too many assigned SPS addresses".into());
    }
    check_entries(&data.assigned, &data.settings, &reserved, &devices).map_err(|err| err.to_string())?;
    let assigned: BTreeMap<_, _> = data.assigned.iter().map(|a| (a.device, a.address)).collect();
    if data.settings.locks.iter().any(|a| assigned.get(&a.device) != Some(&a.address)) {
        return Err("SPS address locks must match assigned addresses".into());
    }
    if data.settings.primary.iter().any(|&device| !primary.insert(device)) {
        return Err("Equipment cannot have two primary SPS lines".into());
    }
    Ok(())
}

pub fn plan(model: &Model, id: Id, mut settings: Settings) -> Result<Plan, PlanError> {
    let line = line(model, id).ok_or(PlanError::NotSps)?;
    let devices = members(line).collect();
    settings.reserved = validate(&settings, &devices)?;
    settings.locks.sort_unstable_by_key(|a| a.device);
    settings.primary.sort_unstable();

    let reserved = settings.reserved.iter().map(|[a, b]| b - a + 1).sum::<u32>();
    let available = settings.last - settings.first + 1 - reserved;
    let old: BTreeMap<_, _> = line.addressing.iter().flat_map(|data| &data.assigned).map(|a| (a.device, a.address)).collect();
    let locks: BTreeMap<_, _> = settings.locks.iter().map(|a| (a.device, a.address)).collect();
    let held: BTreeSet<_> = locks.values().copied().collect();
    let mut next = settings.first;
    let mut ranges = settings.reserved.iter().peekable();
    let mut allocate = || {
        while next <= settings.last {
            while ranges.peek().is_some_and(|range| range[1] < next) {
                ranges.next();
            }
            if let Some(range) = ranges.peek().filter(|range| range[0] <= next) {
                next = range[1] + 1;
                continue;
            }
            let addr = next;
            next += 1;
            if !held.contains(&addr) {
                return Some(addr);
            }
        }
        None
    };
    let rows: Vec<_> = line
        .order(model)
        .into_iter()
        .skip(1)
        .filter_map(|device| {
            let id = model.elements.id(device)?;
            let (name, _) = model.elements.get(id)?.family()?;
            let lock = locks.get(&device).copied();
            Some(Row {
                id,
                device,
                name: name.to_owned(),
                before: old.get(&device).copied(),
                after: lock.or_else(&mut allocate),
                locked: lock.is_some(),
                primary: settings.primary.binary_search(&device).is_ok(),
            })
        })
        .collect();
    let used = rows.iter().filter(|r| r.after.is_some()).count();
    let capacity = Capacity { used, free: available - used as u32, reserved, deficit: rows.len() - used };
    Ok(Plan { id, settings, rows, capacity })
}

fn command(session: &mut Session, params: &Value) -> R {
    only(COMMAND_ID, params, &["id", "settings", "apply"])?;
    let apply = match params.get("apply") {
        None => false,
        Some(v) => v.as_bool().ok_or_else(|| bad(COMMAND_ID, "apply must be true or false"))?,
    };
    let model = &session.model;
    let id = element_id(COMMAND_ID, model, &params["id"])?;
    let line = line(model, id).ok_or_else(|| bad(COMMAND_ID, "choose an SPS electrical line"))?;
    let current = line.addressing.as_ref();
    let mut settings = if let Some(value) = params.get("settings") {
        if !value.is_object() {
            return Err(bad(COMMAND_ID, "settings must be an object"));
        }
        only(COMMAND_ID, value, &["first", "last", "reserved", "locks", "primary"])?;
        for key in ["primary", "locks", "reserved"] {
            if value[key].as_array().is_some_and(|arr| arr.len() > MAX_POINTS) {
                return Err(bad(COMMAND_ID, format!("too many {key} entries")));
            }
        }
        if let Some(locks) = value["locks"].as_array() {
            for lock in locks {
                if !lock.is_object() {
                    return Err(bad(COMMAND_ID, "each lock must give a device and address"));
                }
                only(COMMAND_ID, lock, &["device", "address"])?;
            }
        }
        serde_json::from_value::<Settings>(value.clone()).map_err(|err| bad(COMMAND_ID, err))?
    } else {
        current.map(|data| data.settings.clone()).unwrap_or_default()
    };
    let resolve = |device: &mut Guid| {
        let id = model.elements.id(*device).ok_or_else(|| bad(COMMAND_ID, format!("missing line device {device}")))?;
        *device = model.guid(id);
        Ok::<_, String>(())
    };
    for device in settings.primary.iter_mut().chain(settings.locks.iter_mut().map(|a| &mut a.device)) {
        resolve(device)?;
    }
    let plan = plan(model, id, settings).map_err(|err| bad(COMMAND_ID, err))?;
    let report = json!(&plan);
    if apply {
        if plan.capacity.deficit > 0 {
            return Err(bad(COMMAND_ID, format!("line #{id} needs {} more addresses", plan.capacity.deficit)));
        }
        let chosen: BTreeSet<_> = plan.settings.primary.iter().copied().collect();
        let data = Addressing {
            settings: plan.settings,
            assigned: plan.rows.into_iter().filter_map(|row| Some(Address { device: row.device, address: row.after? })).collect(),
        };
        if current == Some(&data) {
            return Ok(report);
        }
        let others: Vec<_> = model
            .elements
            .iter()
            .filter_map(|(&other, e)| {
                let Element::ElectricalLine(l) = e else { return None };
                (other != id && l.addressing.as_ref()?.settings.primary.iter().any(|g| chosen.contains(g))).then_some(other)
            })
            .collect();
        let model = session.model_mut();
        for other in others {
            if let Some(Element::ElectricalLine(l)) = model.elements.get_mut(other)
                && let Some(data) = &mut l.addressing
            {
                data.settings.primary.retain(|g| !chosen.contains(g));
            }
        }
        if let Some(Element::ElectricalLine(l)) = model.elements.get_mut(id) {
            l.addressing = Some(data);
        }
    }
    Ok(report)
}
