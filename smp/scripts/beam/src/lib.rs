use bimcraft_plugin_sdk::{Value, execute, execute_as};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct End {
    family: String,
    at: [f64; 2],
    offset_mm: f64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    level: Value,
    transmitter: End,
    receiver: End,
    min_span_mm: f64,
    max_span_mm: f64,
    apply: bool,
}
#[derive(Deserialize)]
struct Existing {
    id: u64,
    family: String,
    at: Option<[f64; 2]>,
    #[serde(default)]
    offset: f64,
}
#[derive(Deserialize)]
struct Page {
    count: usize,
    elements: Vec<Existing>,
}
fn run(p: &Value) -> Result<Value, String> {
    let input: Input =
        serde_json::from_value(p.clone()).map_err(|e| format!("Проверьте уровень, семейства, координаты и паспортные пределы: {e}"))?;
    let ends = [input.transmitter, input.receiver];
    if input.level.is_null()
        || ends.iter().any(|e| e.family.trim().is_empty())
        || input.min_span_mm < 0.0
        || input.max_span_mm <= input.min_span_mm
    {
        return Err("Нужны уровень, два семейства и диапазон дальности ИПДЛ".into());
    }
    let dx = ends[1].at[0] - ends[0].at[0];
    let dy = ends[1].at[1] - ends[0].at[1];
    if dx == 0.0 && dy == 0.0 {
        return Err("Укажите две различные позиции ИПДЛ".into());
    }
    let span = dx.hypot(dy).hypot(ends[1].offset_mm - ends[0].offset_mm);
    if !(input.min_span_mm..=input.max_span_mm).contains(&span) {
        return Err(format!("Пролёт {span:.0} мм вне заданного диапазона"));
    }
    let mut matched = [None; 2];
    let mut offset = 0;
    loop {
        let page: Page = execute_as(
            "elements",
            &json!({"category":"component","level":input.level,"fields":["id","family","at","offset"],"limit":64,"offset":offset}),
        )?;
        for old in &page.elements {
            for (i, e) in ends.iter().enumerate() {
                if old.family == e.family
                    && old.at.is_some_and(|at| (at[0] - e.at[0]).hypot(at[1] - e.at[1]) < 0.001)
                    && (old.offset - e.offset_mm).abs() < 0.001
                {
                    matched[i] = Some(old.id);
                }
            }
        }
        offset += page.elements.len();
        if page.elements.is_empty() || offset >= page.count {
            break;
        }
    }
    let mut ids = Vec::new();
    for (i, end) in ends.iter().enumerate() {
        if let Some(id) = matched[i] {
            ids.push(json!(id));
            continue;
        }
        if input.apply {
            let angle = dy.atan2(dx).to_degrees() + 90.0 + 180.0 * i as f64;
            let made =
                execute("component", &json!({"family":end.family,"level":input.level,"at":end.at,"offset":end.offset_mm,"angle":angle}))?;
            execute("modify", &json!({"id":made["id"],"systems":["sps"]}))?;
            ids.push(made["id"].clone());
        }
    }
    Ok(
        json!({"report":format!("Пролёт между точками установки {:.3} м · проверена паспортная дальность",span/1000.0),"span_mm":span,"ids":ids}),
    )
}
bimcraft_plugin_sdk::export! {"run"=>run}
