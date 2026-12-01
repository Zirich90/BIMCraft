use bimcraft_plugin_sdk::{Value, execute, execute_as};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeSet;

fn list<'a>(p: &'a Value, key: &str) -> Result<&'a Vec<Value>, String> {
    p[key].as_array().filter(|r| !r.is_empty()).ok_or_else(|| format!("Выберите элементы для {key}"))
}

fn connect(p: &Value) -> Result<Value, String> {
    let ids = list(p, "devices")?;
    let source = p.get("source").filter(|v| !v.is_null()).ok_or("Укажите головной прибор")?;
    let mut refs = vec![source.clone()];
    refs.extend(ids.iter().filter(|id| *id != source).cloned());
    let names = execute("ids_of", &json!({"ids":refs}))?;
    let info = names["elements"].as_array().ok_or("Нет данных об оборудовании")?;
    if info.len() < 2 || info.iter().any(|e| e["category"] != "component") {
        return Err("Нужны головной прибор и хотя бы один подключаемый прибор".into());
    }
    let guids: Vec<_> = info.iter().map(|e| e["guid"].clone()).collect();
    let devices = &guids[1..];
    #[derive(Deserialize)]
    struct Line {
        id: u64,
        source: String,
        #[serde(default)]
        devices: Vec<String>,
        system: String,
    }
    #[derive(Deserialize)]
    struct Page {
        count: usize,
        elements: Vec<Line>,
    }
    let system = p["system"].as_str().filter(|s| !s.trim().is_empty()).ok_or("Укажите систему")?;
    let mut offset = 0;
    loop {
        let page: Page = execute_as("elements", &json!({"category":"electricalline","limit":64,"offset":offset}))?;
        for line in &page.elements {
            if line.system == system
                && guids[0] == line.source
                && line.devices.iter().map(String::as_str).eq(devices.iter().filter_map(Value::as_str))
            {
                return Ok(json!({"id":line.id,"report":format!("Линия {} уже соединяет выбранные приборы",line.id)}));
            }
        }
        offset += page.elements.len();
        if page.elements.is_empty() || offset >= page.count {
            break;
        }
    }
    if p["apply"] != true {
        return Ok(
            json!({"report":format!("Система {system} · источник {source} · приборов {}. Порядок соответствует списку.",devices.len())}),
        );
    }
    let result = execute(
        "electrical_line",
        &json!({"source":guids[0],"devices":devices,"system":system,"profile":p["profile"],"mark_prefix":p["mark_prefix"]}),
    )?;
    Ok(json!({"id":result["id"],"report":format!("Создана линия {}, приборов {}",result["id"],devices.len())}))
}

fn marks(p: &Value) -> Result<Value, String> {
    let lines = list(p, "lines")?;
    let prefix = p["mark_prefix"].as_str().filter(|v| !v.is_empty()).ok_or("Укажите префикс маркировки")?;
    if lines.len() > 1 && !prefix.contains("{line}") {
        return Err("Для разных линий включите {line} в префикс".into());
    }
    let mut report = Vec::new();
    for id in lines {
        let mark = prefix.replace("{line}", &id.to_string());
        if p["apply"] == true {
            let result = execute("electrical_line_renumber", &json!({"id":id,"mark_prefix":mark}))?;
            let labels =
                result["marks"].as_array().ok_or("Нет списка марок")?.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
            report.push(format!("{id} · {labels}"));
        } else {
            report.push(format!("{id} · префикс {mark}"));
        }
    }
    Ok(json!({"report":report.join("\n")}))
}
fn load(p: &Value) -> Result<Value, String> {
    let mut report = Vec::new();
    for id in list(p, "lines")? {
        let line = execute("electrical_line_inspect", &json!({"id":id}))?;
        let mut refs = line["devices"].as_array().cloned().ok_or("Нет списка приборов")?;
        for branch in line["branches"].as_array().ok_or("Нет связей ответвлений")? {
            refs.extend(branch["devices"].as_array().ok_or("Нет приборов в ответвлении")?.iter().cloned());
        }
        refs.extend(line["isolators"].as_array().ok_or("Нет списка изоляторов")?.iter().cloned());
        let names = execute("ids_of", &json!({"ids":refs}))?;
        let mut members = BTreeSet::new();
        for e in names["elements"].as_array().ok_or("Нет данных приборов")? {
            members.insert(e["guid"].to_string());
            members.insert(e["id"].to_string());
        }
        let loads: Vec<_> =
            p["loads"].as_array().ok_or("Укажите массив нагрузок")?.iter().filter(|v| members.contains(&v["id"].to_string())).collect();
        let result =
            execute("fire_line_load", &json!({"id":id,"loads":loads,"limit_ma":p["limit_ma"],"reserve_percent":p["reserve_percent"]}))?;
        report.push(format!("Линия {id}\n{}", serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?));
    }
    Ok(json!({"report":report.join("\n")}))
}
bimcraft_plugin_sdk::export! {"connect"=>connect,"marks"=>marks,"load"=>load}
