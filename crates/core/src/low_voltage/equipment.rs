//! Stock bodies for low-voltage equipment. Their catalogue types and electrical terminals can be configured in a project.

use super::systems::System;
use crate::language::Language;
use bimcraft_i18n::msg;
use serde_json::{Value, json};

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
        System::Sps | System::Sks => &[],
        System::SoueLight => &["Fire Alarm Panel", "Exit Sign"],
        System::SoueSound => &["Fire Alarm Panel", "Sounder"],
        System::SoueVoice => &[AMPLIFIER, "Ceiling Speaker"],
        System::Sot => &[RECORDER, "Camera"],
        System::Skud => &[ACCESS_CONTROLLER, READER, LOCK, EXIT_BUTTON],
        System::Ots => &[INTRUSION_PANEL, CONTACT, "Motion Detector", "Sounder"],
        System::Mgn => &[DISPATCH, CALL_STATION],
    }
}

/// A stock family that is added on demand. Its dimensions and mounting height describe a generic body.
pub fn definition(language: Language, name: &str) -> Option<Value> {
    let (role, width, depth, height, elevation) = match name {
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
        "name":language.word(name), "category":role,
        "parameters":[{"name":w,"value":width},{"name":d,"value":depth},{"name":h,"value":height},{"name":mounting,"value":elevation}],
        "types":{(language.word("Default")):{}},
        "forms":[{"profile":[[left,front],[half,front],[half,0],[left,0]],
            "from":format!("{mounting} - {h} / 2"),"to":format!("{mounting} + {h} / 2")}]
    }))
}
