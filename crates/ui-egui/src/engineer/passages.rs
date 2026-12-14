use super::{BimApp, Element, Ui, t};
use bimcraft_core::{
    ids::Id,
    low_voltage::passages::{self, Passage, Product},
};
use bimcraft_i18n::msg;
use serde_json::json;

#[derive(Clone)]
struct Choice {
    host: Id,
    draft: Passage,
    existing: Vec<String>,
}

impl BimApp {
    pub(super) fn pick_opening_album(&self, ui: &mut Ui, current: &str, installer: &str) -> Option<String> {
        let quick = ["АР", "ИОС5", "КР"];
        let mut album = None;
        for name in quick {
            if ui.selectable_label(current == name, name).clicked() {
                album = Some(name.to_owned());
            }
        }
        let more: std::collections::BTreeSet<_> = self
            .session
            .model
            .passages
            .iter()
            .flat_map(|p| [p.album.as_str(), p.installer.as_str()])
            .chain(["ИОС", "ИОС1", "ИОС2", "ИОС3", "ИОС4", "ИОС6", "ТХ", installer])
            .filter(|s| !quick.contains(s))
            .collect();
        ui.menu_button(if quick.contains(&current) { "…" } else { current }, |ui| {
            for name in more {
                if ui.button(name).clicked() {
                    album = Some(name.to_owned());
                    ui.close();
                }
            }
        });
        album
    }

    pub(super) fn passage_panel(&mut self, ui: &mut Ui) {
        let [selected] = self.selection.as_slice() else { return };
        let m = self.session.model.clone();
        let route = passages::route_id(&m, *selected);
        let guid = m.guid(route);
        let mut shown = false;
        for p in &m.passages {
            if p.opening == Some(guid) || p.routes.contains(&guid) {
                shown = true;
                ui.push_id(&p.mark, |ui| {
                    ui.strong(format!("{} · {} · {}", p.mark, p.size(), p.status_ru()));
                    let key = ui.id().with(("passage-check", self.session.revision()));
                    let issue = ui.data_mut(|d| d.get_temp_mut_or_insert_with(key, || p.issue(&m)).clone());
                    if let Some(issue) = issue {
                        ui.colored_label(egui::Color32::ORANGE, issue);
                    }
                    self.passage_editor(ui, p.clone(), None);
                });
            }
        }
        if matches!(m.elements.get(route), Some(Element::Wire(_) | Element::CableCarrier(_))) {
            let key = ui.id().with(("passage-options", route, self.session.revision()));
            let choices = ui.data_mut(|d| {
                d.get_temp_mut_or_insert_with(key, || {
                    passages::crossings(&m, route)
                        .into_iter()
                        .filter(|c| !m.passages.iter().any(|p| p.host == m.guid(c.host) && p.routes.contains(&guid)))
                        .map(|c| {
                            let mut options: Vec<_> = m.passages.iter().filter(|p| c.can_reuse(&m, p)).collect();
                            options.sort_by_key(|p| p.status != "approved");
                            Choice {
                                host: c.host,
                                draft: c.existing(&m).unwrap_or_else(|| c.draft(&m)),
                                existing: options.into_iter().map(|p| p.mark.clone()).collect(),
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .clone()
            });
            for choice in choices {
                shown = true;
                ui.push_id((route, choice.host), |ui| {
                    ui.strong(format!("{} · №{}", t(msg!("Engineering penetration")), choice.host));
                    for mark in choice.existing {
                        if ui.button(format!("{} {}", t(msg!("Use penetration")), mark)).clicked() {
                            self.run("passage", json!({"route":route,"mark":mark,"action":"reuse"}));
                        }
                    }
                    self.passage_editor(ui, choice.draft, Some(route));
                });
            }
        }
        if shown {
            ui.horizontal_wrapped(|ui| {
                for (ext, label) in [("ods", msg!("Penetration schedule")), ("pdf", msg!("Opening assignment"))] {
                    if ui.button(t(label)).clicked() {
                        let uid = m.uid;
                        let dialog = rfd::AsyncFileDialog::new().add_filter(t(label), &[ext]).set_file_name(format!("Проходки.{ext}"));
                        self.ask_file(ui.ctx(), dialog, true, move |app, mut path| {
                            if app.session.model.uid != uid {
                                return;
                            }
                            if path.extension().is_none() && !path.with_extension(ext).exists() {
                                path.set_extension(ext);
                            }
                            app.run("passage_schedule", json!({"path":path}));
                        });
                    }
                }
            });
            ui.separator();
        }
    }
    fn passage_editor(&mut self, ui: &mut Ui, initial: Passage, route: Option<Id>) {
        let new = route.is_some();
        let key = ui.id().with(("passage", self.session.revision(), initial.host, route));
        let original = initial.product.clone();
        let mut p = ui.data(|d| d.get_temp::<Passage>(key)).unwrap_or(initial);
        if new && p.product.is_none() {
            ui.label(p.size());
        }
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(t(msg!("Opening album")));
            let album = self.pick_opening_album(ui, &p.album, &p.installer);
            if let Some(name) = album {
                if new {
                    p.album = name;
                } else {
                    self.run("passage", json!({"mark":p.mark,"album":name}));
                }
            }
        });
        ui.weak(format!("{} · {}", t(msg!("Installation materials")), p.installer));
        let request = !new && p.status == "requested" && crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian;
        ui.collapsing(t(msg!("Penetration settings")), |ui| {
            if new {
                field(ui, msg!("Mark"), &mut p.mark);
            }
            field(ui, msg!("Opening album"), &mut p.album);
            field(ui, msg!("Route section"), &mut p.installer);
            if !p.active() && p.product.is_none() {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut p.shape, "rect".into(), t(msg!("Rectangular")));
                    ui.selectable_value(&mut p.shape, "round".into(), t(msg!("Round")));
                });
                ui.horizontal(|ui| {
                    ui.label(t(msg!("Size (mm)")));
                    ui.add(egui::DragValue::new(&mut p.width).range(10.0..=20000.0));
                    if p.shape != "round" {
                        ui.add(egui::DragValue::new(&mut p.height).range(10.0..=20000.0));
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.label(t(msg!("Free reserve (%)")));
                ui.add(egui::DragValue::new(&mut p.reserve).range(0.0..=95.0));
            });
            if p.product.is_none() {
                field(ui, msg!("Sleeve or product"), &mut p.insert);
                field(ui, msg!("Firestop"), &mut p.seal);
            }
            ui.checkbox(&mut p.structural, t(msg!("Load bearing")));
            ui.checkbox(&mut p.fire, t(msg!("Fire barrier")));
            field(ui, msg!("Fire rating"), &mut p.rating);
            if !request {
                field(ui, msg!("Approval reference"), &mut p.reference);
            }
            let mut allowed = p.allowed.join(", ");
            field(ui, msg!("Allowed systems, comma separated"), &mut allowed);
            p.allowed = allowed.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect();
            if !new && ui.button(t(msg!("Remove penetration"))).clicked() {
                action = Some("remove");
            }
        });
        if p.status != "blocked" {
            if ui.button(t(msg!("Auto-select penetration"))).clicked() {
                match p.select_product(&self.session.model) {
                    Ok(selected) => {
                        p = selected;
                        self.status = super::Status::default();
                    }
                    Err(text) => {
                        self.status = super::Status { text, error: true };
                    }
                }
            }
            if let Some(product) = &p.product {
                ui.strong(format!("{} · {}", p.size(), product.article));
                ui.label(format!("{} · {} × {} мм", product.insert, product.clear_width, product.clear_height));
                if !product.seal.is_empty() {
                    ui.label(&product.seal);
                }
                if let Some(fill) = p.fill(&self.session.model) {
                    ui.label(format!("{} {:.1} % / {:.1} %", t(msg!("Fill")), fill, product.max_fill.min(100. - p.reserve)));
                }
                if product.ei > 0 {
                    ui.label(format!("EI {} · {}", product.ei, product.source));
                } else {
                    ui.weak(&product.source);
                }
                if ui.link(t(msg!("Manual selection"))).clicked() {
                    p.product = None;
                }
            }
            ui.collapsing(t(msg!("Penetration catalogue")), |ui| self.passage_catalogue(ui, &p));
        }
        if (p.fire || p.structural) && p.reference.is_empty() {
            ui.weak(t(msg!("Approval required before cutting")));
        }
        if request {
            let label = ui.label(t(msg!("Approval reference")));
            ui.add(egui::TextEdit::singleline(&mut p.reference).desired_width(f32::INFINITY)).labelled_by(label.id);
            ui.weak("При согласовании появится отверстие");
            if ui.button(t(msg!("Approve penetration"))).clicked() {
                action = Some("approve");
            }
        }
        ui.horizontal_wrapped(|ui| {
            if new && p.adopted {
                if ui.button(t(msg!("Use existing opening"))).clicked() {
                    action = Some("adopt");
                }
            } else if new && ui.button(t(msg!("Create penetration"))).clicked() {
                action = Some("create");
            }
            if !p.active() {
                if ui.button(t(msg!("Request opening"))).clicked() {
                    action = Some("request");
                }
                if p.status != "blocked" && ui.button(t(msg!("Block crossing"))).clicked() {
                    action = Some("block");
                }
            }
            if !new {
                if !request && p.status != "blocked" && ui.button(t(msg!("Approve penetration"))).clicked() {
                    action = Some("approve");
                }
                if ui.button(t(msg!("Apply settings"))).clicked() {
                    action = Some("update");
                }
            }
        });
        if let Some(action) = action {
            let mut args = json!({"action":action,"mark":p.mark,"host":p.host,"album":p.album,"installer":p.installer,"insert":p.insert,"seal":p.seal,"rating":p.rating,"reserve":p.reserve,"structural":p.structural,"fire":p.fire,"reference":p.reference,"allowed":p.allowed});
            if p.product != original && p.product.is_some() && action != "remove" && action != "block" {
                match p.select_product(&self.session.model) {
                    Ok(row) if row.product != p.product => {
                        self.status = super::Status { text: t(msg!("Auto-select penetration")).into(), error: true };
                        ui.data_mut(|d| d.insert_temp(key, p));
                        return;
                    }
                    Err(text) => {
                        self.status = super::Status { text, error: true };
                        ui.data_mut(|d| d.insert_temp(key, p));
                        return;
                    }
                    _ => {}
                }
            }
            if p.product != original && action != "block" {
                args["auto"] = json!(p.product.is_some());
            }
            if let Some(id) = route {
                args["route"] = json!(id);
            }
            if !p.active() {
                args["width"] = json!(p.width);
                args["height"] = json!(p.height);
                args["shape"] = json!(p.shape);
            }
            self.run("passage", args);
        }
        ui.data_mut(|d| d.insert_temp(key, p));
    }
}
fn field(ui: &mut Ui, label: &'static str, value: &mut String) {
    ui.label(t(label));
    ui.text_edit_singleline(value);
}

impl BimApp {
    fn passage_catalogue(&mut self, ui: &mut Ui, p: &Passage) {
        let key = ui.id().with(("penetration-card", self.session.revision()));
        let m = &self.session.model;
        let mut card = ui.data(|d| d.get_temp::<Product>(key)).unwrap_or_else(|| Product {
            article: String::new(),
            source: String::new(),
            insert: p.insert.clone(),
            seal: p.seal.clone(),
            host: if matches!(m.elements.get(p.host), Some(Element::Floor(_))) { "floor" } else { "wall" }.into(),
            shape: p.shape.clone(),
            width: p.width,
            height: p.height,
            clear_width: p.width,
            clear_height: p.height,
            min_depth: 0.,
            max_depth: 0.,
            max_fill: 0.,
            ei: 0,
            systems: p.systems(m).into_iter().collect(),
            mixed: false,
        });
        let mut products = m.passage_products.clone();
        let mut deleted = None;
        for (i, product) in products.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                if ui.link(&product.article).clicked() {
                    card = product.clone();
                }
                if ui.small_button(t(msg!("Remove"))).clicked() {
                    deleted = Some(i);
                }
            });
        }
        field(ui, msg!("Article"), &mut card.article);
        field(ui, msg!("Product data source"), &mut card.source);
        field(ui, msg!("Sleeve or product"), &mut card.insert);
        field(ui, msg!("Firestop"), &mut card.seal);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut card.host, "wall".into(), t(msg!("Wall")));
            ui.selectable_value(&mut card.host, "floor".into(), t(msg!("Floor")));
        });
        ui.horizontal(|ui| {
            ui.selectable_value(&mut card.shape, "rect".into(), t(msg!("Rectangular")));
            ui.selectable_value(&mut card.shape, "round".into(), t(msg!("Round")));
        });
        for (label, a, b, round) in [
            (msg!("Opening size (mm)"), &mut card.width, &mut card.height, card.shape == "round"),
            (msg!("Clear size (mm)"), &mut card.clear_width, &mut card.clear_height, card.shape == "round"),
            (msg!("Host thickness range (mm)"), &mut card.min_depth, &mut card.max_depth, false),
        ] {
            ui.label(t(label));
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut *a).range(0.0..=20000.0));
                if round {
                    *b = *a;
                } else {
                    ui.add(egui::DragValue::new(b).range(0.0..=20000.0));
                }
            });
        }
        ui.horizontal(|ui| {
            ui.label(t(msg!("Maximum fill (%)")));
            ui.add(egui::DragValue::new(&mut card.max_fill).range(0.0..=100.0));
        });
        ui.horizontal(|ui| {
            ui.label(t(msg!("EI (minutes)")));
            ui.add(egui::DragValue::new(&mut card.ei));
        });
        let mut names = card.systems.join(", ");
        field(ui, msg!("Allowed systems, comma separated"), &mut names);
        card.systems = names.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect();
        ui.checkbox(&mut card.mixed, t(msg!("Mixed systems permitted")));
        if let Some(i) = deleted {
            products.remove(i);
        }
        if ui.button(t(msg!("Save product card"))).clicked() {
            products.retain(|v| v.article != card.article.trim());
            products.push(card.clone());
        } else if deleted.is_none() {
            ui.data_mut(|d| d.insert_temp(key, card));
            return;
        }
        ui.data_mut(|d| d.insert_temp(key, card));
        self.run("passage_catalogue", json!({"products":products}));
    }
}
