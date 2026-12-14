//! Stock bodies for low-voltage equipment. Their catalogue types and electrical terminals can be configured in a project.

use super::systems::System;
use crate::language::Language;
use bimcraft_i18n::msg;
use serde_json::{Value, json};

const DIN: &str = msg!("DIN module");
const CLOCK: &str = msg!("Master clock");
const RECORDER: &str = msg!("Video Recorder");
const ACCESS_CONTROLLER: &str = msg!("Door Controller");
const READER: &str = msg!("Card Reader");
const LOCK: &str = msg!("Electric Lock");
const EXIT_BUTTON: &str = msg!("Request to Exit Button");
const INTRUSION_PANEL: &str = msg!("Intrusion Control Panel");
const CONTACT: &str = msg!("Magnetic Door Contact");
const AMPLIFIER: &str = msg!("Voice Evacuation Amplifier");
const CALL_STATION: &str = msg!("Accessible Call Station");
const DISPATCH: &str = msg!("Emergency Communication Station");

/// Suggested equipment by system, including equipment already present in the standard library.
pub fn families(system: System) -> &'static [&'static str] {
    match system {
        System::Sps | System::Sks | System::Suppression | System::Lan => &[],
        System::SoueLight => &["Fire Alarm Panel", "Exit Sign"],
        System::SoueSound => &["Fire Alarm Panel", "Sounder"],
        System::SoueVoice => &[AMPLIFIER, "Ceiling Speaker"],
        System::Sot => &[RECORDER, "Camera"],
        System::Skud => &[ACCESS_CONTROLLER, READER, LOCK, EXIT_BUTTON],
        System::Ots => &[INTRUSION_PANEL, CONTACT, "Motion Detector", "Sounder"],
        System::Mgn | System::Intercom => &[DISPATCH, CALL_STATION],
    }
}

/// A stock family that is added on demand. Its dimensions and mounting height describe a generic body.
pub fn definition(language: Language, name: &str) -> Option<Value> {
    let (role, width, depth, height, elevation) = match name {
        super::rack::power::PDU => ("equipment", 482.6, 85., 44., 1200.),
        super::rack::power::UPS => ("equipment", 440., 400., 88., 1200.),
        super::rack::organizer::FAMILY => ("generic", 482.6, 65., 44., 1200.),
        DIN => ("generic", 17.5, 70.0, 90.0, 1300.0),
        CLOCK => ("generic", 440.0, 200.0, 44.0, 1200.0),
        RECORDER => ("equipment", 440.0, 285.0, 46.0, 1200.0),
        ACCESS_CONTROLLER => ("equipment", 240.0, 80.0, 260.0, 1500.0),
        READER => ("generic", 62.0, 25.0, 120.0, 1100.0),
        LOCK => ("generic", 240.0, 53.0, 28.0, 2100.0),
        EXIT_BUTTON => ("generic", 85.0, 28.0, 85.0, 1100.0),
        INTRUSION_PANEL => ("equipment", 280.0, 85.0, 270.0, 1500.0),
        CONTACT => ("generic", 66.0, 17.0, 18.0, 2100.0),
        AMPLIFIER => ("equipment", 483.0, 330.0, 88.0, 1400.0),
        CALL_STATION => ("generic", 90.0, 27.0, 125.0, 850.0),
        DISPATCH => ("equipment", 230.0, 55.0, 150.0, 1200.0),
        _ => return None,
    };
    let w = language.word(msg!("Width"));
    let d = language.word(msg!("Depth"));
    let h = language.word(msg!("Height"));
    let mounting = language.word(msg!("Mounting Height"));
    let half = format!("{w} / 2");
    let left = format!("-({half})");
    let front = format!("-({d})");
    Some(json!({
        "name": if name==super::rack::organizer::FAMILY && language.code()=="ru"{super::rack::organizer::RU}else{super::rack::power::label(language.word(name),language.code()=="ru")}, "category":role,
        "parameters":[{"name":w,"value":width},{"name":d,"value":depth},{"name":h,"value":height},{"name":mounting,"value":elevation}],
        "types":{(language.word("Default")):{}},
        "forms":[{"profile":[[left,front],[half,front],[half,0],[left,0]],
            "from":format!("{mounting} - {h} / 2"),"to":format!("{mounting} + {h} / 2")}]
    }))
}

/// Model data needed by scripts which place equipment beside openings.
pub(crate) const OPENING_CONTEXT: crate::engine::Command = crate::commands::other(
    "opening_context",
    "Opening Placement Data",
    "{ids:[door/window id|GUID,…], families?:[name,…]} read opening faces, installed equipment and project family names for placement",
    opening_context,
);

fn opening_context(s: &mut crate::engine::Session, p: &Value) -> crate::commands::R {
    use crate::commands::{bad, ids_param, only};
    use crate::model::Element;
    const C: &str = "opening_context";
    only(C, p, &["ids", "families"])?;
    let m = &s.model;
    let ids = ids_param(C, m, p)?;
    let mut openings = std::collections::BTreeMap::new();
    for id in ids {
        let Some(e @ (Element::Door(o) | Element::Window(o))) = m.elements.get(id) else {
            return Err(bad(C, format!("{id} must be a door or window")));
        };
        let w = m.wall(o.host).ok_or("opening host missing")?;
        let t = m.opening_type(e).ok_or("opening type missing")?;
        let mut faces = serde_json::Map::new();
        for face in ["interior", "exterior"] {
            let (origin, along, normal) = m.run_mount_frame(&crate::model::RunMount { host: o.host, face: face.into() })?;
            faces.insert(
                face.into(),
                json!({"centre":[origin[0]+along[0]*o.offset,origin[1]+along[1]*o.offset],
                "along":[along[0],along[1]],"normal":[normal[0],normal[1]]}),
            );
        }
        openings.insert(
            m.guid(id),
            json!({"id":id,"guid":m.guid(id),"host":o.host,"level":w.level,"width":t.width,
            "top":w.base_offset+o.sill+t.height,"flip_hand":o.flip_hand,"flip_facing":o.flip_facing,"faces":faces,"installed":[]}),
        );
    }
    for (id, e) in m.elements.iter() {
        if let Element::Component(c) = e
            && c.is_placed()
            && let Some(guid) = c.provision.as_ref().and_then(|p| p.host)
            && let Some(opening) = openings.get_mut(&guid)
            && let Some(installed) = opening["installed"].as_array_mut()
        {
            installed.push(json!({"id":id,"family":c.family,"systems":c.systems,"face":c.mount.as_ref().map(|m|&m.face)}));
        }
    }
    let mut families = serde_json::Map::new();
    if let Some(names) = p.get("families") {
        let names = names.as_array().filter(|a| a.len() <= 64).ok_or("give up to 64 family names")?;
        for key in names {
            let key = key.as_str().ok_or("family name must be text")?;
            let name = if m.families.contains_key(key) { key } else { m.language.word(key) };
            let stock = if m.families.contains_key(name) { None } else { definition(m.language, key) };
            if stock.is_none() && !m.families.contains_key(name) {
                return Err(bad(C, format!("unknown family {key}")));
            }
            let mounting = m.language.word("Mounting Height");
            let height = m
                .families
                .get(name)
                .and_then(|f| f.types.keys().next().and_then(|ty| f.values(ty, &Default::default()).ok()))
                .and_then(|v| match v.get(mounting) {
                    Some(crate::family::Val::Number(n)) => Some(*n),
                    _ => None,
                })
                .or_else(|| stock.as_ref()?.get("parameters")?.as_array()?.iter().find(|p| p["name"] == mounting)?["value"].as_f64())
                .unwrap_or_default();
            families.insert(key.into(), json!({"name":name,"definition":stock,"mount_height":height}));
        }
    }
    Ok(
        json!({"openings":openings.into_values().collect::<Vec<_>>(),"families":families,"range_parameter":m.language.word(super::coverage::RANGE),"angle_parameter":m.language.word(super::coverage::ANGLE)}),
    )
}
