use crate::commands::*;
use crate::engine::{Command, Session};
use crate::model::{Element, Id, MAX_POINTS, Model};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn fire_voltage_drop(_: &mut Session, p: &Value) -> R {
    bimcraft_design_calculations::voltage(p)
}

fn fire_line_load(s: &mut Session, p: &Value) -> R {
    line_load(&s.model, p)
}

pub(super) fn line_load(m: &Model, p: &Value) -> R {
    const C: &str = "fire_line_load";
    only(C, p, &["id", "loads", "limit_ma", "reserve_percent"])?;
    let id = element_id(C, m, &p["id"])?;
    let Some(Element::ElectricalLine(line)) = m.elements.get(id) else { return Err(bad(C, "select an electrical line")) };
    let devices: BTreeSet<Id> = line
        .members()
        .chain(line.isolators.iter().copied())
        .filter(|guid| *guid != line.source)
        .filter_map(|guid| m.elements.id(guid))
        .collect();
    let current = |entry: &Value, key: &str| {
        let value = num(C, entry, key)?;
        if value.is_some_and(|ma| ma < 0.0) {
            return Err(bad(C, format!("{key} must be nonnegative")));
        }
        Ok(value)
    };
    let mut outputs = line.terminals.iter().filter_map(|&g| match m.elements.get(g) {
        Some(Element::ElectricalTerminal(t)) if t.device == line.source => Some(t),
        _ => None,
    });
    let source = outputs.next().filter(|_| outputs.next().is_none());
    let limit = current(p, "limit_ma")?.or_else(|| source.and_then(|t| t.limit_ma));
    let reserve = num(C, p, "reserve_percent")?.unwrap_or_default();
    if !(0.0..=100.0).contains(&reserve) {
        return Err(bad(C, "reserve_percent must be between 0 and 100"));
    }
    let allowed = limit.map(|ma| ma * (1.0 - reserve / 100.0));
    let mut loads = BTreeMap::new();
    if let Some(entries) = p.get("loads") {
        let entries = entries
            .as_array()
            .filter(|entries| entries.len() <= MAX_POINTS)
            .ok_or_else(|| bad(C, format!("loads must be an array of at most {MAX_POINTS} entries")))?;
        for entry in entries {
            only(C, entry, &["id", "standby_ma", "fire_ma"])?;
            let device = element_id(C, m, &entry["id"])?;
            if !devices.contains(&device) {
                return Err(bad(C, format!("{device} is not a line load device")));
            }
            let values = [current(entry, "standby_ma")?, current(entry, "fire_ma")?];
            if loads.insert(device, values).is_some() {
                return Err(bad(C, format!("duplicate load for device {device}")));
            }
        }
    }
    for (device, port) in super::load::inputs(m, line) {
        if let Some(id) = m.elements.id(device)
            && let Some((_, t)) = port
        {
            loads.entry(id).or_insert([t.standby_ma, t.fire_ma]);
        }
    }
    let mode = |index: usize| {
        let mut known_ma = 0.0;
        let mut missing_ids = Vec::new();
        for device in &devices {
            if let Some(ma) = loads.get(device).and_then(|values| values[index]) {
                known_ma += ma;
            } else {
                missing_ids.push(device);
            }
        }
        let total = missing_ids.is_empty().then_some(known_ma);
        let over_limit = allowed.and_then(|ma| {
            let exceeds = known_ma - ma > 1e-9;
            if exceeds { Some(true) } else { total.map(|_| false) }
        });
        json!({"known_ma":known_ma,"total_ma":total,"missing_ids":missing_ids,"over_limit":over_limit})
    };
    Ok(json!({"id":id,"limit_ma":limit,"reserve_percent":reserve,"allowed_ma":allowed,"standby":mode(0),"fire":mode(1)}))
}

fn fire_battery(_: &mut Session, p: &Value) -> R {
    bimcraft_design_calculations::battery(p)
}

pub(crate) const FIRE_VOLTAGE_DROP: Command = other(
    "fire_voltage_drop",
    "Fire Voltage Drop",
    "{source_v:number, segments:[{length_m?:number, ohm_per_km?:number, load_ma?:number, min_v?:number},:]} calculate a two-conductor radial DC line from source to end for one operating mode. Give installed one-way length, resistance per conductor at design temperature, local load and minimum device voltage",
    fire_voltage_drop,
);
pub(crate) const FIRE_LINE_LOAD: Command = other(
    "fire_line_load",
    "Fire Line Load",
    "{id:line id|GUID, loads?:[{id:device id|GUID, standby_ma?:number, fire_ma?:number},:], limit_ma?:number, reserve_percent?:number} sum device and isolator currents per mode. Use explicit overrides or the unique source port limit and each unique input’s separate standby/fire currents. Reserve defaults to zero. Missing currents are reported by device",
    fire_line_load,
);
pub(crate) const FIRE_BATTERY: Command = other(
    "fire_battery",
    "Fire Battery Capacity",
    "{standby_a?:number, fire_a?:number, source_a?:number, end_capacity_percent?:number, load_factor?:number, standby_load_factor?:number, fire_load_factor?:number, installed_ah?:number} size one backup battery bank under SP 6.13130.2025 Appendix B. Give equipment currents referred to the battery, excluding the source's own current. Use either one documented load factor (B.1) or both mode-specific factors (B.2). With installed capacity and positive fire current, report fire-only runtime (B.4). Missing capacity inputs are reported",
    fire_battery,
);
