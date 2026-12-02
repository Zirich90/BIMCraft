use bimcraft_plugin_sdk::{Value, execute};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    openings: Vec<Value>,
    devices: Vec<Device>,
    jamb_clearance_mm: f64,
    apply: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Device {
    family: String,
    system: String,
    face: String,
    position: String,
    height_mm: f64,
    range_mm: Option<f64>,
    fov_degrees: Option<f64>,
}
fn run(p: &Value) -> Result<Value, String> {
    let input: Input = serde_json::from_value(p.clone()).map_err(|e| e.to_string())?;
    if input.openings.is_empty() || input.devices.is_empty() {
        return Err("Выберите проёмы и укажите состав оборудования".into());
    }
    if input.jamb_clearance_mm < 0.0 {
        return Err("Отступ от косяка должен быть положительным".into());
    }
    let mut roles = BTreeSet::new();
    for d in &input.devices {
        if d.face == "choose" {
            return Err("Укажите сторону охраняемого помещения относительно открывания двери".into());
        }
        if !matches!(d.face.as_str(), "interior" | "exterior" | "swing" | "opposite")
            || !matches!(d.position.as_str(), "handle" | "head")
            || d.range_mm.is_some() != d.fov_degrees.is_some()
            || d.range_mm.is_some_and(|r| r <= 0.0)
            || d.fov_degrees.is_some_and(|f| f <= 0.0 || f > 360.0)
            || d.height_mm < 0.0
            || !roles.insert((&d.family, &d.face))
        {
            return Err("Проверьте сторону, положение, высоту и повторяющиеся приборы".into());
        }
    }
    let names: BTreeSet<_> = input.devices.iter().map(|d| &d.family).collect();
    let ctx = execute("opening_context", &json!({"ids":input.openings,"families":names}))?;
    let mut loaded = BTreeSet::new();
    let mut report = Vec::new();
    let mut ids = Vec::new();
    for o in ctx["openings"].as_array().ok_or("Нет проёмов")? {
        for d in &input.devices {
            let family = &ctx["families"][&d.family];
            let name = family["name"].as_str().ok_or("Семейство не найдено")?;
            let face = match d.face.as_str() {
                "swing" | "opposite" => {
                    if (o["flip_facing"] == true) == (d.face == "swing") {
                        "interior"
                    } else {
                        "exterior"
                    }
                }
                side => side,
            };
            let contact = d.family == "Magnetic Door Contact";
            let mut matches = o["installed"]
                .as_array()
                .ok_or("Нет списка приборов")?
                .iter()
                .filter(|v| v["family"] == name && (contact || v["face"] == face));
            let existing = matches.next();
            if contact && matches.next().is_some() {
                return Err(format!("Проём {}: найдено несколько СМК, проверьте их на плане", o["id"]));
            }
            if input.apply && loaded.insert(name) {
                if !family["definition"].is_null() {
                    execute("family", &family["definition"])?;
                }
                if contact {
                    let current = execute("family", &json!({"name":name}))?;
                    if current["family"]["symbols"].as_array().is_none_or(Vec::is_empty) {
                        let mut lines = Vec::new();
                        for y in [0, 45] {
                            let corners = [[-95, y], [95, y], [95, y + 25], [-95, y + 25], [-95, y]];
                            lines.extend(corners.windows(2).map(|line| json!({"line":line})));
                        }
                        execute("family", &json!({"name":name,"symbols":lines}))?;
                    }
                }
            }
            let f = &o["faces"][face];
            let vec2 = |key: &str| -> Result<[f64; 2], String> { serde_json::from_value(f[key].clone()).map_err(|e| e.to_string()) };
            let [x, y] = vec2("centre")?;
            let [dx, dy] = vec2("along")?;
            let [nx, ny] = vec2("normal")?;
            let head = d.position == "head";
            let shift = if head {
                0.0
            } else {
                let hand = if o["flip_hand"] == true { -1.0 } else { 1.0 };
                hand * (o["width"].as_f64().ok_or("Нет ширины проёма")? / 2.0 + input.jamb_clearance_mm)
            };
            let at = [x + dx * shift, y + dy * shift];
            let height =
                if head { o["top"].as_f64().ok_or("Нет отметки перемычки")? + d.height_mm } else { d.height_mm };
            report.push(format!("{} · {name} · {} · {:.0} мм", o["id"], face, height));
            let offset = height - family["mount_height"].as_f64().ok_or("Нет высоты семейства")?;
            let angle = ny.atan2(nx).to_degrees() + 90.0;
            if let Some(existing) = existing {
                let mut systems = existing["systems"].as_array().cloned().ok_or("Нет данных о системах прибора")?;
                let mut patch = json!({"id":existing["id"]});
                if !systems.iter().any(|s| *s == d.system) {
                    systems.push(json!(d.system));
                    patch["systems"] = json!(systems);
                }
                if contact && existing["face"] != face {
                    patch["at"] = json!(at);
                    patch["angle"] = json!(angle);
                    patch["offset"] = json!(offset);
                    patch["mount"] = json!({"host":o["host"],"face":face});
                }
                if input.apply && patch.as_object().is_some_and(|p| p.len() > 1) {
                    execute("modify", &patch)?;
                }
                continue;
            }
            if input.apply {
                let mut params = serde_json::Map::new();
                if let (Some(range), Some(angle)) = (d.range_mm, d.fov_degrees) {
                    params.insert(ctx["range_parameter"].as_str().ok_or("Нет параметра дальности")?.into(), json!(range));
                    params.insert(ctx["angle_parameter"].as_str().ok_or("Нет параметра угла")?.into(), json!(angle));
                }
                let result = execute(
                    "component",
                    &json!({"family":name,"params":params,"level":o["level"],"at":at,"angle":angle,
                  "offset":offset,
                  "mount":{"host":o["host"],"face":face},"provision":{"placement":"placed","quantity":1,"system":d.system,"host":o["guid"]}}),
                )?;
                execute("modify", &json!({"id":result["id"],"systems":[d.system]}))?;
                ids.push(result["id"].clone());
            }
        }
    }
    Ok(json!({"ids":ids,"report":report.join("\n")}))
}
bimcraft_plugin_sdk::export! {"access"=>run,"alarm"=>run,"security"=>run,"cameras"=>run,"manual"=>run}
