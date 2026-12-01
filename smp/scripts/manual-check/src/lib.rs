use bimcraft_plugin_sdk::{Value, execute_as};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Device {
    id: u64,
    level: String,
    at: [f64; 2],
    mount_height_mm: f64,
}
#[derive(Deserialize)]
struct Page {
    elements: Vec<Device>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Path {
    from: u64,
    to: u64,
    via: Vec<[f64; 2]>,
}
fn run(p: &Value) -> Result<Value, String> {
    let devices = p["devices"].as_array().filter(|r| !r.is_empty()).ok_or("Выберите ИПР")?;
    let lo = p["height_min_mm"].as_f64().ok_or("Укажите минимальную высоту")?;
    let hi = p["height_max_mm"].as_f64().ok_or("Укажите максимальную высоту")?;
    let max = p["max_path_mm"].as_f64().ok_or("Укажите предельный путь")?;
    if lo < 0.0 || hi < lo || max <= 0.0 {
        return Err("Проверьте пределы высоты и пути".into());
    }
    let page: Page = execute_as(
        "elements",
        &json!({"category":"component","ids":devices,"fields":["id","level","at","mount_height_mm"],"limit":devices.len()}),
    )?;
    if page.elements.len() != devices.len() {
        return Err("Проверьте список выбранных приборов".into());
    }
    let map: BTreeMap<_, _> = page.elements.iter().map(|d| (d.id, d)).collect();
    let mut text = Vec::new();
    for d in &page.elements {
        text.push(format!(
            "{} · {:.0} мм · {}",
            d.id,
            d.mount_height_mm,
            if (lo..=hi).contains(&d.mount_height_mm) { "в пределах" } else { "проверьте высоту" }
        ));
    }
    let paths: Vec<Path> = serde_json::from_value(p["paths"].clone()).map_err(|e| e.to_string())?;
    if paths.is_empty() {
        text.push("Пути между ИПР не заданы".into());
    }
    for path in paths {
        let a = map.get(&path.from).ok_or("Начало пути отсутствует в выборе")?;
        let b = map.get(&path.to).ok_or("Конец пути отсутствует в выборе")?;
        if a.id == b.id || a.level != b.level {
            return Err("Укажите два разных ИПР на одном уровне".into());
        }
        let mut prev = a.at;
        let mut length = 0.0;
        for xy in path.via.into_iter().chain([b.at]) {
            length += (xy[0] - prev[0]).hypot(xy[1] - prev[1]);
            prev = xy;
        }
        text.push(format!(
            "{} → {} · заданный путь {:.3} м · {}",
            a.id,
            b.id,
            length / 1000.0,
            if length > max { "превышение" } else { "в пределах" }
        ));
    }
    Ok(json!({"report":text.join("\n")}))
}
bimcraft_plugin_sdk::export! {"run"=>run}
