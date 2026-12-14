//! Front elevation. Equipment keeps its identity, terminals and material ownership.
use crate::commands::{R, edit, element_id, flag, only};
use crate::engine::{Command, Session};
use crate::family::Category;
use crate::geom::P2;
use crate::model::{Component, Element, Guid, Id, Model};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const CMD: &str = "rack_layout";
pub(crate) const COMMAND: Command = edit(
    CMD,
    "Cabinet layout",
    &[],
    "{cabinet:id|GUID, grid?:{kind:rack|din,slots:1..60,rows:1..12}, device?:id|GUID, row?:1, slot?:1, span?:1, remove?:bool}. Rack U count from bottom, DIN rows from top and modules from left. Removal returns the device to its previous position.",
    apply,
);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Rack,
    Din,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grid {
    pub kind: Kind,
    pub slots: u16,
    pub rows: u16,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    Cabinet(Grid),
    Member { cabinet: Guid, row: u16, slot: u16, span: u16, at: P2, offset: f64, angle: f64 },
}
pub(super) fn component(m: &Model, id: Id) -> Result<&Component, String> {
    match m.elements.get(id) {
        Some(Element::Component(c)) if c.is_placed() => Ok(c),
        _ => Err(format!("Expected placed equipment #{id}")),
    }
}
pub fn members(m: &Model, host: Guid) -> impl Iterator<Item = (Id, &Component, u16, u16, u16)> {
    m.elements.iter().filter_map(move |(&id, e)| {
        let Element::Component(c) = e else { return None };
        let Layout::Member { cabinet, row, slot, span, .. } = c.rack? else { return None };
        (host == cabinet).then_some((id, c, row, slot, span))
    })
}
pub fn grid(m: &Model, c: &Component) -> Option<Grid> {
    if !c.is_placed() || m.placed_by_points(c) || c.host.is_some() {
        return None;
    }
    match c.rack {
        Some(Layout::Cabinet(g)) => Some(g),
        Some(Layout::Member { .. }) => None,
        None => match m.families.get(&c.family)?.category {
            Category::Rack => Some(Grid { kind: Kind::Rack, slots: 42, rows: 1 }),
            Category::Equipment if c.family == "Distribution Board" || c.family == m.language.word("Distribution Board") => Some(Grid {
                kind: Kind::Din,
                slots: 12,
                rows: match c.type_name.as_str() {
                    "36 circuits" => 3,
                    "24 circuits" => 2,
                    _ => 1,
                },
            }),
            _ => None,
        },
    }
}
fn bounds(m: &Model, c: &Component) -> Result<[[f64; 3]; 2], String> {
    crate::component_geometry::local_envelope(m, c).ok_or_else(|| format!("Missing body dimensions: {}", c.family))
}
pub fn eligible(m: &Model, c: &Component) -> bool {
    c.is_placed()
        && c.mount.is_none()
        && c.host.is_none()
        && c.provision.as_ref().is_none_or(|p| p.host.is_none())
        && !m.placed_by_points(c)
        && grid(m, c).is_none()
        && m.families.get(&c.family).is_some_and(|f| catalogue_type(f, &c.type_name))
}
const UNIT: f64 = 44.45;
const MODULE: f64 = 18.;
pub fn minimum(m: &Model, c: &Component, kind: Kind) -> Option<u16> {
    let [a, b] = bounds(m, c).ok()?;
    Some(span_for(kind, a, b))
}
pub fn span_for(kind: Kind, a: [f64; 3], b: [f64; 3]) -> u16 {
    (match kind {
        Kind::Rack => ((b[2] - a[2] - 1e-6) / UNIT).ceil(),
        Kind::Din => ((b[0] - a[0] - 1e-6) / MODULE).ceil(),
    } as u16)
        .max(1)
}
fn validate(m: &Model, host: &Component, g: Grid) -> Result<[[f64; 3]; 2], String> {
    if !(1..=60).contains(&g.slots) || !(1..=12).contains(&g.rows) || g.kind == Kind::Rack && g.rows != 1 {
        return Err("Invalid cabinet grid".into());
    }
    let [a, b] = bounds(m, host)?;
    let (w, h) = match g.kind {
        Kind::Rack => (483., UNIT * f64::from(g.slots)),
        Kind::Din => (MODULE * f64::from(g.slots), 90. * f64::from(g.rows)),
    };
    if w > b[0] - a[0] || h > b[2] - a[2] {
        return Err("Grid exceeds cabinet dimensions".into());
    }
    Ok([a, b])
}
fn position(m: &Model, c: &Component) -> Result<(P2, f64, f64), String> {
    let Some(Layout::Member { cabinet, row, slot, span, .. }) = c.rack else { return Err("Missing slot".into()) };
    let host = component(m, m.elements.id(cabinet).ok_or("Missing cabinet")?)?;
    let g = grid(m, host).ok_or("Invalid cabinet")?;
    if ((organizer::is_guide(&c.family) || power::output_count(&c.family) > 0) && g.kind != Kind::Rack)
        || !eligible(m, c)
        || c.level != host.level
        || row == 0
        || row > g.rows
        || slot == 0
        || span == 0
        || slot.saturating_add(span) > g.slots + 1
    {
        return Err("Invalid equipment or position".into());
    }
    let [a, b] = validate(m, host, g)?;
    let [lo, hi] = bounds(m, c)?;
    let pitch = (b[2] - a[2]) / f64::from(g.rows);
    let mid = f64::from(slot - 1) + f64::from(span) / 2.;
    let (x, z, w, h) = match g.kind {
        Kind::Rack => (0., (a[2] + b[2]) / 2. + (mid - f64::from(g.slots) / 2.) * UNIT, 483., f64::from(span) * UNIT),
        Kind::Din => ((mid - f64::from(g.slots) / 2.) * MODULE, b[2] - (f64::from(row) - 0.5) * pitch, f64::from(span) * MODULE, pitch),
    };
    // Stock cabinets include a projecting front door. Keep the equipment behind it.
    let door = match g.kind {
        Kind::Rack => 25.,
        Kind::Din => 12.,
    };
    if hi[0] - lo[0] > w + 1e-6 || hi[2] - lo[2] > h + 1e-6 || hi[1] - lo[1] > b[1] - a[1] - door + 1e-6 {
        return Err("Device exceeds available space".into());
    }
    let dx = x + (a[0] + b[0] - lo[0] - hi[0]) / 2.;
    let dy = a[1] + door - lo[1];
    let (sin, cos) = host.angle.to_radians().sin_cos();
    Ok((P2(host.at.0 + dx * cos - dy * sin, host.at.1 + dx * sin + dy * cos), host.offset + z - (hi[2] + lo[2]) / 2., host.angle))
}
pub(crate) fn check(m: &Model) -> Result<(), String> {
    let mut used = BTreeSet::new();
    sheet::check(m)?;
    if m.elements.values().any(|e| matches!(e,Element::Component(c) if matches!(c.rack,Some(Layout::Member{..})))) {
        power::check(m)?;
    }
    for (_, e) in m.elements.iter() {
        let Element::Component(c) = e else { continue };
        match c.rack {
            Some(Layout::Cabinet(g)) => {
                if grid(m, c).is_none()
                    || !matches!(m.families.get(&c.family).map(|f| f.category), Some(Category::Rack | Category::Equipment))
                {
                    return Err("Invalid cabinet family".into());
                }
                validate(m, c, g)?;
            }
            Some(Layout::Member { cabinet, row, slot, span, .. }) => {
                let (p, z, a) = position(m, c)?;
                if (c.at.0 - p.0).abs() > 1e-6 || (c.at.1 - p.1).abs() > 1e-6 || (c.offset - z).abs() > 1e-6 || c.angle != a {
                    return Err("Move mounted equipment in the cabinet layout".into());
                }
                for i in slot..slot + span {
                    if !used.insert((cabinet, row, i)) {
                        return Err("Position is occupied".into());
                    }
                }
            }
            None => {}
        }
    }
    Ok(())
}
pub(crate) fn follow(m: &mut Model, before: &Model) -> Result<(), String> {
    let mut changes = Vec::new();
    for (&id, e) in m.elements.iter() {
        let Element::Component(c) = e else { continue };
        let Some(Layout::Member { cabinet, .. }) = c.rack else { continue };
        if m.elements.get(cabinet).is_none() {
            return Err("Remove equipment from the cabinet before deleting it".into());
        }
        let (at, offset, angle) = position(m, c)?;
        if (c.at, c.offset, c.angle) == (at, offset, angle) {
            continue;
        }
        if m.is_pinned(id) {
            return Err("Mounted device is pinned".into());
        }
        if let Some(Element::Component(old)) = before.elements.get(m.guid(id))
            && old.rack == c.rack
            && (old.at, old.offset, old.angle) != (c.at, c.offset, c.angle)
            && before.elements.get(cabinet) == m.elements.get(cabinet)
        {
            return Err("Move mounted equipment in the cabinet layout".into());
        }
        changes.push((id, Component { at, offset, angle, ..c.clone() }));
    }
    if changes.is_empty() && !organizer::changed(m, before) && m.families.identity().is_of(&before.families) {
        return Ok(());
    }
    for (id, c) in changes {
        m.elements.insert(id, Element::Component(c));
    }
    power::follow(m)?;
    organizer::follow(m, before)
}
fn apply(s: &mut Session, p: &Value) -> R {
    only(CMD, p, &["cabinet", "grid", "device", "slot", "span", "row", "remove"])?;
    let id = element_id(CMD, &s.model, &p["cabinet"])?;
    let cabinet = s.model.guid(id);
    let mut host = component(&s.model, id)?.clone();
    let remove = flag(CMD, p, "remove")?;
    let g = if let Some(v) = p.get("grid") {
        serde_json::from_value(v.clone()).map_err(|e| e.to_string())?
    } else {
        grid(&s.model, &host).ok_or("Select a cabinet")?
    };
    if matches!(host.rack, Some(Layout::Member { .. })) || s.model.is_pinned(id) && host.rack != Some(Layout::Cabinet(g)) {
        return Err("Cannot configure this cabinet".into());
    }
    if grid(&s.model, &host).is_some_and(|old| old.kind != g.kind) && members(&s.model, cabinet).next().is_some() {
        return Err("Empty the cabinet before changing the mounting system".into());
    }
    if (remove || p.get("device").is_none()) && ["row", "slot", "span"].iter().any(|k| p.get(k).is_some()) {
        return Err("Select a device for this slot".into());
    }
    if remove && p.get("device").is_none() {
        return Err("Select a mounted device".into());
    }
    host.rack = Some(Layout::Cabinet(g));
    validate(&s.model, &host, g)?;
    s.model_mut().elements.insert(id, Element::Component(host));
    if let Some(v) = p.get("device") {
        let device = element_id(CMD, &s.model, v)?;
        let mut c = component(&s.model, device)?.clone();
        if device == id || s.model.is_pinned(device) || !eligible(&s.model, &c) {
            return Err("Cannot mount this device".into());
        }
        let (at, offset, angle) = match c.rack {
            Some(Layout::Member { cabinet: h, at, offset, angle, .. }) if h == cabinet => (at, offset, angle),
            None if !remove => (c.at, c.offset, c.angle),
            _ => return Err("Device belongs to another cabinet or is not mounted here".into()),
        };
        if remove {
            c.rack = None;
            c.at = at;
            c.offset = offset;
            c.angle = angle;
        } else {
            let n = |key: &str| serde_json::from_value::<u16>(p.get(key).cloned().unwrap_or(json!(1))).map_err(|e| e.to_string());
            c.rack = Some(Layout::Member { cabinet, row: n("row")?, slot: n("slot")?, span: n("span")?, at, offset, angle });
        }
        s.model_mut().elements.insert(device, Element::Component(c));
    }
    Ok(json!({"cabinet":id,"grid":g,"device":p["device"]}))
}

pub mod front;
pub mod organizer;
pub mod power;
pub mod sheet;
const INSERT: &str = "rack_insert";
pub(crate) const ADD: Command = edit(
    INSERT,
    "Insert from catalogue",
    &[],
    "{cabinet:id|GUID, family:string, type?:string, slot:number, row?:1, span?:number}. Create and mount a project type in one edit. Omit span to use the body dimensions.",
    insert,
);

pub fn catalogue_type(f: &crate::family::Family, ty: &str) -> bool {
    !f.is_annotation()
        && f.adaptive.is_none()
        && (matches!(
            f.category,
            Category::Equipment
                | Category::Generic
                | Category::PatchPanel
                | Category::NetworkSwitch
                | Category::AlarmPanel
                | Category::Outlet
                | Category::Switch
                | Category::DataOutlet
        ) || f.device_passports.contains_key(ty))
}

pub const STOCK: [&str; 6] = [power::PDU, power::UPS, organizer::FAMILY, "Video Recorder", "Master clock", "DIN module"];
fn insert(s: &mut Session, p: &Value) -> R {
    use super::systems::System;
    use crate::commands::{string, work_plane};
    only(INSERT, p, &["cabinet", "family", "type", "slot", "row", "span"])?;
    let id = element_id(INSERT, &s.model, &p["cabinet"])?;
    let host = component(&s.model, id)?;
    let g = grid(&s.model, host).ok_or("Select a cabinet")?;
    let mut family = string(INSERT, p, "family")?.ok_or("Select a family")?;
    let lang = s.model.language;
    let mut args = json!({"level":host.level,"at":host.at,"angle":host.angle});
    if !s.model.families.contains_key(&family) && STOCK.contains(&family.as_str()) {
        let def = super::equipment::definition(lang, &family).ok_or("Missing equipment definition")?;
        family = def["name"].as_str().ok_or("Missing family name")?.to_owned();
        if !s.model.families.contains_key(&family) {
            crate::commands::family(s, &def)?;
        }
    }
    args["family"] = json!(family);
    if let Some(ty) = string(INSERT, p, "type")? {
        args["type"] = json!(ty);
    }
    let slot = p.get("slot").ok_or("Select a position")?;
    let created = work_plane::component(s, &args)?;
    let device = element_id(INSERT, &s.model, &created["id"])?;
    let c = component(&s.model, device)?;
    let f = s.model.families.get(&c.family).ok_or("Missing family")?;
    let name = format!("{}: {}", c.family, c.type_name);
    if s.model.library.id(&crate::library::Kind::FamilyType, &name).and_then(|k| s.model.library.get(k)).is_some_and(|v| v.placeholder) {
        return Err("Select a catalogue product".into());
    }
    let mut params = json!({"cabinet":id,"device":device,"slot":slot});
    if let Some(row) = p.get("row") {
        params["row"] = row.clone();
    }
    params["span"] = match p.get("span") {
        Some(n) => n.clone(),
        None => json!(minimum(&s.model, c, g.kind).ok_or("Missing device dimensions")?.max(1)),
    };
    if !f.device_passports.contains_key(&c.type_name) {
        let recorder = family == "Video Recorder" || family == lang.word("Video Recorder");
        let active = f.category == Category::NetworkSwitch || recorder || family == "Master clock" || family == lang.word("Master clock");
        let default = match f.category {
            Category::NetworkSwitch => Some(System::Lan),
            Category::PatchPanel => Some(System::Sks),
            _ if organizer::is_guide(&family) => Some(System::Sks),
            _ if recorder => Some(System::Sot),
            _ => None,
        };
        if let Some(system) = default
            && let Some(Element::Component(c)) = s.model_mut().elements.get_mut(device)
        {
            c.systems.push(system);
        }
        if g.kind == Kind::Rack {
            power::provision(s, device, &family, active)?;
        }
        if recorder {
            super::lines::electrical_terminal(s, &json!({"device":device,"name":"Ethernet","system":"sot","purpose":"data"}))?;
        }
    }
    apply(s, &params)
}
