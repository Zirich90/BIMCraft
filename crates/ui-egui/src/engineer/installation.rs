use super::{BimApp, t};
use bimcraft_core::ids::Id;
use bimcraft_core::{
    engine::Session,
    low_voltage::support_catalogue::{Load, Product, mass, stock},
};
use bimcraft_i18n::msg;
use egui::{Stroke, Ui, pos2, vec2};
use serde_json::{Value, json};

#[derive(Clone)]
struct Profile {
    gap: f64,
    dir: &'static str,
    result: Option<Result<Value, String>>,
}

impl BimApp {
    pub(super) fn vertical_panel(&mut self, ui: &mut Ui, id: Id) {
        let key = egui::Id::new(("carrier-z", self.session.revision(), id));
        ui.collapsing(t(msg!("Vertical bypass")), |ui| {
            let mut draft = ui.data(|d| d.get_temp::<Profile>(key)).unwrap_or(Profile { gap: 150., dir: "auto", result: None });
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                for (dir, label) in [("auto", msg!("Automatic")), ("up", msg!("Up")), ("down", msg!("Down"))] {
                    changed |= ui.selectable_value(&mut draft.dir, dir, t(label)).changed();
                }
            });
            ui.horizontal(|ui| {
                ui.label(t(msg!("Clearance (mm)")));
                changed |= ui.add(egui::DragValue::new(&mut draft.gap).range(0.0..=100000.)).changed();
            });
            let args = json!({"ids":[id],"direction":draft.dir,"clearance":draft.gap});
            if changed || draft.result.is_none() {
                let mut trial = Session::new();
                trial.model = self.session.model.clone();
                draft.result = Some(trial.execute("carrier_vertical", &args));
                ui.data_mut(|d| d.insert_temp(key, draft.clone()));
            }
            match draft.result {
                Some(Err(err)) => {
                    ui.colored_label(ui.visuals().warn_fg_color, err);
                }
                Some(Ok(value)) => {
                    if let Ok(pts) = serde_json::from_value::<[[f64; 2]; 6]>(value["profile"].clone()) {
                        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.), egui::Sense::hover());
                        let dz = pts[2][1] - pts[0][1];
                        let path = pts.map(|[x, z]| {
                            pos2(
                                rect.left() + rect.width() * (x / pts[5][0]) as f32,
                                rect.center().y - (((z - pts[0][1]) / dz - 0.5) * dz.signum() * 38.) as f32,
                            )
                        });
                        ui.painter().line(path.to_vec(), Stroke::new(2., ui.visuals().hyperlink_color));
                        ui.label(format!("Z {:.0} → {:.0} → {:.0} mm", pts[0][1], pts[2][1], pts[5][1]));
                        ui.label(format!("ΔZ {dz:+.0} mm"));
                        if ui.button(t(msg!("Apply vertical bypass"))).clicked()
                            && let Some(reply) = self.run("carrier_vertical", args)
                        {
                            self.selection = reply["ids"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
                        }
                    }
                }
                None => {}
            }
        });
    }

    pub(super) fn load_panel(&mut self, ui: &mut Ui, id: Id, loads: &[Load], contents: &[(Id, String)]) {
        let key = egui::Id::new(("support-products", id, self.session.revision()));
        if loads.iter().any(|r| r.status == "overload") {
            ui.colored_label(ui.visuals().error_fg_color, t(msg!("Support overloaded")));
        }
        ui.collapsing(t(msg!("Support loads")), |ui| {
            ui.weak(t(msg!("Tray and cable dead load only. Check anchors and base separately.")));
            egui::ScrollArea::vertical().id_salt("forces").max_height(132.).show(ui, |ui| {
                for (i, l) in loads.iter().enumerate() {
                    let info = match l.status {
                        "missing_mass" => t(msg!("Missing mass per metre")),
                        "no_product" => t(msg!("No matching support")),
                        "overload" => t(msg!("Support overloaded")),
                        _ => l.article.as_deref().unwrap_or_default(),
                    };
                    let n = i + 1;
                    let force = l.force_kn.map(|v| format!("{:.1}", v * 1000.)).unwrap_or_else(|| "—".into());
                    let limit = l.capacity_kn.map(|v| format!("{:.1}", v * 1000.)).unwrap_or_else(|| "—".into());
                    ui.label(format!("№{n} · {force} / {limit} N · {info}"));
                }
            });
            let mut show = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
            if ui.button(t(msg!("Support catalogue"))).clicked() {
                show = true;
            }
            if show {
                let draft_key = key.with("rows");
                let mut draft = ui.data(|d| d.get_temp::<Vec<Product>>(draft_key)).unwrap_or_else(|| {
                    let items = &self.session.model.support_products;
                    if items.is_empty() { stock() } else { items.clone() }
                });
                let mut saved = false;
                egui::Window::new(t(msg!("Support catalogue")))
                    .id(key.with("editor"))
                    .open(&mut show)
                    .default_width(690.)
                    .resizable(true)
                    .show(ui.ctx(), |ui| {
                        ui.strong(t(msg!("Type mass (kg/m)")));
                        let mut seen = std::collections::BTreeSet::new();
                        let mut masses = Vec::new();
                        for target in std::iter::once(id).chain(contents.iter().map(|v| v.0)) {
                            let Some(r) = self.session.model.run_of(target) else { continue };
                            if !seen.insert((target == id, &r.type_name)) {
                                continue;
                            }
                            let field = key.with(target);
                            let mut v = ui
                                .data(|d| d.get_temp::<f64>(field))
                                .unwrap_or_else(|| mass(&self.session.model, target).unwrap_or_default());
                            ui.horizontal(|ui| {
                                ui.label(&r.type_name);
                                if ui.add(egui::DragValue::new(&mut v).speed(0.01).range(0.0..=1e6).max_decimals(6)).changed() {
                                    ui.data_mut(|d| d.insert_temp(field, v));
                                }
                            });
                            if (v > 0.).then_some(v) != mass(&self.session.model, target) {
                                masses.push(json!({"id":target,"kg_m":(v>0.).then_some(v)}));
                            }
                        }
                        ui.separator();
                        ui.label(t(msg!("Project support products")));
                        let mut remove = None;
                        egui::ScrollArea::vertical().id_salt("parts-list").max_height(300.).show(ui, |ui| {
                            egui::Grid::new("support-grid").striped(true).show(ui, |ui| {
                                for name in
                                    [msg!("Support"), msg!("Manufacturer"), msg!("Article"), msg!("Length (mm)"), msg!("Capacity (kN)")]
                                {
                                    ui.strong(t(name));
                                }
                                ui.end_row();
                                for (i, row) in draft.iter_mut().enumerate() {
                                    let types =
                                        [("console", msg!("Wall bracket")), ("rail", msg!("Crossbar")), ("clamp", msg!("Riser clamp"))];
                                    let label = types.iter().find(|v| v.0 == row.kind).map_or("", |v| t(v.1));
                                    egui::ComboBox::from_id_salt(i).selected_text(label).show_ui(ui, |ui| {
                                        for (k, label) in types {
                                            ui.selectable_value(&mut row.kind, k.into(), t(label));
                                        }
                                    });
                                    ui.add(egui::TextEdit::singleline(&mut row.manufacturer).desired_width(115.));
                                    ui.add(egui::TextEdit::singleline(&mut row.article).desired_width(115.));
                                    ui.add(egui::DragValue::new(&mut row.length_mm).range(1.0..=20000.));
                                    ui.add(egui::DragValue::new(&mut row.capacity_kn).speed(0.01).range(0.0001..=10000.).max_decimals(4));
                                    if ui.small_button("×").clicked() {
                                        remove = Some(i);
                                    }
                                    ui.end_row();
                                }
                            });
                        });
                        if let Some(i) = remove {
                            draft.remove(i);
                        }
                        if ui.button(t(msg!("Add support"))).clicked() {
                            draft.push(Product {
                                kind: "rail".into(),
                                manufacturer: String::new(),
                                article: String::new(),
                                length_mm: 200.,
                                capacity_kn: 0.,
                            });
                        }
                        if ui.add_enabled(!draft.is_empty(), egui::Button::new(t(msg!("Apply")))).clicked() {
                            saved = self.run("carrier_catalogue", json!({"products":draft,"masses":masses})).is_some();
                        }
                    });
                show &= !saved;
                if !show {
                    for target in std::iter::once(id).chain(contents.iter().map(|v| v.0)) {
                        ui.data_mut(|d| d.remove::<f64>(key.with(target)));
                    }
                }
                ui.data_mut(|d| {
                    if show {
                        d.insert_temp(draft_key, draft);
                    } else {
                        d.remove::<Vec<Product>>(draft_key)
                    }
                });
            }
            ui.data_mut(|d| d.insert_temp(key, show));
        });
    }
}
