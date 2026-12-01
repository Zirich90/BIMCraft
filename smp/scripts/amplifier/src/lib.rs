use bimcraft_plugin_sdk::Value;

fn run(params: &Value) -> Result<Value, String> {
    let mut result = bimcraft_design_calculations::amplifier(params)?;
    result["report"] = serde_json::to_string_pretty(&result).map_err(|err| err.to_string())?.into();
    Ok(result)
}
bimcraft_plugin_sdk::export! { "run" => run, }
