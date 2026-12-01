//! Manifest-defined controls. The plugin owns field labels, presets and allowed values.
use crate::lang::t;
use egui::{ComboBox, DragValue, Ui};
use serde_json::Value;

pub(super) struct Form {
    pub values: Value,
    pub schema: Value,
    pub picking: bool,
    pub raw: bool,
    preset: usize,
}

impl Form {
    pub fn new(values: Value, schema: &Value) -> Self {
        Self { values, schema: schema.clone(), picking: false, raw: false, preset: 0 }
    }

    pub fn draw(&mut self, ui: &mut Ui) {
        let selection = self.schema["x-bimcraft-selection"].as_str();
        if let Some(names) = self.schema["x-bimcraft-presets"].as_array() {
            let previous = self.preset;
            ComboBox::from_id_salt("preset").selected_text(names.get(previous).and_then(Value::as_str).unwrap_or_default()).show_ui(
                ui,
                |ui| {
                    for (i, name) in names.iter().enumerate() {
                        if let Some(title) = name.as_str() {
                            ui.selectable_value(&mut self.preset, i, title);
                        }
                    }
                },
            );
            if previous != self.preset
                && let Some(next) = self.schema["examples"].get(self.preset).and_then(Value::as_object)
            {
                let mut next = next.clone();
                next.remove("apply");
                if let Some(key) = selection {
                    next.insert(key.into(), self.values[key].clone());
                }
                self.values = Value::Object(next);
            }
        }
        if let Some(values) = self.values.as_object_mut() {
            for (key, value) in values {
                let schema = &self.schema["properties"][key];
                let title = schema["title"].as_str().unwrap_or(key);
                ui.push_id(key, |ui| {
                    if Some(key.as_str()) == selection {
                        let count = value.as_array().map_or(0, Vec::len);
                        if ui.button(format!("{title} ({count})")).clicked() {
                            self.picking = true;
                        }
                    } else {
                        field(ui, title, value, schema);
                    }
                });
            }
        }
    }
}

fn field(ui: &mut Ui, title: &str, value: &mut Value, schema: &Value) {
    if let Some(options) = schema["enum"].as_array() {
        let name = |i: usize| {
            schema["x-labels"].get(i).and_then(Value::as_str).or_else(|| options.get(i).and_then(Value::as_str)).unwrap_or_default()
        };
        ui.horizontal(|ui| {
            ui.label(title);
            let current = options.iter().position(|v| v == value).map(name).unwrap_or_default();
            ComboBox::from_id_salt("value").selected_text(current).show_ui(ui, |ui| {
                for (i, v) in options.iter().enumerate() {
                    ui.selectable_value(value, v.clone(), name(i));
                }
            });
        });
        return;
    }
    if schema["x-optional"] == true {
        let mut present = !value.is_null();
        if ui.checkbox(&mut present, title).changed() {
            *value = if present { schema["default"].clone() } else { Value::Null };
        }
        if !present {
            return;
        }
    }
    match value {
        Value::Object(fields) => {
            ui.group(|ui| {
                if !title.is_empty() {
                    ui.strong(title);
                }
                for (key, v) in fields {
                    let prop = &schema["properties"][key];
                    ui.push_id(key, |ui| field(ui, prop["title"].as_str().unwrap_or(key), v, prop));
                }
            });
        }
        Value::Array(items) => {
            ui.label(title);
            let mut remove = None;
            for (i, v) in items.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
                    field(ui, "", v, &schema["items"]);
                    if ui.small_button(t("Remove")).clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                items.remove(i);
            }
            if let Some(default) = schema["items"].get("default")
                && ui.small_button(t("Add")).clicked()
            {
                items.push(default.clone());
            }
        }
        Value::Bool(b) => {
            ui.checkbox(b, title);
        }
        Value::String(s) => {
            ui.horizontal(|ui| {
                ui.label(title);
                ui.text_edit_singleline(s);
            });
        }
        Value::Number(n) => {
            ui.horizontal(|ui| {
                ui.label(title);
                let suffix = schema["x-unit"].as_str().unwrap_or("");
                if schema["type"] == "integer" {
                    let mut i = n.as_i64().unwrap_or_default();
                    let lo = schema["minimum"].as_i64().unwrap_or(i64::MIN);
                    let hi = schema["maximum"].as_i64().unwrap_or(i64::MAX).max(lo);
                    if ui.add(DragValue::new(&mut i).range(lo..=hi).suffix(suffix)).changed() {
                        *n = i.into();
                    }
                } else {
                    let mut f = n.as_f64().unwrap_or_default();
                    if ui.add(DragValue::new(&mut f).speed(0.25).suffix(suffix)).changed()
                        && let Some(next) = serde_json::Number::from_f64(f)
                    {
                        *n = next;
                    }
                }
            });
        }
        Value::Null => {
            ui.label(title);
        }
    }
}
