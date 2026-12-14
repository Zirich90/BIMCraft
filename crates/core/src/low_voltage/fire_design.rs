use crate::engine::{Command, Session};
use crate::model::MAX_TEXT;
use serde_json::{Value, json};

use crate::commands::*;

fn positive(c: &str, p: &Value, key: &str) -> Result<f64, String> {
    num(c, p, key)?.filter(|value| *value > 0.0).ok_or_else(|| bad(c, format!("{key} must be positive")))
}

pub(crate) fn amplifier(_: &mut Session, p: &Value) -> R {
    bimcraft_design_calculations::amplifier(p)
}

pub(crate) fn sound(_: &mut Session, p: &Value) -> R {
    bimcraft_design_calculations::sound(p)
}

pub(crate) fn parts(_: &mut Session, p: &Value) -> R {
    bimcraft_design_calculations::parts(p)
}

pub(crate) fn okl(_: &mut Session, p: &Value) -> R {
    const C: &str = "fire_okl_check";
    const PARTS: [&str; 4] = ["cable", "carrier", "fastener", "mounting"];
    only(C, p, &["required_min", "installed", "tested", "profile"])?;
    let profile = super::systems::param(&p["profile"]).map_err(|e| bad(C, e))?;
    if profile.is_some_and(|profile| !profile.requires_okl()) && p.get("required_min").is_none() {
        return Ok(json!({"status":"optional","profile":profile}));
    }
    let required = positive(C, p, "required_min")?;
    let mut missing = Vec::new();
    let mut mismatches = Vec::new();
    let mut assemblies = [None; 2];
    let mut duration = None;
    let mut document = None;
    for (i, side) in ["installed", "tested"].into_iter().enumerate() {
        let Some(assembly) = p.get(side) else {
            missing.push(side.to_owned());
            continue;
        };
        let keys = if i == 0 {
            &["cable", "carrier", "fastener", "mounting", "pitch_mm"][..]
        } else {
            &["cable", "carrier", "fastener", "mounting", "pitch_mm", "duration_min", "document"][..]
        };
        only(C, assembly, keys)?;
        let text = |key: &str| {
            assembly
                .get(key)
                .map(|value| {
                    value
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && s.len() <= MAX_TEXT)
                        .ok_or_else(|| bad(C, format!("{side}.{key} must be bounded nonempty text")))
                })
                .transpose()
        };
        let mut parts = [None; PARTS.len()];
        for (index, key) in PARTS.into_iter().enumerate() {
            parts[index] = text(key)?;
            if parts[index].is_none() {
                missing.push(format!("{side}.{key}"));
            }
        }
        let pitch = num(C, assembly, "pitch_mm")?;
        match pitch {
            Some(value) if value <= 0.0 => return Err(bad(C, format!("{side}.pitch_mm must be positive"))),
            None => missing.push(format!("{side}.pitch_mm")),
            _ => {}
        }
        assemblies[i] = Some((parts, pitch));
        if i == 1 {
            duration = num(C, assembly, "duration_min")?;
            match duration {
                Some(value) if value <= 0.0 => return Err(bad(C, "tested.duration_min must be positive")),
                None => missing.push("tested.duration_min".to_owned()),
                _ => {}
            }
            document = text("document")?;
            if document.is_none() {
                missing.push("tested.document".to_owned());
            }
        }
    }
    if let [Some((installed, installed_pitch)), Some((tested, tested_pitch))] = assemblies {
        for (i, field) in PARTS.into_iter().enumerate() {
            if installed[i].zip(tested[i]).is_some_and(|(a, b)| a != b) {
                mismatches.push(field);
            }
        }
        if installed_pitch.zip(tested_pitch).is_some_and(|(a, b)| (a - b).abs() > 1e-6) {
            mismatches.push("pitch_mm");
        }
    }
    let insufficient = duration.is_some_and(|minutes| minutes < required);
    let status = if insufficient || !mismatches.is_empty() {
        "does_not_match"
    } else if missing.is_empty() {
        "matches_declared_evidence"
    } else {
        "missing_evidence"
    };
    Ok(json!({"required_min":required,"tested_min":duration,"document":document,"missing":missing,
        "mismatches":mismatches,"insufficient_duration":insufficient,"status":status}))
}
pub(crate) const SOUE_AMPLIFIER_LOAD: Command = other(
    "soue_amplifier_load",
    "Voice Alarm Amplifier Load",
    "{rated_w:number, reserve_percent?:number, taps_w:[number|null,:]} check one constant-voltage output. Use tap ratings at its output voltage and include all simultaneous loads; null identifies a missing rating",
    amplifier,
);
pub(crate) const SOUE_SOUND_CHECK: Command = other(
    "soue_sound_check",
    "Voice Alarm Sound Check",
    "{room:apartment|other|sleeping, class_f11?:bool, design_max_dba?:number, points:[{noise_dba?:number, signal_dba?:number, supplementary_alarm?:bool},:]} check supplied A-weighted levels with doors closed at 1.5 m above the floor, or at each sleeper's head. Supply effective noise during alarm",
    sound,
);
pub(crate) const FIRE_CARRIER_PARTS: Command = other(
    "fire_carrier_parts",
    "Carrier Parts Estimate",
    "{runs:[{length_m:number, support_pitch_m:number, section_m?:number},:], bends?:integer, tees?:integer, unlicensed_workstations?:integer} estimate supports including both ends, section connectors, bends, tees and software licences",
    parts,
);
pub(crate) const FIRE_OKL_CHECK: Command = other(
    "fire_okl_check",
    "Fire-Resistant Wiring Evidence",
    "{profile?:sps|soue_light|soue_sound|soue_voice|sot|skud|ots|mgn, required_min?:number, installed?:{cable:string, carrier:string, fastener:string, mounting:string, pitch_mm:number}, tested?:{cable:string, carrier:string, fastener:string, mounting:string, pitch_mm:number, duration_min:number, document:string}} compare one installed assembly with the declared documented test configuration. Use the design-required duration and report missing evidence",
    okl,
);
