use bimcraft_plugin_sdk::{Value, execute, execute_as, host_info};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Item {
    elements: Vec<u64>,
    name: String,
    unit: String,
    quantity: f64,
    length_mm: Option<f64>,
}
#[derive(Deserialize)]
struct Specification {
    items: Vec<Item>,
}
fn run(p: &Value) -> Result<Value, String> {
    let template = p["template"].as_str().filter(|v| !v.trim().is_empty()).ok_or("Укажите исходный шаблон ODT")?;
    let mut fields = p["fields"].as_object().cloned().ok_or("Укажите значения полей шаблона")?;
    let mut add = |key: &str, text: String| -> Result<(), String> {
        if let Some(name) = p[key].as_str().filter(|v| !v.is_empty())
            && fields.insert(name.to_owned(), text.into()).is_some()
        {
            return Err(format!("Два источника для поля {name}"));
        }
        Ok(())
    };
    if p["project_variable"].as_str().is_some_and(|v| !v.is_empty()) {
        add("project_variable", host_info()?["project"].as_str().ok_or("Нет имени проекта")?.to_string())?;
    }
    if ["equipment_variable", "cable_variable", "carrier_variable"].iter().any(|k| p[k].as_str().is_some_and(|v| !v.is_empty())) {
        let spec: Specification = execute_as("electrical_specification", &json!({}))?;
        let mut equipment = Vec::new();
        let mut cables = Vec::new();
        let mut carriers = Vec::new();
        let ids: Vec<_> = spec.items.iter().filter(|item| item.length_mm.is_some()).filter_map(|item| item.elements.first()).collect();
        let mut carrier_ids = std::collections::BTreeSet::new();
        if !ids.is_empty() {
            let hits = execute("elements", &json!({"category":"cablecarrier","ids":ids,"fields":["id"],"limit":ids.len()}))?;
            for item in hits["elements"].as_array().ok_or("Нет данных КНС")? {
                carrier_ids.insert(item["id"].as_u64().ok_or("Нет ID КНС")?);
            }
        }
        for item in spec.items {
            if let Some(mm) = item.length_mm {
                let target = if item.elements.first().is_some_and(|id| carrier_ids.contains(id)) { &mut carriers } else { &mut cables };
                target.push(format!("{} — {:.3} м", item.name, mm / 1000.0));
            } else {
                equipment.push(format!("{} — {} {}", item.name, item.quantity, if item.unit == "pcs" { "шт." } else { &item.unit }));
            }
        }
        add("equipment_variable", equipment.join("; "))?;
        add("cable_variable", cables.join("; "))?;
        add("carrier_variable", carriers.join("; "))?;
    }
    let mut request = json!({"template":template,"fields":fields});
    if let Some(path) = p.get("path") {
        request["path"] = path.clone();
    }
    let reply = execute("odt_template", &request)?;
    Ok(json!({"report":format!("Текстовая часть сохранена\n{}",reply["path"].as_str().ok_or("Нет пути к ODT")?),"path":reply["path"]}))
}
fn spec(p: &Value) -> Result<Value, String> {
    #[derive(Deserialize)]
    struct Status {
        ready: bool,
        diagnostics: Vec<String>,
    }
    let path = p["path"].as_str().filter(|p| p.to_lowercase().ends_with(".xlsx")).ok_or("Укажите путь к XLSX")?;
    let status: Status = execute_as("electrical_specification", &json!({"path":path}))?;
    Ok(json!({"report":format!("{path}\n{}",status.diagnostics.join("\n")),"ready":status.ready}))
}

fn journal(p: &Value) -> Result<Value, String> {
    let path = p["path"].as_str().ok_or("Укажите путь к XLSX")?;
    let mut marks = std::collections::BTreeMap::new();
    smp_model::elements("electricalline", |line| {
        if let Some(mark) = &line.mark_prefix {
            marks.insert(line.id, mark.clone());
        }
        Ok(())
    })?;
    let journal = execute("cable_journal", &json!({"scope":"project","mode":"segments"}))?;
    let mut rows = Vec::new();
    for row in journal["rows"].as_array().ok_or("Нет строк журнала")? {
        let id = row["line"].as_u64().ok_or("Отсутствует ID линии")?;
        let mark = marks.get(&id).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("ID {id}"));
        rows.push(json!([mark, row["system"], row["id"], row["length"].as_f64().ok_or("Нет длины кабеля")? / 1000.0]));
    }
    execute(
        "table_xlsx",
        &json!({"path":path,"headings":["Линия","Система","Участок","Длина, м"],"rows":rows,"sheet":"Кабельный журнал"}),
    )?;
    Ok(json!({"report":format!("{path} · участков {}",rows.len())}))
}
bimcraft_plugin_sdk::export! {"run"=>run,"journal"=>journal,"spec"=>spec}
