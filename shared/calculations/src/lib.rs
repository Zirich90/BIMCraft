//! Arithmetic used by the independent SMP automations and existing native command entry points.
use serde_json::{Value, json};
type R = Result<Value, String>;
const MAX_COORD: f64 = 1e9;
const MAX_MESSAGE: usize = 2000;
const MAX_POINTS: usize = 10_000;
fn bad(cmd: &str, msg: impl std::fmt::Display) -> String {
    let text = format!("{cmd}: {msg}");
    match text.char_indices().nth(MAX_MESSAGE) {
        Some((cut, _)) => format!("{}… ({} more characters)", &text[..cut], text[cut..].chars().count()),
        None => text,
    }
}

fn absent(v: Option<&Value>) -> bool {
    matches!(v, None | Some(Value::Null))
}

fn only(c: &str, p: &Value, keys: &[&str]) -> Result<(), String> {
    match p.as_object().and_then(|o| o.keys().find(|k| !keys.contains(&k.as_str()))) {
        Some(k) => Err(bad(c, format!("`{k}` isn't one of its parameters: {}", keys.join(", ")))),
        None => Ok(()),
    }
}

fn num(c: &str, p: &Value, key: &str) -> Result<Option<f64>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|x| x.is_finite() && x.abs() <= MAX_COORD)
            .map(Some)
            .ok_or_else(|| bad(c, format!("`{key}` must be a number in mm, got {v}"))),
        None => Ok(None),
    }
}

fn flag(c: &str, p: &Value, key: &str) -> Result<bool, String> {
    match p.get(key) {
        v if absent(v) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(v) => Err(bad(c, format!("`{key}` must be true or false, got {v}"))),
        None => Ok(false),
    }
}
fn rows<'a>(c: &str, p: &'a Value, key: &str) -> Result<&'a [Value], String> {
    p[key]
        .as_array()
        .filter(|values| (1..=MAX_POINTS).contains(&values.len()))
        .map(Vec::as_slice)
        .ok_or_else(|| bad(c, format!("{key} must have 1 to {MAX_POINTS} entries")))
}

fn positive(c: &str, p: &Value, key: &str) -> Result<f64, String> {
    num(c, p, key)?.filter(|value| *value > 0.0).ok_or_else(|| bad(c, format!("{key} must be positive")))
}

/// Voltage at each load on a radial DC line, from round-trip resistance and local current.
fn radial_voltage(source_v: f64, segments: &[(f64, f64)]) -> Vec<f64> {
    let mut current = 0.0;
    let mut voltages: Vec<_> = segments
        .iter()
        .rev()
        .map(|&(resistance, load)| {
            current += load;
            resistance * current
        })
        .collect();
    voltages.reverse();
    let mut voltage = source_v;
    for drop in &mut voltages {
        voltage -= *drop;
        *drop = voltage;
    }
    voltages
}

pub fn voltage(p: &Value) -> R {
    const C: &str = "fire_voltage_drop";
    const FIELDS: [&str; 4] = ["length_m", "ohm_per_km", "load_ma", "min_v"];
    only(C, p, &["source_v", "segments"])?;
    let source = num(C, p, "source_v")?
        .filter(|value| *value > 0.0 && *value <= 100_000.0)
        .ok_or_else(|| bad(C, "give a positive source_v within the voltage limit"))?;
    let segments = p["segments"]
        .as_array()
        .filter(|rows| (1..=MAX_POINTS).contains(&rows.len()))
        .ok_or_else(|| bad(C, format!("give 1 to {MAX_POINTS} segments in source order")))?;
    let mut missing = Vec::new();
    let mut electrical = Vec::with_capacity(segments.len());
    let mut minima = Vec::with_capacity(segments.len());
    for (i, row) in segments.iter().enumerate() {
        only(C, row, &FIELDS)?;
        let mut absent = Vec::new();
        let mut values = [0.0; FIELDS.len()];
        for (index, field) in FIELDS.into_iter().enumerate() {
            match num(C, row, field)? {
                Some(value) if value >= 0.0 => values[index] = value,
                Some(_) => return Err(bad(C, format!("segment {}: {field} must be nonnegative", i + 1))),
                None => absent.push(field),
            }
        }
        if !absent.is_empty() {
            missing.push(json!({"segment":i + 1,"fields":absent}));
        }
        let [length, resistance, current, minimum] = values;
        electrical.push((2.0 * length / 1000.0 * resistance, current / 1000.0));
        minima.push(minimum);
    }
    if !missing.is_empty() {
        return Ok(json!({"source_v":source,"segments":null,"missing":missing}));
    }
    let points: Vec<_> = radial_voltage(source, &electrical)
        .into_iter()
        .zip(minima)
        .enumerate()
        .map(|(i, (voltage, minimum))| {
            json!({"segment":i + 1,"voltage_v":voltage,"drop_v":source - voltage,"min_v":minimum,"below_minimum":minimum - voltage > 1e-9})
        })
        .collect();
    Ok(json!({"source_v":source,"segments":points,"missing":missing}))
}

pub fn battery(p: &Value) -> R {
    const C: &str = "fire_battery";
    const INPUTS: [&str; 8] = [
        "standby_a",
        "fire_a",
        "source_a",
        "end_capacity_percent",
        "load_factor",
        "installed_ah",
        "standby_load_factor",
        "fire_load_factor",
    ];
    const STANDBY_H: f64 = 24.0;
    const FIRE_H: f64 = 1.0;
    only(C, p, &INPUTS)?;
    let mut missing = Vec::new();
    let mut values = [None; INPUTS.len()];
    for (i, key) in INPUTS.into_iter().enumerate() {
        let value = num(C, p, key)?;
        if let Some(value) = value {
            let valid = match key {
                "end_capacity_percent" => value > 0.0 && value <= 100.0,
                "load_factor" | "installed_ah" | "standby_load_factor" | "fire_load_factor" => value > 0.0,
                _ => value >= 0.0,
            };
            if !valid {
                return Err(bad(C, format!("invalid {key}: {value}")));
            }
        } else if i < 4 {
            missing.push(key);
        }
        values[i] = value;
    }
    let [standby, fire, source, remaining, load, installed, standby_load, fire_load] = values;
    let separate = standby_load.is_some() || fire_load.is_some();
    let (standby_factor, fire_factor) = if separate {
        if load.is_some() {
            return Err(bad(C, "use load_factor or the two mode-specific load factors"));
        }
        if standby_load.is_none() {
            missing.push("standby_load_factor");
        }
        if fire_load.is_none() {
            missing.push("fire_load_factor");
        }
        (standby_load, fire_load)
    } else {
        if load.is_none() {
            missing.push("load_factor");
        }
        (load, load)
    };
    let aging_factor = remaining.map(|percent| 100.0 / percent);
    let runtime = match (installed, fire, remaining) {
        (Some(capacity), Some(current), Some(percent)) if current > 0.0 => Some(capacity * (percent / 100.0) / current),
        _ => None,
    };
    if aging_factor.is_some_and(|factor| !factor.is_finite()) || runtime.is_some_and(|hours| !hours.is_finite()) {
        return Err(bad(C, "battery inputs must produce finite results"));
    }
    let mut report = json!({
        "standard": if separate { "SP 6.13130.2025 Appendix B, B.2" } else { "SP 6.13130.2025 Appendix B, B.1" },
        "standby_h": STANDBY_H, "fire_h": FIRE_H,
        "installed_ah": installed, "required_ah": null, "fire_runtime_h": runtime,
        "status": "missing_data", "missing": missing,
    });
    if let (Some(standby), Some(fire), Some(source), Some(aging_factor), Some(standby_factor), Some(fire_factor)) =
        (standby, fire, source, aging_factor, standby_factor, fire_factor)
    {
        let standby_ah = (standby + source) * STANDBY_H;
        let fire_ah = (fire + source) * FIRE_H;
        let required_ah = if let Some(load) = load {
            (standby_ah + fire_ah) * load * aging_factor
        } else {
            (standby_ah * standby_factor + fire_ah * fire_factor) * aging_factor
        };
        if !required_ah.is_finite() {
            return Err(bad(C, "end_capacity_percent is too small for a finite calculation"));
        }
        report["standby_ah"] = json!(standby_ah);
        report["fire_ah"] = json!(fire_ah);
        report["aging_factor"] = json!(aging_factor);
        if separate {
            report["standby_load_factor"] = json!(standby_factor);
            report["fire_load_factor"] = json!(fire_factor);
        } else {
            report["load_factor"] = json!(load);
        }
        report["required_ah"] = json!(required_ah);
        report["status"] = json!(match installed {
            Some(capacity) if capacity < required_ah => "insufficient_capacity",
            Some(_) => "sufficient_capacity",
            None => "calculated",
        });
    }
    Ok(report)
}

pub fn amplifier(p: &Value) -> R {
    const C: &str = "soue_amplifier_load";
    only(C, p, &["rated_w", "reserve_percent", "taps_w"])?;
    const MAX_WATTS: f64 = 1_000_000.0;
    let rated = positive(C, p, "rated_w")?;
    if rated > MAX_WATTS {
        return Err(bad(C, "rated_w must not exceed 1000000 W"));
    }
    let reserve = num(C, p, "reserve_percent")?.unwrap_or_default();
    if !(0.0..=100.0).contains(&reserve) {
        return Err(bad(C, "reserve_percent must be between 0 and 100"));
    }
    let allowed = rated * (1.0 - reserve / 100.0);
    let mut known = 0.0;
    let mut missing = Vec::new();
    for (i, tap) in rows(C, p, "taps_w")?.iter().enumerate() {
        if tap.is_null() {
            missing.push(i + 1);
        } else {
            known += tap
                .as_f64()
                .filter(|w| *w > 0.0 && *w <= MAX_WATTS)
                .ok_or_else(|| bad(C, format!("tap {} must be a positive bounded wattage", i + 1)))?;
        }
    }
    let status = if known - allowed > 1e-9 {
        "overload"
    } else if missing.is_empty() {
        "within_limit"
    } else {
        "missing_data"
    };
    Ok(json!({"known_w":known,"total_w":missing.is_empty().then_some(known),"allowed_w":allowed,"missing_taps":missing,"status":status}))
}

pub fn sound(p: &Value) -> R {
    const C: &str = "soue_sound_check";
    only(C, p, &["room", "class_f11", "design_max_dba", "points"])?;
    let (base, margin, maximum, sleeping): (f64, f64, f64, bool) = match p["room"].as_str() {
        Some("apartment") => (55.0, 10.0, 110.0, false),
        Some("other") => (65.0, 15.0, 110.0, false),
        Some("sleeping") => (75.0, 15.0, 95.0, true),
        _ => return Err(bad(C, "room must be apartment, other or sleeping")),
    };
    let maximum = if flag(C, p, "class_f11")? { maximum.min(95.0) } else { maximum };
    let maximum = match num(C, p, "design_max_dba")? {
        Some(limit) if limit > 0.0 && limit <= maximum => limit,
        Some(_) => return Err(bad(C, "design_max_dba must be positive and no greater than the normative maximum")),
        None => maximum,
    };
    let mut report = Vec::new();
    for (i, point) in rows(C, p, "points")?.iter().enumerate() {
        only(C, point, &["noise_dba", "signal_dba", "supplementary_alarm"])?;
        let level = |key| {
            let value = num(C, point, key)?;
            if value.is_some_and(|db| !(0.0..=200.0).contains(&db)) {
                return Err(bad(C, format!("point {}: {key} must be between 0 and 200 dBA", i + 1)));
            }
            Ok(value)
        };
        let noise = level("noise_dba")?;
        let signal = level("signal_dba")?;
        let supplementary = point
            .get("supplementary_alarm")
            .map(|value| value.as_bool().ok_or_else(|| bad(C, "supplementary_alarm must be boolean")))
            .transpose()?;
        let mut missing = Vec::new();
        let mut violations = Vec::new();
        let minimum = noise.map(|db| {
            let minimum = base.max(db + margin);
            if db > 85.0 && !sleeping {
                match supplementary {
                    Some(true) => {}
                    Some(false) => violations.push("supplementary_alarm_required"),
                    None => missing.push("supplementary_alarm"),
                }
                minimum.max(105.0)
            } else {
                minimum
            }
        });
        if noise.is_none() {
            missing.push("noise_dba");
        }
        if let Some(db) = signal {
            if db < minimum.unwrap_or(base) {
                violations.push("below_minimum");
            }
            if db > maximum {
                violations.push("above_maximum");
            }
        } else {
            missing.push("signal_dba");
        }
        report.push(json!({"point":i + 1,"minimum_dba":minimum,"maximum_dba":maximum,"missing":missing,"violations":violations}));
    }
    Ok(json!({"standard":"SP 3.13130.2026","points":report}))
}

pub fn parts(p: &Value) -> R {
    const C: &str = "fire_carrier_parts";
    only(C, p, &["runs", "bends", "tees", "unlicensed_workstations"])?;
    let mut supports = 0;
    let mut connectors = 0;
    for run in rows(C, p, "runs")? {
        only(C, run, &["length_m", "support_pitch_m", "section_m"])?;
        let length = positive(C, run, "length_m")?;
        let intervals = |pitch: f64| {
            let count = length / pitch;
            if pitch <= 0.0 || !count.is_finite() || count > 1_000_000.0 {
                return Err(bad(C, "pitch must be positive and yield at most 1000000 intervals"));
            }
            Ok(count.ceil().max(1.0) as u64)
        };
        supports += intervals(positive(C, run, "support_pitch_m")?)? + 1;
        if let Some(section) = num(C, run, "section_m")? {
            connectors += intervals(section)? - 1;
        }
    }
    let count = |key| {
        p.get(key)
            .map(|value| {
                value.as_u64().filter(|n| *n <= 1_000_000).ok_or_else(|| bad(C, format!("{key} must be an integer from 0 to 1000000")))
            })
            .transpose()
            .map(Option::unwrap_or_default)
    };
    Ok(json!({"supports":supports,"connectors":connectors,"bends":count("bends")?,"tees":count("tees")?,
        "software_licenses":count("unlicensed_workstations")?}))
}
