use bimcraft_plugin_sdk::{Value, execute};
use serde_json::json;
use std::collections::BTreeMap;

fn run(_: &Value) -> Result<Value, String> {
    let journal = execute("cable_journal", &json!({"mode":"line","scope":"project"}))?;
    let mut systems = BTreeMap::<&str, Vec<String>>::new();
    let mut marks = BTreeMap::new();
    smp_model::elements("electricalline", |line| {
        if let Some(mark) = &line.mark_prefix {
            marks.insert(line.id, mark.clone());
        }
        Ok(())
    })?;
    for row in journal["rows"].as_array().ok_or("В журнале отсутствуют строки")? {
        let id = row["line"].as_u64().ok_or("Отсутствует ID линии")?;
        let mark = marks.get(&id).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("ID {id}"));
        let meters = row["length"].as_f64().ok_or("Отсутствует длина линии")? / 1000.0;
        systems.entry(row["system"].as_str().ok_or("Отсутствует система")?).or_default().push(format!("{mark}   {meters:.3} м"));
    }
    let mut text = Vec::new();
    for (system, lines) in systems {
        text.push(system.to_string());
        text.extend(lines);
    }
    if text.is_empty() {
        text.push("В проекте нет кабельных линий".into());
    }
    Ok(json!({"report":text.join("\n")}))
}
bimcraft_plugin_sdk::export! { "run" => run, }
