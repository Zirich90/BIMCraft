use bimcraft_plugin_sdk::{Value, execute, execute_as};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeSet;

// Model geometry is stored to a micron. Reversed and repeated axes identify the same wall.
fn axis_key(a: [f64; 2], b: [f64; 2]) -> [[i64; 2]; 2] {
    let mut key = [a, b].map(|p| p.map(|x| (x * 1000.0).round() as i64));
    key.sort();
    key
}
#[derive(Deserialize)]
struct Wall {
    start: [f64; 2],
    end: [f64; 2],
    #[serde(default)]
    arc: f64,
}
#[derive(Deserialize)]
struct Page {
    count: usize,
    elements: Vec<Wall>,
}
#[derive(Deserialize)]
struct Axes {
    level: String,
    axes: Vec<[[f64; 2]; 2]>,
    skipped: usize,
}

fn run(p: &Value) -> Result<Value, String> {
    let imports = p["imports"].as_array().filter(|a| a.len() == 1).ok_or("Выберите одну CAD-подложку")?;
    let layer = p["layer"].as_str().filter(|s| !s.is_empty()).ok_or("Укажите слой осей стен")?;
    let height = p["height_mm"].as_f64().filter(|x| *x > 0.0).ok_or("Укажите положительную высоту стен")?;
    let axes: Axes = execute_as("cad_axes", &json!({"id":imports[0],"layer":layer}))?;
    let mut existing = BTreeSet::new();
    let mut offset = 0;
    loop {
        let page: Page = execute_as(
            "elements",
            &json!({"category":"wall","level":axes.level,"fields":["start","end","arc"],"offset":offset,"limit":128}),
        )?;
        for w in &page.elements {
            if w.arc == 0.0 {
                existing.insert(axis_key(w.start, w.end));
            }
        }
        offset += page.elements.len();
        if page.elements.is_empty() || offset >= page.count {
            break;
        }
    }
    let mut new = 0;
    let mut ids = Vec::new();
    for [a, b] in axes.axes {
        let key = axis_key(a, b);
        if key[0] != key[1] && existing.insert(key) {
            new += 1;
            if p["apply"] == true {
                let mut req = json!({"level":axes.level,"points":[a,b],"height":height});
                if let Some(ty) = p.get("type") {
                    req["type"] = ty.clone();
                }
                let result = execute("wall", &req)?;
                ids.extend(result["ids"].as_array().ok_or("Нет ID стены")?.iter().cloned());
            }
        }
    }
    Ok(
        json!({"report":format!("Слой {layer} · новых осей {new} · создано стен {} · пропущено объектов другого типа {}",ids.len(),axes.skipped),"ids":ids}),
    )
}
bimcraft_plugin_sdk::export! {"run"=>run}
