//! Original plan geometry in family-local millimetres. Existing symbols take precedence.
use super::{DEVICES, Device};
use bimcraft_core::model::Model;
use serde_json::{Value, json};

pub(super) fn starter(m: &Model, name: &str) -> Option<&'static Device> {
    DEVICES.iter().copied().flatten().find(|d| d.family == name || m.language.word(d.family) == name)
}

pub(super) fn missing_symbol(m: &Model, name: &str) -> Option<Value> {
    if !m.families.get(name)?.symbols.is_empty() {
        return None;
    }
    let mut marks = match starter(m, name)?.family {
        "Outlet" => json!([
            {"arc":{"centre":[0,0],"radius":150,"from":0,"to":180}},
            {"line":[[-150,0],[150,0]]},{"line":[[0,150],[0,280]]}
        ]),
        "Rack" => json!([
            {"line":[[-260,-180],[260,-180],[260,180],[-260,180],[-260,-180]]},
            {"line":[[-220,-130],[220,-130]]},{"line":[[-220,-70],[220,-70]]}
        ]),
        "Distribution Board" => json!([
            {"line":[[-210,-150],[210,-150],[210,150],[-210,150],[-210,-150]]},
            {"line":[[-210,-150],[210,150]]}
        ]),
        "Camera" => json!([
            {"line":[[-185,80],[185,80],[185,-175],[-185,-175],[-185,80]]},
            {"line":[[-75,-175],[-150,-335],[150,-335],[75,-175]]},
            {"line":[[-115,-38],[-35,-38]]}
        ]),
        "Smoke Detector" => json!([
            {"arc":{"centre":[0,0],"radius":180,"from":0,"to":180}},
            {"arc":{"centre":[0,0],"radius":180,"from":180,"to":360}},
            {"line":[[-95,65],[95,65],[-95,-65],[95,-65]]}
        ]),
        "Card Reader" => json!([
            {"line":[[-145,-195],[145,-195],[145,195],[-145,195],[-145,-195]]},
            {"line":[[-145,95],[145,95]]},
            {"line":[[-80,-55],[80,-55]]},
            {"line":[[-80,-120],[10,-120]]}
        ]),
        "Fire Alarm Panel" => json!([
            {"line":[[-240,-155],[240,-155],[240,155],[-240,155],[-240,-155]]},
            {"line":[[-240,-155],[240,155]]},
            {"line":[[-240,155],[240,-155]]}
        ]),
        _ => return None,
    };
    for mark in marks.as_array_mut()? {
        mark["visibility"] = json!({"coarse":true,"medium":true,"fine":true});
    }
    Some(json!({"name":name,"symbols":marks}))
}
