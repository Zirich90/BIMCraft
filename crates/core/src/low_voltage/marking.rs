//! Project equipment identifiers, separate from the addresses of terminals and circuits.
use super::{diagram_layout::natural_label, rack, systems::System};
use crate::commands::{R, bad, edit, ids_param, only};
use crate::engine::{Command, Session};
use crate::family::{Category, Kind, Val};
use crate::model::{Component, Element, Id, MAX_TEXT, Model, ParameterKind, ProjectParameter, Room, Scope};
use crate::rooms::Rooms;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod tests;
mod topology;
pub use topology::{Network, NetworkKind, Route, routes};

const COMMAND_ID: &str = "equipment_marking";
pub(crate) const COMMAND: Command = edit(
    COMMAND_ID,
    "Equipment Marking",
    &[],
    "{ids?:[id|GUID,…] (omit for project), mark?:text|null, address?:text|null, start?:1..999999999, mode?:fill|repair|replace, order?:id|network|location, route?:{source:id,line?:id (omit for SKS),reverse?:bool} with network order, apply?:bool}. Preview or atomically assign Mark and Equipment Address (not terminal/circuit/IP). Templates: {kind}, {system}, {level}, {room}, {line}, {pos}, {addr}, {n}. Optional width 1–9. {pos} is the full line position or SKS source port. {addr} is the assigned SPS address on the chosen line. Without {n}, use {pos} or {addr}; exact value conflicts block application. Missing context skips only that field. Null disables a field. Repair keeps an unselected owner or lowest ID. Project conflicts are reported outside the selected fields/scope too.",
    command,
);

const MARK: &str = "Mark";
const ADDRESS: &str = "Equipment Address";
pub const MAX_START: u32 = 999_999_999;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Templates {
    pub mark: String,
    pub address: String,
    pub start: u32,
    #[serde(skip_serializing_if = "Order::is_default")]
    pub order: Order,
}

impl Default for Templates {
    fn default() -> Self {
        Self { mark: "{kind}-{n:03}".into(), address: "{system}-{n:03}".into(), start: 1, order: Order::Id }
    }
}

impl Templates {
    pub fn validate(&self) -> Result<(), String> {
        start_ok(self.start)?;
        validate_pattern(&self.mark).map_err(|err| err.to_string())?;
        validate_pattern(&self.address).map_err(|err| err.to_string())?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Fill,
    Repair,
    Replace,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    #[default]
    Id,
    Network,
    Location,
}

impl Order {
    fn is_default(&self) -> bool {
        *self == Self::Id
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Address,
    Mark,
}

impl Field {
    pub const fn parameter(self) -> &'static str {
        match self {
            Self::Address => ADDRESS,
            Self::Mark => MARK,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Change {
    pub before: Option<String>,
    pub after: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<Missing>,
}

impl Change {
    pub fn changed(&self) -> bool {
        self.before != self.after
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    NoRoom,
    RoomWithoutNumber,
    NoNetwork,
    NoLineAddress,
}

#[derive(Debug, Serialize)]
pub struct RoomContext {
    pub id: Id,
    pub name: String,
    pub number: String,
}

#[derive(Debug, Serialize)]
pub struct Row {
    pub id: Id,
    pub name: String,
    pub level: String,
    pub room: Option<RoomContext>,
    pub network: Option<Network>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locked_mark: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locked_address: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary: Option<Id>,
    pub mark: Change,
    pub address: Change,
}

#[derive(Debug, Serialize)]
pub struct Duplicate {
    pub field: Field,
    pub value: String,
    pub ids: Vec<Id>,
    /// Empty when the new values no longer duplicate this identifier.
    pub remaining: Vec<Id>,
}

#[derive(Debug, Serialize)]
pub struct Plan {
    pub rows: Vec<Row>,
    pub duplicates: Vec<Duplicate>,
    pub changed: usize,
}

#[derive(Debug)]
pub enum PlanError {
    Text(String),
    PositionConflict { field: Field, value: String, id: Id, owner: Id },
}

impl From<String> for PlanError {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(text) => f.write_str(text),
            Self::PositionConflict { field, value, id, owner } => {
                write!(f, "{}: exact value {value:?} for #{id} conflicts with #{owner}; change the template or scope", field.parameter())
            }
        }
    }
}

fn equipment(m: &Model, c: &Component) -> Option<(&'static str, Option<System>)> {
    use Category::*;
    use System::*;
    if !c.is_placed() || c.automatic_junction || rack::organizer::is_guide(&c.family) {
        return None;
    }
    let category = m.families.get(&c.family)?.category;
    Some(match category {
        AlarmPanel => ("FAP", Some(Sps)),
        SmokeDetector => ("SD", Some(Sps)),
        HeatDetector => ("HD", Some(Sps)),
        CallPoint => ("MCP", Some(Sps)),
        Sounder => ("SND", Some(SoueSound)),
        ExitSign => ("EXIT", Some(SoueLight)),
        Speaker => ("SPK", Some(SoueVoice)),
        MotionDetector => ("PIR", Some(Ots)),
        Camera => ("CAM", Some(Sot)),
        Rack => ("RACK", Some(Sks)),
        PatchPanel => ("PP", Some(Sks)),
        NetworkSwitch => ("SW", Some(Sks)),
        DataOutlet => ("TO", Some(Sks)),
        VoiceOutlet => ("VO", Some(Sks)),
        Equipment if rack::power::output_count(&c.family) > 0 => ("PDU", None),
        Equipment if matches!(c.family.as_str(), rack::power::UPS | rack::power::UPS_RU) => ("UPS", None),
        Equipment if c.panel.is_some() => ("DB", None),
        Equipment => ("EQ", None),
        Outlet => ("SO", None),
        Switch => ("LS", None),
        Lighting => ("LT", None),
        Generic if !c.systems.is_empty() || c.rack.is_some() => ("EQ", None),
        _ => return None,
    })
}

pub fn eligible(m: &Model, id: Id) -> bool {
    matches!(m.elements.get(id), Some(Element::Component(c)) if equipment(m, c).is_some())
}

struct Device<'a> {
    family: &'a crate::family::Family,
    component: &'a Component,
    kind: &'static str,
    system: &'static str,
    level: &'a str,
    room: Option<(Id, &'a Room)>,
    connection: Option<topology::Connection>,
    locked_mark: Option<&'a str>,
    locked_address: Option<u32>,
    primary: Option<Id>,
}

impl Device<'_> {
    fn value(&self, field: Field) -> Result<Option<String>, String> {
        field_value(self.family, self.component, field)
    }

    /// A family-owned field takes priority over the project definition, as it does in Properties.
    fn needs_definition(&self, m: &Model, field: Field, id: Id) -> Result<bool, String> {
        let name = field.parameter();
        let error = || format!("#{id}: {name} must be an editable text instance parameter");
        if let Some(p) = self.family.parameters.iter().find(|p| p.name == name) {
            return if p.instance && p.kind == Kind::Text && !p.reporting && p.driven().is_none() { Ok(false) } else { Err(error()) };
        }
        match m.parameters.get(name) {
            Some(p) if p.scope != Scope::Instance || p.kind != ParameterKind::Text || p.read_only => Err(error()),
            Some(p) => Ok(!p.categories.iter().any(|cat| cat == "component")),
            None => Ok(true),
        }
    }
}

#[derive(Debug)]
pub enum TemplateError {
    Text,
    Braces,
    NumberCount,
    NumberWidth,
    UnknownToken(String),
}

impl std::fmt::Display for TemplateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text => write!(f, "Use at most {MAX_TEXT} characters, without line breaks or surrounding spaces"),
            Self::Braces => f.write_str("Unmatched template braces"),
            Self::NumberCount => f.write_str("Use exactly one {n} token, or use {pos} or {addr} without {n}."),
            Self::NumberWidth => f.write_str("Number width must be 1–9 (for example {n:03} or {pos:02})"),
            Self::UnknownToken(token) => write!(f, "Unknown template token {{{token}}}"),
        }
    }
}

pub fn validate_pattern(input: &str) -> Result<(), TemplateError> {
    Template::read(input).map(|_| ())
}

enum Part<'a> {
    Text(&'a str),
    Kind,
    System,
    Level,
    Room,
    Line,
    Position(usize),
    LineAddress(usize),
}

struct Template<'a> {
    prefix: Vec<Part<'a>>,
    suffix: Vec<Part<'a>>,
    width: Option<usize>,
}

fn number_width(count: Option<&str>) -> Result<usize, TemplateError> {
    match count.map(str::as_bytes) {
        None => Ok(1),
        Some([n @ b'1'..=b'9'] | [b'0', n @ b'1'..=b'9']) => Ok(usize::from(n - b'0')),
        _ => Err(TemplateError::NumberWidth),
    }
}

impl<'a> Template<'a> {
    fn read(input: &'a str) -> Result<Self, TemplateError> {
        if input.chars().count() > MAX_TEXT || input.trim() != input || input.chars().any(char::is_control) {
            return Err(TemplateError::Text);
        }
        let mut parts = Vec::new();
        let mut prefix = None;
        let mut width = None;
        let mut rest = input;
        while let Some(i) = rest.find(['{', '}']) {
            let (text, next) = rest.split_at(i);
            if !text.is_empty() {
                parts.push(Part::Text(text));
            }
            let Some((token, tail)) = next.strip_prefix('{').and_then(|text| text.split_once('}')) else {
                return Err(TemplateError::Braces);
            };
            if token.contains('{') {
                return Err(TemplateError::Braces);
            }
            rest = tail;
            match token {
                "kind" => parts.push(Part::Kind),
                "system" => parts.push(Part::System),
                "level" => parts.push(Part::Level),
                "room" => parts.push(Part::Room),
                "line" => parts.push(Part::Line),
                _ if token == "pos" || token.starts_with("pos:") => {
                    parts.push(Part::Position(number_width(token.strip_prefix("pos:"))?));
                }
                _ if token == "addr" || token.starts_with("addr:") => {
                    parts.push(Part::LineAddress(number_width(token.strip_prefix("addr:"))?));
                }
                _ if token == "n" || token.starts_with("n:") => {
                    if prefix.replace(std::mem::take(&mut parts)).is_some() {
                        return Err(TemplateError::NumberCount);
                    }
                    width = Some(number_width(token.strip_prefix("n:"))?);
                }
                _ => return Err(TemplateError::UnknownToken(token.into())),
            }
        }
        if !rest.is_empty() {
            parts.push(Part::Text(rest));
        }
        if let Some(prefix) = prefix {
            Ok(Self { prefix, suffix: parts, width })
        } else if parts.iter().any(|part| matches!(part, Part::Position(_) | Part::LineAddress(_))) {
            Ok(Self { prefix: parts, suffix: Vec::new(), width: None })
        } else {
            Err(TemplateError::NumberCount)
        }
    }

    fn affixes(&self, d: &Device<'_>) -> Result<(String, String), Missing> {
        let print = |parts: &[Part<'_>]| -> Result<String, Missing> {
            let mut text = String::new();
            for part in parts {
                text.push_str(match part {
                    Part::Text(s) => s,
                    Part::Kind => d.kind,
                    Part::System => d.system,
                    Part::Level => d.level,
                    Part::Room => {
                        let number = d.room.ok_or(Missing::NoRoom)?.1.number.trim();
                        if number.is_empty() {
                            return Err(Missing::RoomWithoutNumber);
                        }
                        number
                    }
                    Part::Line => {
                        text.push_str(&d.connection.ok_or(Missing::NoNetwork)?.network.line.to_string());
                        continue;
                    }
                    Part::LineAddress(width) => {
                        let address = d.connection.and_then(|c| c.network.line_address).ok_or(Missing::NoLineAddress)?;
                        text.push_str(&format!("{address:0width$}", width = *width));
                        continue;
                    }
                    Part::Position(width) => {
                        let position = d.connection.ok_or(Missing::NoNetwork)?.network.position;
                        text.push_str(&format!("{position:0width$}", width = *width));
                        continue;
                    }
                });
            }
            Ok(text)
        };
        Ok((print(&self.prefix)?, print(&self.suffix)?))
    }
}

fn start_ok(start: u32) -> Result<(), String> {
    if (1..=MAX_START).contains(&start) { Ok(()) } else { Err(format!("Start must be between 1 and {MAX_START}")) }
}

fn field_value(family: &crate::family::Family, component: &Component, field: Field) -> Result<Option<String>, String> {
    let name = field.parameter();
    if let Some(v) = component.params.get(name) {
        return Ok(v.as_str().map(str::to_owned));
    }
    if family.parameters.iter().any(|p| p.name == name && p.kind == Kind::Text)
        && let Some(Val::Text(value)) = family.values(&component.type_name, &component.params)?.remove(name)
    {
        return Ok(Some(value));
    }
    Ok(None)
}

/// A line lock takes precedence over this project-wide designation on drawings.
pub(super) fn document_mark(m: &Model, c: &Component) -> Option<String> {
    let value = m.families.get(&c.family).and_then(|f| field_value(f, c, Field::Mark).ok().flatten());
    value
        .as_deref()
        .into_iter()
        .chain(c.params.get("Марка").and_then(Value::as_str))
        .map(str::trim)
        .find(|v| !v.is_empty())
        .map(str::to_owned)
}

/// Current conflicts, without preparing proposed values or reading the route once per device.
pub fn duplicate_values(m: &Model, field: Field) -> Vec<Duplicate> {
    let mut existing = BTreeMap::<String, (String, Vec<Id>)>::new();
    for (&id, e) in m.elements.iter() {
        if let Element::Component(c) = e
            && equipment(m, c).is_some()
            && let Some(family) = m.families.get(&c.family)
            && let Ok(Some(value)) = field_value(family, c, field)
            && !value.trim().is_empty()
        {
            let (_, ids) = existing.entry(key(&value)).or_insert_with(|| (value.trim().into(), Vec::new()));
            ids.push(id);
        }
    }
    existing
        .into_values()
        .filter(|(_, ids)| ids.len() > 1)
        .map(|(value, ids)| Duplicate { field, value, ids: ids.clone(), remaining: ids })
        .collect()
}

fn key(value: &str) -> String {
    value.trim().to_lowercase()
}

type Index = BTreeMap<String, Vec<Id>>;
type FieldPlan = (BTreeMap<Id, Change>, Vec<Duplicate>);

fn validate_expansion(id: Id, field: Field, value: &str) -> Result<(), PlanError> {
    if value.chars().count() > MAX_TEXT || value.chars().any(char::is_control) {
        return Err(format!("#{id}: the expanded {} is too long or contains a control character", field.parameter()).into());
    }
    Ok(())
}

fn field_plan(
    devices: &BTreeMap<Id, Device<'_>>,
    selected: &[Id],
    field: Field,
    template: Option<&Template<'_>>,
    start: u32,
    mode: Mode,
) -> Result<FieldPlan, PlanError> {
    let old: BTreeMap<_, _> = devices.iter().map(|(&id, d)| Ok((id, d.value(field)?))).collect::<Result<_, String>>()?;
    let mut existing = Index::new();
    let mut assigned = Index::new();
    for (&id, value) in &old {
        if let Some(value) = value.as_deref().filter(|s| !s.trim().is_empty()) {
            existing.entry(key(value)).or_default().push(id);
        }
    }
    let writable = |id: &Id| {
        let d = &devices[id];
        !(field == Field::Mark && d.locked_mark.is_some())
            && !d.primary.is_some_and(|line| d.connection.is_some_and(|c| c.network.line != line))
    };
    let selected_ids: BTreeSet<_> = selected.iter().copied().filter(writable).collect();
    let affixes: BTreeMap<_, _> = selected_ids.iter().filter_map(|id| Some((*id, template?.affixes(&devices[id])))).collect();
    // Keep an owner outside the scope, or one which cannot expand its template, before considering the lowest ID.
    let mut victims = BTreeSet::new();
    let mut blocked = BTreeSet::new();
    for (value, ids) in &existing {
        let keeper = ids
            .iter()
            .find(|&&id| !selected_ids.contains(&id))
            .or_else(|| ids.iter().find(|&&id| affixes.get(&id).is_some_and(Result::is_err)))
            .or_else(|| ids.first());
        for id in ids {
            if let Some(affix) = affixes.get(id)
                && (mode == Mode::Replace || mode == Mode::Repair && Some(id) != keeper)
            {
                if affix.is_ok() {
                    victims.insert(*id);
                    continue;
                }
                blocked.insert(*id);
            }
            assigned.entry(value.clone()).or_default().push(*id);
        }
    }
    let mut changes = BTreeMap::new();
    let mut next = BTreeMap::new();
    for &id in selected {
        let before = old[&id].clone();
        let mut skipped = None;
        let after = if let (Some(template), Some(affix)) = (template, affixes.get(&id))
            && (victims.contains(&id) || blocked.contains(&id) || before.as_deref().is_none_or(|v| v.trim().is_empty()))
        {
            match (affix, template.width) {
                (Err(missing), _) => {
                    skipped = Some(*missing);
                    before.clone()
                }
                (Ok((prefix, suffix)), Some(width)) => {
                    let n = next.entry((prefix.to_lowercase(), suffix.to_lowercase())).or_insert(start);
                    loop {
                        if *n > MAX_START {
                            return Err(format!("#{id}: no free number after the starting number").into());
                        }
                        let value = format!("{prefix}{n:0width$}{suffix}");
                        *n += 1;
                        validate_expansion(id, field, &value)?;
                        if let std::collections::btree_map::Entry::Vacant(e) = assigned.entry(key(&value)) {
                            e.insert(vec![id]);
                            break Some(value);
                        }
                    }
                }
                (Ok((value, _)), None) => {
                    validate_expansion(id, field, value)?;
                    let owners = assigned.entry(key(value)).or_default();
                    if let Some(&owner) = owners.first() {
                        return Err(PlanError::PositionConflict { field, value: value.clone(), id, owner });
                    }
                    owners.push(id);
                    Some(value.clone())
                }
            }
        } else {
            before.clone()
        };
        changes.insert(id, Change { before, after, skipped });
    }
    let duplicates = existing
        .into_iter()
        .filter(|(_, ids)| ids.len() > 1)
        .map(|(k, ids)| {
            let remaining = assigned.remove(&k).filter(|ids| ids.len() > 1).unwrap_or_default();
            let value = old[&ids[0]].as_deref().unwrap_or_default().trim().to_owned();
            Duplicate { field, value, ids, remaining }
        })
        .collect();
    Ok((changes, duplicates))
}

#[allow(clippy::too_many_arguments)]
pub fn plan(
    m: &Model,
    ids: Option<&[Id]>,
    mark: Option<&str>,
    address: Option<&str>,
    start: u32,
    mode: Mode,
    order: Order,
    route: Option<Route>,
) -> Result<Plan, PlanError> {
    start_ok(start)?;
    if mark.is_none() && address.is_none() {
        return Err("Enable at least one of Mark or Equipment Address".to_owned().into());
    }
    let mark = mark.map(Template::read).transpose().map_err(|err| format!("Mark: {err}"))?;
    let address = address.map(Template::read).transpose().map_err(|err| format!("Equipment Address: {err}"))?;
    let mut devices: BTreeMap<_, _> = m
        .elements
        .iter()
        .filter_map(|(&id, element)| {
            let Element::Component(component) = element else { return None };
            let (kind, default_system) = equipment(m, component)?;
            let system = component.systems.first().copied().or(default_system).map_or("EL", |s| s.mark_prefix().trim_end_matches('-'));
            let level = m.level(component.level).map_or("L", |l| l.name.trim());
            Some((
                id,
                Device {
                    family: m.families.get(&component.family)?,
                    component,
                    kind,
                    system,
                    level,
                    room: None,
                    connection: None,
                    locked_mark: None,
                    locked_address: None,
                    primary: None,
                },
            ))
        })
        .collect();
    let mut selected: Vec<_> = match ids {
        Some([]) => return Err("Select at least one equipment instance".to_owned().into()),
        Some(ids) => {
            if let Some(id) = ids.iter().find(|id| !devices.contains_key(id)) {
                return Err(format!("#{id}: not placed engineering equipment").into());
            }
            ids.to_vec()
        }
        None => devices.keys().copied().collect(),
    };
    selected.sort_unstable();
    selected.dedup();
    let rooms = Rooms::new(m);
    let topology = topology::connections(m, route);
    if let Some(route) = route {
        if order != Order::Network || topology.is_empty() || ids.is_some() && selected.iter().any(|id| !topology.contains_key(id)) {
            return Err("Select a valid network source, line and equipment on that route".to_owned().into());
        }
        selected.retain(|id| topology.contains_key(id));
        for (&id, element) in m.elements.iter() {
            let Element::ElectricalLine(line) = element else { continue };
            if let Some(data) = &line.addressing {
                for &guid in &data.settings.primary {
                    if let Some(d) = m.elements.id(guid).and_then(|i| devices.get_mut(&i)) {
                        d.primary = Some(id);
                    }
                }
                if route.line == Some(id) {
                    for lock in &data.settings.locks {
                        if let Some(d) = m.elements.id(lock.device).and_then(|i| devices.get_mut(&i)) {
                            d.locked_address = Some(lock.address);
                        }
                    }
                }
            }
            if route.line == Some(id) {
                for lock in &line.locked_marks {
                    if let Some(d) = m.elements.id(lock.device).and_then(|i| devices.get_mut(&i)) {
                        d.locked_mark = Some(&lock.mark);
                    }
                }
            }
        }
    }
    for id in &selected {
        let Some(d) = devices.get_mut(id) else { continue };
        d.room = rooms.component(d.component).and_then(|id| match m.elements.get(id) {
            Some(Element::Room(room)) => Some((id, room)),
            _ => None,
        });
        d.connection = topology.get(id).copied();
    }
    if order != Order::Id {
        selected.sort_by(|a, b| {
            let (da, db) = (&devices[a], &devices[b]);
            let location = if order == Order::Location {
                let level = |d: &Device<'_>| {
                    let id = d.component.level;
                    (m.level(id).map_or(f64::INFINITY, |level| level.elevation), m.elements.id(id))
                };
                let ((za, la), (zb, lb)) = (level(da), level(db));
                za.total_cmp(&zb).then(la.cmp(&lb)).then_with(|| compare_rooms(da.room, db.room))
            } else {
                std::cmp::Ordering::Equal
            };
            location.then_with(|| match (da.connection, db.connection) {
                (Some(a), Some(b)) => topology::compare(a, b, route),
                (a, b) => a.is_none().cmp(&b.is_none()),
            })
        });
    }
    let (mut marks, mark_duplicates) = field_plan(&devices, &selected, Field::Mark, mark.as_ref(), start, mode)?;
    let (mut addresses, mut duplicates) = field_plan(&devices, &selected, Field::Address, address.as_ref(), start, mode)?;
    duplicates.extend(mark_duplicates);
    let mut changed = 0;
    let mut rows = Vec::with_capacity(selected.len());
    for id in selected {
        let (Some(mark), Some(address)) = (marks.remove(&id), addresses.remove(&id)) else { continue };
        let device = &devices[&id];
        if mark.changed() || address.changed() {
            changed += 1;
        }
        for (field, change) in [(Field::Mark, &mark), (Field::Address, &address)] {
            if change.changed() {
                device.needs_definition(m, field, id)?;
            }
        }
        rows.push(Row {
            id,
            name: device.component.family.clone(),
            level: device.level.to_owned(),
            room: device.room.map(|(id, room)| RoomContext { id, name: room.name.clone(), number: room.number.trim().to_owned() }),
            locked_mark: device.locked_mark.map(str::to_owned),
            locked_address: device.locked_address,
            primary: device.primary,
            network: device.connection.map(|connection| connection.network),
            mark,
            address,
        });
    }
    Ok(Plan { rows, duplicates, changed })
}

fn compare_rooms(a: Option<(Id, &Room)>, b: Option<(Id, &Room)>) -> std::cmp::Ordering {
    a.is_none().cmp(&b.is_none()).then_with(|| match (a, b) {
        (Some((ia, a)), Some((ib, b))) => {
            let (a, b) = (a.number.trim(), b.number.trim());
            a.is_empty().cmp(&b.is_empty()).then_with(|| natural_label(a, b)).then(ia.cmp(&ib))
        }
        _ => std::cmp::Ordering::Equal,
    })
}

fn command(s: &mut Session, p: &Value) -> R {
    if !p.is_object() {
        return Err(bad(COMMAND_ID, "parameters must be a JSON object"));
    }
    only(COMMAND_ID, p, &["ids", "mark", "address", "start", "mode", "order", "route", "apply"])?;
    let ids = p.get("ids").map(|_| ids_param(COMMAND_ID, &s.model, p)).transpose()?;
    let defaults = Templates::default();
    let pattern = |name, default| match p.get(name) {
        None => Ok(Some(default)),
        Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.as_str())),
        Some(_) => Err(bad(COMMAND_ID, format!("{name} must be a template or null"))),
    };
    let start = match p.get("start") {
        None => defaults.start,
        Some(v) => v.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| bad(COMMAND_ID, "start must be an integer"))?,
    };
    let mode = p.get("mode").map_or(Ok(Mode::default()), |v| serde_json::from_value(v.clone()).map_err(|e| bad(COMMAND_ID, e)))?;
    let order = p.get("order").map_or(Ok(defaults.order), |v| serde_json::from_value(v.clone()).map_err(|e| bad(COMMAND_ID, e)))?;
    let route = p.get("route").map(|v| serde_json::from_value(v.clone()).map_err(|e| bad(COMMAND_ID, e))).transpose()?;
    let apply = match p.get("apply") {
        None => false,
        Some(v) => v.as_bool().ok_or_else(|| bad(COMMAND_ID, "apply must be true or false"))?,
    };
    let plan =
        plan(&s.model, ids.as_deref(), pattern("mark", &defaults.mark)?, pattern("address", &defaults.address)?, start, mode, order, route)
            .map_err(|e| bad(COMMAND_ID, e))?;
    let report = serde_json::to_value(&plan).map_err(|e| bad(COMMAND_ID, e))?;
    if apply && plan.changed > 0 {
        let m = s.model_mut();
        for row in plan.rows {
            for (field, change) in [(Field::Mark, row.mark), (Field::Address, row.address)] {
                if !change.changed() {
                    continue;
                }
                let name = field.parameter();
                let Some(Element::Component(c)) = m.elements.get_mut(row.id) else {
                    return Err(bad(COMMAND_ID, format!("Missing equipment #{}", row.id)));
                };
                if m.families.get(&c.family).is_none_or(|f| !f.parameters.iter().any(|p| p.name == name)) {
                    let p = m.parameters.entry(name.to_owned()).or_insert_with(|| ProjectParameter {
                        kind: ParameterKind::Text,
                        description: match field {
                            Field::Mark => "Equipment mark used on plans and in schedules",
                            Field::Address => "Project equipment identifier, not a terminal, circuit or network address",
                        }
                        .to_owned(),
                        ..Default::default()
                    });
                    if !p.categories.iter().any(|cat| cat == "component") {
                        p.categories.push("component".into());
                    }
                }
                c.params.insert(name.to_owned(), json!(change.after));
            }
        }
    }
    Ok(report)
}
