use crate::{BimApp, lang::t};
use bimcraft_core::{
    low_voltage::assemblies::{self, Card, Part},
    model::{Element, Model},
};
use bimcraft_i18n::msg;
use egui::{ComboBox, Context, Id, Ui};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[derive(Clone, Default)]
struct Editor {
    card: Card,
    mark: String,
    notice: String,
    minutes: u32,
    reviewed: bool,
    hourly: Option<f64>,
    sort: usize,
    search: String,
    selected: BTreeSet<String>,
    incoming: Option<(PathBuf, BTreeMap<String, Card>)>,
    preview: Option<(serde_json::Value, serde_json::Value)>,
}
fn new_card() -> Card {
    Card { version: 1, target: "carrier".into(), parts: vec![Part::default()], ..Default::default() }
}
fn key(m: &Model) -> Id {
    Id::new(("installation-assemblies", m.uid))
}
fn field(ui: &mut Ui, title: &str, value: &mut String) {
    ui.label(title);
    ui.text_edit_singleline(value);
    ui.end_row();
}
fn choice(ui: &mut Ui, id: &str, v: &mut String, options: &[(&str, &str)]) {
    let current = options.iter().find(|(k, _)| *k == v).map_or(v.as_str(), |(_, s)| *s);
    ComboBox::from_id_salt(id).selected_text(current).show_ui(ui, |ui| {
        for &(k, s) in options {
            ui.selectable_value(v, k.to_owned(), s);
        }
    });
}
fn rate(ui: &mut Ui, value: &mut Option<f64>, max: f64) {
    ui.horizontal(|ui| {
        let mut known = value.is_some();
        if ui.checkbox(&mut known, "").changed() {
            *value = known.then_some(0.);
        }
        if let Some(v) = value {
            ui.add(egui::DragValue::new(v).range(0.0..=max).speed(0.1).max_decimals(4));
        } else {
            ui.weak("—");
        }
    });
}

fn comparison(ui: &mut Ui, report: &serde_json::Value, sort: &mut usize) -> Option<String> {
    let rows = report["rows"].as_array()?;
    let first = rows.first()?;
    let mut keys: Vec<_> = first["choices"]
        .as_array()?
        .iter()
        .filter_map(|k| k.as_str())
        .filter(|k| rows.iter().all(|r| r["estimates"][*k].is_object()))
        .collect();
    if keys.is_empty() {
        return None;
    }
    let metrics = ["materials_rub", "labor_min", "labor_rub", "total_rub"];
    let sum = |k: &str, col: usize| rows.iter().map(|r| r["estimates"][k][metrics[col]].as_f64()).sum::<Option<f64>>();
    ui.label(t(msg!("Assembly parts only. A dash means missing rates.")));
    let mut chosen = None;
    egui::ScrollArea::both().id_salt("compare-install").max_height(225.).show(ui, |ui| {
        egui::Grid::new("assembly-quotes").striped(true).show(ui, |ui| {
            for (index, title) in
                [t(msg!("Revision")), t(msg!("Parts, RUB")), t(msg!("Person-min")), t(msg!("Work, RUB")), t(msg!("Total, RUB"))]
                    .into_iter()
                    .enumerate()
            {
                if ui.selectable_label(*sort == index, title).clicked() {
                    *sort = index;
                }
            }
            ui.end_row();
            if *sort > 0 {
                keys.sort_by(|a, b| sum(a, *sort - 1).unwrap_or(f64::INFINITY).total_cmp(&sum(b, *sort - 1).unwrap_or(f64::INFINITY)));
            }
            for k in keys {
                let active = rows.iter().all(|r| r["choices"][0] == k);
                if ui.selectable_label(active, k).on_hover_text(first["estimates"][k]["name"].as_str().unwrap_or_default()).clicked() {
                    chosen = Some(k.to_owned());
                }
                for col in 0..4 {
                    ui.label(sum(k, col).map_or_else(|| "—".into(), |v| format!("{v:.2}")));
                }
                ui.end_row();
            }
        });
    });
    chosen
}
impl BimApp {
    fn exchange(&mut self, ui: &mut Ui, ed: &mut Editor, m: &Model) {
        let ctx = ui.ctx().clone();
        let uid = m.uid;
        let cards = ed.incoming.as_ref().map_or(&m.assemblies.cards, |(_, cards)| cards);
        ed.selected.retain(|k| cards.contains_key(k));
        let q = ed.search.trim().to_lowercase();
        let mut shown: Vec<_> = cards
            .iter()
            .filter(|(k, c)| {
                q.is_empty()
                    || format!("{k} {} {} {}", c.name, c.host_type, c.target).to_lowercase().contains(&q)
                    || c.parts.iter().any(|p| format!("{} {} {}", p.article, p.manufacturer, p.name).to_lowercase().contains(&q))
            })
            .collect();
        shown.sort_by_key(|(_, c)| c.parts.first().map_or(5, |p| assemblies::priority(&p.manufacturer)));
        if let Some((path, _)) = &ed.incoming {
            ui.strong(path.display().to_string());
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut ed.search).hint_text(t(msg!("Name, article or manufacturer"))));
            if ui.button(t(msg!("Select visible"))).clicked() {
                ed.selected.extend(shown.iter().map(|(k, _)| (*k).clone()));
            }
            if ui.button(t(msg!("Clear selection"))).clicked() {
                ed.selected.clear();
            }
            ui.label(format!("{} {}", t(msg!("Selected")), ed.selected.len()));
        });
        egui::ScrollArea::vertical().id_salt("exchange-cards").max_height(175.).show(ui, |ui| {
            for (k, c) in shown {
                ui.horizontal(|ui| {
                    let mut marked = ed.selected.contains(k);
                    if ui.checkbox(&mut marked, "").changed() {
                        if marked {
                            ed.selected.insert(k.clone());
                        } else {
                            ed.selected.remove(k);
                        }
                    }
                    if ui.selectable_label(c == &ed.card, format!("{k} · {} · {}", c.name, c.host_type)).clicked() {
                        ed.card = c.clone();
                    }
                    if ed.incoming.is_some() && m.assemblies.cards.get(k).is_some_and(|v| v != c) {
                        ui.colored_label(ui.visuals().warn_fg_color, t(msg!("Revision conflict")));
                    }
                });
            }
        });
        ui.horizontal_wrapped(|ui| {
            if let Some((path, incoming)) = &ed.incoming {
                if ui.add_enabled(!ed.selected.is_empty(), egui::Button::new(t(msg!("Import selected")))).clicked() {
                    let expected: BTreeMap<_, _> = incoming.iter().filter(|(k, _)| ed.selected.contains(*k)).collect();
                    match self.exec("assembly_import", &json!({"keys":ed.selected,"path":path,"expected":expected})) {
                        Ok(v) => {
                            ed.notice = format!("{} {}", t(msg!("Revisions added")), v["added"]);
                            ed.incoming = None;
                            ed.selected.clear();
                            ed.preview = None;
                        }
                        Err(err) => ed.notice = err,
                    }
                }
                if ui.button(t(msg!("Back to project"))).clicked() {
                    ed.incoming = None;
                    ed.selected.clear();
                }
            } else {
                for (save, title) in [(true, t(msg!("Export selected"))), (false, t(msg!("Choose from ODS")))] {
                    if ui.add_enabled(!save || !ed.selected.is_empty(), egui::Button::new(title)).clicked() {
                        let mut dialog = rfd::AsyncFileDialog::new().add_filter("ODS", &["ods"]);
                        if let Some(dir) = self.session.project_directory() {
                            dialog = dialog.set_directory(dir);
                        }
                        if save {
                            dialog = dialog.set_file_name("Выборка.ods");
                        }
                        let selected = ed.selected.clone();
                        let context = ctx.clone();
                        self.ask_file(&ctx, dialog, save, move |app, path| {
                            if app.session.model.uid != uid {
                                return;
                            }
                            let k = key(&app.session.model);
                            let Some(mut e) = context.data_mut(|d| d.get_temp::<Editor>(k)) else { return };
                            if save {
                                match app.exec("assembly_export", &json!({"path":path,"keys":selected})) {
                                    Ok(v) => e.notice = format!("{} · {}", v["total"], path.display()),
                                    Err(err) => e.notice = err,
                                }
                            } else {
                                match app
                                    .exec("assembly_inspect", &json!({"path":path}))
                                    .and_then(|v| serde_json::from_value(v["cards"].clone()).map_err(|err| err.to_string()))
                                {
                                    Ok(cards) => {
                                        e.incoming = Some((path, cards));
                                        e.search.clear();
                                        e.selected.clear();
                                        e.notice.clear();
                                    }
                                    Err(err) => e.notice = err,
                                }
                            }
                            context.data_mut(|d| d.insert_temp(k, e));
                        });
                    }
                }
            }
        });
    }

    fn matching(&mut self, ui: &mut Ui, ed: &mut Editor) {
        ui.horizontal_wrapped(|ui| {
            if ui.button(t(msg!("Load standard assemblies"))).on_hover_text("Промрукав → IEK → DKC").clicked() {
                match self.exec("assembly_stock", &json!({})) {
                    Ok(out) => {
                        ed.notice = format!("{} {}", t(msg!("Revisions added")), out["added"]);
                        if ed.card == new_card()
                            && let Some(c) = self.session.model.assemblies.cards.get("PR-SMO-25@1")
                        {
                            ed.card = c.clone();
                        }
                    }
                    Err(err) => ed.notice = err,
                }
            }
            ui.label(t(msg!("Required time, min")));
            ui.add(egui::DragValue::new(&mut ed.minutes).range(0..=1440));
            ui.label(t(msg!("RUB/hour")));
            rate(ui, &mut ed.hourly, 1e9);
            if ui.button(t(msg!("Suggest assemblies"))).clicked() {
                let mut args = if ed.card.target == "passage" {
                    json!({"passage":ed.mark,"minutes":ed.minutes})
                } else {
                    json!({"ids":self.selection,"minutes":ed.minutes})
                };
                if let Some(v) = ed.hourly {
                    args["hourly_rub"] = json!(v);
                }
                ed.reviewed = false;
                ed.preview = None;
                match self.exec("assembly_select", &args) {
                    Ok(report) => {
                        ed.preview = Some((args, report));
                        ed.notice.clear();
                    }
                    Err(err) => ed.notice = err,
                }
            }
        });
        if !ed.notice.is_empty() {
            ui.label(&ed.notice);
        }
        let Some((args, report)) = &ed.preview else { return };
        if args["minutes"] != ed.minutes
            || args["hourly_rub"].as_f64() != ed.hourly
            || (args["passage"].is_string() != (ed.card.target == "passage"))
            || (args["ids"].is_array() && args["ids"] != json!(self.selection))
            || (args["passage"].is_string() && args["passage"] != ed.mark)
        {
            ed.preview = None;
            return;
        }
        egui::ScrollArea::vertical().id_salt("assembly-matches").max_height(180.).show(ui, |ui| {
            for row in report["rows"].as_array().into_iter().flatten() {
                let label = row["passage"].as_str().map_or_else(|| format!("№ {}", row["id"]), str::to_owned);
                let reason = row["reason"].as_str().unwrap_or_default();
                if let Some(name) = row["best"]["name"].as_str() {
                    ui.strong(format!("{label} · {name}"));
                    ui.small(format!(
                        "{reason} · {}",
                        row["choices"].as_array().into_iter().flatten().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(" → ")
                    ));
                    if let Some(cert) = row["best"]["certificate"].as_str().filter(|v| !v.is_empty()) {
                        ui.label(format!("{} · {} мин", cert, row["best"]["minutes"]));
                    }
                    for part in row["best"]["parts"].as_array().into_iter().flatten() {
                        ui.small(format!(
                            "{} · {}",
                            part["article"].as_str().unwrap_or_default(),
                            part["name"].as_str().unwrap_or_default()
                        ));
                    }
                    if let Some(src) = row["best"]["source"].as_str().filter(|v| !v.is_empty()) {
                        if src.starts_with("https://") {
                            ui.hyperlink_to(t(msg!("Source document or URL")), src);
                        } else {
                            ui.small(src);
                        }
                    }
                } else {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("{label} · {reason}"));
                }
            }
        });
        if let Some(choice) = comparison(ui, report, &mut ed.sort) {
            let mut next = args.clone();
            next["choice"] = json!(choice);
            ed.reviewed = false;
            match self.exec("assembly_select", &next) {
                Ok(v) => ed.preview = Some((next, v)),
                Err(e) => ed.notice = e,
            }
            return;
        }
        if report["review"] == true {
            ui.colored_label(ui.visuals().warn_fg_color, report["notice"].as_str().unwrap_or_default());
            ui.checkbox(&mut ed.reviewed, t(msg!("I checked the installation conditions and documents")));
        }
        let enabled = report["ready"] == true && (report["review"] != true || ed.reviewed);
        if ui.add_enabled(enabled, egui::Button::new(t(msg!("Apply suggestions")))).clicked() {
            let mut data = args.clone();
            data["expected"] = report["rows"].clone();
            data["reviewed"] = json!(ed.reviewed);
            match self.exec("assembly_auto", &data) {
                Ok(_) => {
                    ed.notice = t(msg!("Assignment updated")).into();
                    ed.preview = None;
                }
                Err(e) => ed.notice = e,
            }
        }
    }

    pub(crate) fn assembly_button(&self, ui: &mut Ui) -> bool {
        if !ui.button(t(msg!("Installation assemblies"))).clicked() {
            return false;
        }
        let m = &self.session.model;
        let selected = self.selection.first().and_then(|i| m.elements.get(*i));
        let card = selected
            .and_then(assemblies::assigned)
            .and_then(|k| m.assemblies.cards.get(k))
            .or_else(|| m.assemblies.cards.values().next_back())
            .cloned()
            .unwrap_or_else(new_card);
        ui.data_mut(|d| {
            if d.get_temp::<Editor>(key(m)).is_none() {
                d.insert_temp(key(m), Editor { card, ..Default::default() });
            }
        });
        true
    }
    pub(crate) fn assembly_window(&mut self, ctx: &Context) {
        let m = self.session.model.clone();
        let uid = m.uid;
        let Some(mut ed) = ctx.data_mut(|d| d.get_temp::<Editor>(key(&m))) else { return };
        let mut open = true;
        egui::Window::new(t(msg!("Installation assemblies")))
            .id(key(&m).with("window"))
            .open(&mut open)
            .default_width(940.)
            .default_height(680.)
            .vscroll(true)
            .show(ctx, |ui| {
                let book = &m.assemblies;
                self.matching(ui, &mut ed);
                let writable = self.session.catalogue_writable();
                if ui.add_enabled(writable, egui::Button::new(t(msg!("Synchronize equipment.ods")))).clicked() {
                    let result = if self.session.catalogue_path().is_some() {
                        self.run("catalogue_sync", json!({}))
                    } else if let Some(dir) = self.session.project_directory() {
                        let path = dir.join("equipment.ods");
                        self.run("catalogue_link", json!({"path":path}))
                    } else {
                        self.status = crate::Status { text: t(msg!("Save the project first.")).into(), error: true };
                        None
                    };
                    if result.is_some() {
                        ed.notice = t(msg!("Catalogue loaded")).into();
                    }
                }

                ui.collapsing(t(msg!("Library and selective ODS exchange")), |ui| self.exchange(ui, &mut ed, &m));
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    for (save, label) in [(false, t(msg!("Link ODS"))), (true, t(msg!("Save ODS as")))] {
                        if ui.button(label).clicked() {
                            let mut dialog = rfd::AsyncFileDialog::new().add_filter("ODS", &["ods"]);
                            if let Some(dir) = self.session.project_directory() {
                                dialog = dialog.set_directory(dir);
                            }
                            if save {
                                dialog = dialog.set_file_name("Монтажные решения.ods");
                            }
                            let context = ctx.clone();
                            self.ask_file(ctx, dialog, save, move |app, path| {
                                if app.session.model.uid == uid
                                    && app.run(if save { "assembly_export" } else { "assembly_import" }, json!({"path":path})).is_some()
                                {
                                    let model = &app.session.model;
                                    let k = key(model);
                                    let mut state = context
                                        .data_mut(|d| d.get_temp::<Editor>(k))
                                        .unwrap_or_else(|| Editor { card: new_card(), ..Default::default() });
                                    if !save
                                        && state.card.code.is_empty()
                                        && let Some(card) = model.assemblies.cards.values().next_back()
                                    {
                                        state.card = card.clone();
                                    }
                                    state.notice = format!("{} · {}", t(msg!("Saved revisions")), model.assemblies.cards.len());
                                    context.data_mut(|d| {
                                        d.insert_temp(k, state);
                                    });
                                }
                            });
                        }
                    }
                    if let Some(path) =
                        book.path.as_ref().filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("ods")))
                    {
                        if ui.button(t(msg!("Read changes"))).clicked() && self.run("assembly_import", json!({"path":path})).is_some() {
                            ed.notice = t(msg!("Catalogue loaded")).into();
                        }
                        if ui.button(t(msg!("Update ODS"))).clicked()
                            && let Some(reply) = self.run("assembly_export", json!({"path":path,"update":true}))
                        {
                            ed.notice = reply["backup"]
                                .as_str()
                                .map_or_else(|| t(msg!("Catalogue is current")).into(), |p| format!("{} {p}", t(msg!("Backup"))));
                        }
                    }
                });
                if let Some(path) = book.path.as_ref().filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("ods"))) {
                    ui.weak(path.display().to_string());
                } else {
                    ui.weak(t(msg!("Project only. Save an ODS to share these revisions.")));
                }
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ComboBox::from_id_salt("cards").width(260.).selected_text(format!("{}  {}", ed.card.key(), ed.card.name)).show_ui(
                        ui,
                        |ui| {
                            for (k, c) in &book.cards {
                                if ui.selectable_label(c == &ed.card, format!("{k}  {}", c.name)).clicked() {
                                    ed.card = c.clone();
                                    ed.notice.clear();
                                }
                            }
                        },
                    );
                    if ui.button(t(msg!("New assembly"))).clicked() {
                        ed.card = new_card();
                        ed.notice.clear();
                    }
                    if ui.button(t(msg!("Duplicate"))).clicked() {
                        ed.card.code.clear();
                        ed.card.version = 1;
                        ed.notice.clear();
                    }
                    if ui.button(t(msg!("New revision"))).clicked() {
                        ed.card.version =
                            book.cards.values().filter(|c| c.code == ed.card.code).map(|c| c.version).max().unwrap_or(0).saturating_add(1);
                    }
                });
                let card = &mut ed.card;
                ui.horizontal_wrapped(|ui| {
                    ui.label(t(msg!("Code")));
                    ui.add(egui::TextEdit::singleline(&mut card.code).desired_width(115.));
                    ui.label(t(msg!("Revision")));
                    ui.add(egui::DragValue::new(&mut card.version).range(1..=u32::MAX));
                    choice(
                        ui,
                        "target",
                        &mut card.target,
                        &[
                            ("carrier", t(msg!("Cable carrier"))),
                            ("okl", t(msg!("Fire-resistant line"))),
                            ("device", t(msg!("Device"))),
                            ("passage", t(msg!("Penetration"))),
                        ],
                    );
                });
                if !card.carrier() {
                    card.pitch_mm = 0;
                    card.cables.clear();
                }
                egui::Grid::new("assembly-data").num_columns(2).show(ui, |ui| {
                    field(ui, t(msg!("Name")), &mut card.name);
                    ui.label(t(msg!("Applicable type")));
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(&mut card.host_type);
                        if let Some(e) = self.selection.first().and_then(|id| m.elements.get(*id)) {
                            let ty = match e {
                                Element::Component(d) => Some(&d.type_name),
                                Element::CableCarrier(r) => Some(&r.type_name),
                                _ => None,
                            };
                            if let Some(ty) = ty
                                && ui.button(t(msg!("From selection"))).clicked()
                            {
                                card.host_type = ty.clone();
                            }
                        }
                    });
                    ui.end_row();
                    ui.label(t(msg!("Mounting base")));
                    choice(
                        ui,
                        "base",
                        &mut card.base,
                        &[
                            ("", t(msg!("Any"))),
                            ("wall", t(msg!("Wall"))),
                            ("floor", t(msg!("Floor"))),
                            ("ceiling", t(msg!("Ceiling"))),
                            ("free", t(msg!("Free standing"))),
                        ],
                    );
                    ui.end_row();
                    if card.carrier() {
                        ui.label(t(msg!("Support spacing, mm")));
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut card.pitch_mm).range(0..=20000));
                            ui.weak(t(msg!("0 uses the carrier settings")));
                        });
                        ui.end_row();
                        ui.label(t(msg!("Cable marks")));
                        let mut codes = card.cables.join(";");
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut codes)
                                    .desired_width(435.)
                                    .hint_text(t(msg!("Separate marks with a semicolon"))),
                            )
                            .changed()
                        {
                            card.cables = if codes.is_empty() { vec![] } else { codes.split(';').map(str::to_owned).collect() };
                        }
                        ui.end_row();
                    }
                    ui.label(t(msg!("Fire resistance, min")));
                    ui.add(egui::DragValue::new(&mut card.minutes).range(0..=1440));
                    ui.end_row();
                    field(ui, t(msg!("Certificate")), &mut card.certificate);
                    field(ui, t(msg!("Source document or URL")), &mut card.source);
                });
                ui.separator();
                ui.strong(t(msg!("Additional parts")));
                ui.weak(t(msg!("The model already supplies cables and carriers. Per-support items replace the standard mounting kit.")));
                parts(ui, card, &m);
                let k = card.key();
                let saved = book.cards.get(&k) == Some(card);
                let valid = card.validate();
                if let Err(e) = &valid {
                    ui.colored_label(ui.visuals().warn_fg_color, e);
                } else if !saved && book.cards.contains_key(&k) {
                    ui.colored_label(ui.visuals().warn_fg_color, t(msg!("This revision is in use. Choose a new revision.")));
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(valid.is_ok() && !book.cards.contains_key(&k), egui::Button::new(t(msg!("Save revision")))).clicked()
                        && self.run("assembly_save", json!(card)).is_some()
                    {
                        ed.notice = format!("{} {k}", t(msg!("Saved in project")));
                    }
                    if card.target == "passage" {
                        ComboBox::from_id_salt("mark")
                            .selected_text(if ed.mark.is_empty() { t(msg!("Penetration")) } else { &ed.mark })
                            .show_ui(ui, |ui| {
                                for p in &m.passages {
                                    ui.selectable_value(&mut ed.mark, p.mark.clone(), &p.mark);
                                }
                            });
                    } else {
                        ui.label(format!("{} {}", t(msg!("Selected")), self.selection.len()));
                    }
                    let ready = if card.target == "passage" { !ed.mark.is_empty() } else { !self.selection.is_empty() };
                    for (remove, label) in [(false, t(msg!("Apply to selection"))), (true, t(msg!("Detach assembly")))] {
                        if ui.add_enabled(ready && (remove || saved), egui::Button::new(label)).clicked() {
                            let mut p = if card.target == "passage" { json!({"passage":ed.mark}) } else { json!({"ids":self.selection}) };
                            p["key"] = if remove { json!(null) } else { json!(k) };
                            match self.exec("assembly_apply", &p) {
                                Ok(_) => ed.notice = t(msg!("Assignment updated")).into(),
                                Err(e) => ed.notice = e,
                            }
                        }
                    }
                });
            });
        ctx.data_mut(|d| {
            if open {
                d.insert_temp(key(&m), ed);
            } else {
                d.remove::<Editor>(key(&m));
            }
        });
    }
}
fn parts(ui: &mut Ui, card: &mut Card, m: &Model) {
    let mut discard = None;
    egui::ScrollArea::horizontal().id_salt("assembly-items").show(ui, |ui| {
        egui::Grid::new("items").striped(true).show(ui, |ui| {
            for label in [
                t(msg!("Name")),
                t(msg!("Article")),
                t(msg!("Manufacturer")),
                t(msg!("Unit")),
                t(msg!("Quantity")),
                t(msg!("Calculation")),
                t(msg!("RUB/unit")),
                t(msg!("Person-min/unit")),
            ] {
                ui.label(label);
            }
            ui.end_row();
            for (i, p) in card.parts.iter_mut().enumerate() {
                for (s, width) in [(&mut p.name, 186.), (&mut p.article, 88.), (&mut p.manufacturer, 113.), (&mut p.unit, 44.)] {
                    ui.add(egui::TextEdit::singleline(s).desired_width(width));
                }
                ui.add(egui::DragValue::new(&mut p.quantity).speed(0.1));
                ui.push_id(i, |ui| {
                    choice(
                        ui,
                        "rule",
                        &mut p.rule,
                        &[
                            ("each", t(msg!("Per object"))),
                            ("metre", t(msg!("Per metre"))),
                            ("mount", t(msg!("Per support"))),
                            ("rail", t(msg!("Crossbar"))),
                            ("console", t(msg!("Wall bracket"))),
                        ],
                    )
                });
                rate(ui, &mut p.price_rub, 1e9);
                rate(ui, &mut p.labor_min, 1e6);
                if ui.small_button("×").clicked() {
                    discard = Some(i);
                }
                ui.end_row();
            }
        });
    });
    if let Some(i) = discard {
        card.parts.remove(i);
    }
    ui.horizontal(|ui| {
        if ui.button(t(msg!("Add part"))).clicked() {
            card.parts.push(Part::default());
        }
        ui.menu_button(t(msg!("From product catalogue")), |ui| {
            let mut products: Vec<_> = m
                .library
                .entries()
                .filter_map(|(_, e)| e.product.as_ref().filter(|p| !e.placeholder && !p.article.is_empty()).map(|p| (&e.name, p)))
                .collect();
            products.sort_by_key(|(_, p)| assemblies::priority(&p.manufacturer));
            if products.is_empty() {
                ui.label(t(msg!("No products with article numbers")));
            }
            egui::ScrollArea::vertical().max_height(300.).show(ui, |ui| {
                for (name, p) in products {
                    let label = if p.description.is_empty() { name } else { &p.description };
                    if ui.button(format!("{} · {} · {label}", p.manufacturer, p.article)).clicked() {
                        card.parts.retain(|v| !v.name.is_empty() || !v.article.is_empty());
                        card.parts.push(Part {
                            name: label.clone(),
                            article: p.article.clone(),
                            manufacturer: p.manufacturer.clone(),
                            ..Default::default()
                        });
                        ui.close();
                    }
                }
            });
        });
    });
}
