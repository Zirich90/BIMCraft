use bimcraft_plugin_sdk::{Value, execute};
use serde_json::json;
fn run(p: &Value) -> Result<Value, String> {
    let views = p["views"].as_array().ok_or("Укажите список видов")?;
    let show = p["show"].as_bool().ok_or("Укажите show")?;
    if views.is_empty() {
        execute("graphics", &json!({"detector_coverage":show}))?;
    }
    for id in views {
        execute("graphics", &json!({"view":id,"detector_coverage":show}))?;
    }
    Ok(json!({"report":format!("Обновлено видов: {}",views.len().max(1))}))
}
bimcraft_plugin_sdk::export! {"run"=>run}
