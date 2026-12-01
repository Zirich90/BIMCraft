use bimcraft_plugin_sdk::Value;
use serde_json::json;
use std::collections::BTreeMap;

fn run(_: &Value) -> Result<Value, String> {
    let mut ids = BTreeMap::new();
    smp_model::elements("cablecarrier", |carrier| {
        ids.insert(carrier.guid.clone(), carrier.id);
        Ok(())
    })?;
    let mut carriers = BTreeMap::<u64, Vec<String>>::new();
    smp_model::elements("wire", |wire| {
        if let Some(guid) = wire.carrier.as_deref() {
            let carrier = ids.get(guid).ok_or("Привязанная КНС отсутствует")?;
            let system = wire.system.as_deref().unwrap_or("Без системы");
            let meters = wire.length.ok_or("Не определена длина")? / 1000.0;
            carriers.entry(*carrier).or_default().push(format!("{system} · участок {} · {meters:.3} м", wire.id));
        }
        Ok(())
    })?;
    let mut text = Vec::new();
    for (carrier, paths) in carriers.into_iter().filter(|(_, paths)| paths.len() > 1) {
        text.push(format!("КНС {carrier}"));
        text.extend(paths);
    }
    if text.is_empty() {
        text.push("КНС с несколькими участками кабеля не найдены".into());
    }
    Ok(json!({"report":text.join("\n")}))
}
bimcraft_plugin_sdk::export! { "run" => run, }
