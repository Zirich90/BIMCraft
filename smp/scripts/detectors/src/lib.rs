use bimcraft_plugin_sdk::{Value, execute};
use serde_json::json;
use std::collections::BTreeSet;

fn run(p: &Value) -> Result<Value, String> {
    let rooms = p["rooms"].as_array().filter(|a| !a.is_empty()).ok_or("Выберите помещения на плане")?;
    let apply = p["apply"].as_bool().ok_or("Укажите apply")?;
    let mut report = Vec::new();
    let mut seen = BTreeSet::new();
    for room in rooms.iter().filter(|r| seen.insert(r.to_string())) {
        let mut query = p.clone();
        let obj = query.as_object_mut().ok_or("Ожидаются параметры")?;
        obj.remove("rooms");
        obj.remove("apply");
        obj.insert("room".into(), room.clone());
        query["preview"] = json!(true);
        let preview = execute("resat", &query)?;
        let existing = preview["ids"].as_array().ok_or("Не получены приборы")?.len();
        let needed = preview["targets"].as_array().ok_or("Не получены позиции")?.len();
        if apply && existing == 0 {
            query.as_object_mut().ok_or("Ожидаются параметры")?.remove("preview");
            execute("detectors", &query)?;
        }
        report.push(format!(
            "Помещение {room} · позиций {needed} · было приборов {existing} · добавлено {}",
            if apply && existing == 0 { needed } else { 0 }
        ));
    }
    Ok(json!({"report":report.join("\n")}))
}
bimcraft_plugin_sdk::export! {"run"=>run}
