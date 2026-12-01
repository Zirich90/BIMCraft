use bimcraft_plugin_sdk::{Value, execute_as};
use serde_json::json;

fn run(params: &Value) -> Result<Value, String> {
    let path = params["path"].as_str().filter(|p| !p.trim().is_empty()).ok_or("Укажите путь к PDF")?;
    #[derive(serde::Deserialize)]
    struct Summary {
        pages: usize,
    }
    let result: Summary = execute_as("electrical_line_diagram", &json!({"mode":"overview","paper":"a4","path":path}))?;
    Ok(json!({"report":format!("Структурная схема А4 · {} л.\n{path}",result.pages),"pages":result.pages}))
}
bimcraft_plugin_sdk::export! { "run" => run, }
