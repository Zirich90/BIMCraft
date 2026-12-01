use bimcraft_plugin_sdk::{Value, execute_as};
use serde_json::json;

fn run(params: &Value) -> Result<Value, String> {
    let path = params["path"].as_str().filter(|p| !p.trim().is_empty()).ok_or("Укажите путь к PDF")?;
    #[derive(serde::Deserialize)]
    struct Summary {
        pages: usize,
    }
    let mut query = json!({"mode":"overview","path":path});
    match params["paper"].as_str().unwrap_or("a4") {
        "project" => {}
        paper => query["paper"] = paper.into(),
    }
    let result: Summary = execute_as("electrical_line_diagram", &query)?;
    Ok(json!({"report":format!("Структурная схема · {} л.\n{path}",result.pages),"pages":result.pages}))
}

fn layout(params: &Value) -> Result<Value, String> {
    let paper = params["paper"].as_str().filter(|s| matches!(*s, "a3" | "a4")).ok_or("Выберите А3 или А4")?;
    let count = params["groups_per_block"].as_u64().filter(|n| (1..=7).contains(n)).ok_or("Выберите от 1 до 7 типов приборов")?;
    let inline = params["inline_terminal"].as_bool().ok_or("Укажите размещение конечного прибора")?;
    if params["apply"] == true {
        let settings = json!({"paper":paper,"overview":{"groups_per_block":count,"inline_terminal":inline}});
        let _: Value = execute_as("low_voltage_graphics", &settings)?;
    }
    Ok(json!({"report":format!("{} · до {count} типов приборов в блоке · {}",paper.to_uppercase(),
        if params["inline_terminal"] == true { "конечный прибор в продолжении линии" } else { "конечный прибор в колонке оборудования" })}))
}

bimcraft_plugin_sdk::export! { "run" => run, "layout" => layout, }
