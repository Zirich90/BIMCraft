//! Drawing commands shared by the project browser and the Focus navigator.
use crate::engineer::PanelFocus;
use crate::{
    BimApp, Sheet, Status,
    lang::{self, t},
};
use bimcraft_core::model::{Element, Id};
use serde_json::json;

pub(crate) const PLAN_FORMATS: [(&str, &str); 4] = [("A3", "А3"), ("A2", "А2"), ("A1", "А1"), ("A0", "А0")];

impl BimApp {
    fn placed_plan_sheet(&self, plan: Id) -> Option<Id> {
        let m = &self.session.model;
        let guid = m.guid(plan);
        m.elements.values().find_map(|e| match e {
            Element::Viewport(v) if v.view == guid => m.elements.id(v.sheet),
            _ => None,
        })
    }

    fn plan_sheet(&mut self, plan: Id) {
        if let Some(id) = self.placed_plan_sheet(plan) {
            self.open_sheet(Sheet::Paper(id));
            return;
        }
        let Some((scale, at)) = bimcraft_core::sheet::fit_new_plan(&self.session.model, plan) else {
            let text = if lang::get() == lang::Lang::Russian {
                "План с подписью не помещается на А3. Создайте лист большего формата или уменьшите область плана."
            } else {
                "The plan and its caption do not fit A3. Create a larger sheet or crop the plan."
            };
            self.status = Status { text: text.into(), error: true };
            return;
        };
        let name = self.view_title(Sheet::Plan(plan));
        let script =
            format!("@paper = sheet {}\nplace {}", json!({"name":name}), json!({"sheet":"@paper.id","view":plan,"scale":scale,"at":at}));
        match self.exec_script(&script) {
            Ok(_) => {
                if let Some(id) = self.placed_plan_sheet(plan) {
                    self.open_sheet(Sheet::Paper(id));
                }
            }
            Err(text) => self.status = Status { text, error: true },
        }
    }

    pub(crate) fn rack_sheet_menu(&mut self, ui: &mut egui::Ui, id: Id) {
        let ru = lang::get() == lang::Lang::Russian;
        crate::ribbon::command_group(ui, if ru { "Фасад на лист" } else { "Elevation on sheet" }, |ui| {
            self.rack_sheet_actions(ui, id)
        });
    }
    pub(crate) fn rack_mark(m: &bimcraft_core::model::Model, id: Id) -> String {
        let mark = match m.elements.get(id) {
            Some(Element::Component(c)) => {
                ["Mark", "Марка"].iter().find_map(|key| c.params.get(*key)?.as_str().map(str::trim).filter(|v| !v.is_empty()))
            }
            _ => None,
        };
        mark.map_or_else(|| format!("№{id}"), str::to_owned)
    }

    pub(crate) fn new_rack_paper(&mut self, id: Id, spds: bool) {
        let m = &self.session.model;
        let name = if lang::get() != lang::Lang::Russian {
            format!("Cabinet elevation #{id}")
        } else if spds {
            format!("Фасад шкафа {}", Self::rack_mark(m, id))
        } else {
            format!("Фасад шкафа №{id}")
        };
        let mut sheet = json!({"name":name,"size":"A3"});
        let mut script = String::new();
        if spds {
            let (mut family, template) = Self::form3_family(m);
            if let Some(params) = template {
                script.push_str(&format!("title_block {params}\n"));
            }
            if let Some(ch @ ('@' | '$')) = family.chars().next() {
                family.insert(0, ch);
            }
            sheet["title_block"] = json!(family);
        }
        script.push_str(&format!("@paper = sheet {sheet}\nrack_elevation {}", json!({"sheet":"@paper.id","cabinet":id,"at":[25,280]})));
        match self.exec_script(&script) {
            Ok(rows) => {
                if let Some(sheet) = rows.iter().rev().nth(1).and_then(|row| row["id"].as_u64()) {
                    self.set_tool(crate::Tool::Modify);
                    self.selection.clear();
                    self.open_sheet(Sheet::Paper(sheet));
                }
            }
            Err(text) => self.status = Status { text, error: true },
        }
    }

    fn rack_sheet_actions(&mut self, ui: &mut egui::Ui, id: Id) {
        let ru = lang::get() == lang::Lang::Russian;
        let m = self.session.model.clone();
        let dark = ru && crate::style::dark_focus();
        let mut spds = dark;
        if dark {
            let key = ui.id().with("rack-form3");
            spds = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(true);
            if ui.checkbox(&mut spds, "Форма 3 СПДС").changed() {
                ui.data_mut(|d| d.insert_temp(key, spds));
            }
        }
        if ui.button(if ru { "+ Новый лист А3" } else { "+ New A3 sheet" }).clicked() {
            self.new_rack_paper(id, spds);
            ui.close();
        }
        for (&sheet, e) in &m.elements {
            let Element::Sheet(sh) = e else { continue };
            let exists = sh.rack_views.iter().any(|v| v.cabinet == m.guid(id));
            ui.horizontal(|ui| {
                let action = match (ru, exists) {
                    (true, true) => "Переместить",
                    (true, false) => "Разместить",
                    (false, true) => "Move",
                    _ => "Place",
                };
                if ui.button(format!("{action} · {} {}", sh.number, sh.name)).clicked() {
                    self.selection.clear();
                    self.open_sheet(Sheet::Paper(sheet));
                    self.set_tool(crate::Tool::Modify);
                    self.electrical_node_placing = Some(super::nodes::Placement::Cabinet(id));
                    self.status = Status {
                        text: if ru {
                            "Укажите левый верхний угол фасада на листе."
                        } else {
                            "Click the upper left corner of the elevation."
                        }
                        .into(),
                        error: false,
                    };
                    ui.close();
                }
                if exists && ui.button(if ru { "Снять с листа" } else { "Remove from sheet" }).clicked() {
                    self.run("rack_elevation", json!({"cabinet":id,"sheet":sheet,"remove":true}));
                    ui.close();
                }
            });
        }
    }
    // Only measure the hovered view, once per revision. Changing the selected
    // paper just moves the highlight. Keep the source view's own scale intact.
    fn plan_print_scales(&mut self, ui: &mut egui::Ui, plan: Id, selected: &str) {
        let revision = self.session.revision();
        let m = &self.session.model;
        let key = egui::Id::new(("plan-print-scales", revision, m.guid(plan)));
        let scales = ui.data(|d| d.get_temp::<[Option<f64>; 4]>(key)).unwrap_or_else(|| {
            let scales = PLAN_FORMATS.map(|(size, _)| bimcraft_core::sheet::fit_new_form3_plan(m, plan, size).map(|v| v.0));
            ui.data_mut(|d| d.insert_temp(key, scales));
            scales
        });
        ui.strong("Масштаб на листе");
        for ((size, label), scale) in PLAN_FORMATS.into_iter().zip(scales) {
            let text = scale.map_or_else(|| "не помещается".to_owned(), |v| m.units.scale(v));
            let line = format!("{label} · {text}");
            if size == selected {
                ui.colored_label(ui.visuals().hyperlink_color, line);
            } else {
                ui.label(line);
            }
        }
    }

    pub(crate) fn sheet_actions(&mut self, ui: &mut egui::Ui) {
        let ru = lang::get() == lang::Lang::Russian;
        let model = self.session.model.clone();
        let layout = if self.interface == crate::settings::Interface::Engineer {
            egui::Layout::top_down(egui::Align::Min)
        } else {
            egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true)
        };
        ui.with_layout(layout, |ui| {
            crate::ribbon::command_group(ui, if ru { "План с УГО" } else { "Symbol plan" }, |ui| {
                let focus = ru && crate::style::dark_focus();
                let mut after = None;
                let mut format = None;
                if focus {
                    let key = ui.id().with("plan-paper");
                    let (mut spds, mut index) = ui.data(|d| d.get_temp::<(bool, usize)>(key)).unwrap_or((true, 0));
                    ui.checkbox(&mut spds, "Форма 3 СПДС");
                    if spds {
                        ui.horizontal_wrapped(|ui| {
                            for (i, (_, name)) in PLAN_FORMATS.into_iter().enumerate() {
                                ui.selectable_value(&mut index, i, name);
                            }
                        });
                        format = Some(PLAN_FORMATS[index].0);
                        if let Sheet::Paper(id) = self.sheet
                            && let Some(set) = model.numbering_set(model.guid(id))
                            && let Some(sheet) = model.sheet(id)
                        {
                            let insert = key.with((model.guid(id), set));
                            let mut on = ui.data(|d| d.get_temp::<bool>(insert)).unwrap_or(false);
                            if ui.checkbox(&mut on, format!("После листа {} · {set}", sheet.number)).changed() {
                                ui.data_mut(|d| d.insert_temp(insert, on));
                            }
                            if on {
                                after = Some((id, set, insert));
                            }
                        }
                    } else {
                        ui.weak("А3 · Упрощённая надпись");
                    }
                    ui.data_mut(|d| d.insert_temp(key, (spds, index)));
                    ui.separator();
                }
                for (id, level) in model.levels() {
                    for (plan, name) in
                        std::iter::once((id, &level.name)).chain(model.plan_views(id).into_iter().map(|(id, v)| (id, &v.name)))
                    {
                        let name = if focus { lang::level_label(name) } else { std::borrow::Cow::Borrowed(name.as_str()) };
                        let placed = self.placed_plan_sheet(plan);
                        let label = match placed.and_then(|id| model.sheet(id)) {
                            Some(s) => format!("{} · {}", name, s.number),
                            None => format!("+ {name}"),
                        };
                        let action = ui.button(label);
                        if let Some(size) = format
                            && placed.is_none()
                        {
                            action.clone().on_hover_ui(|ui| self.plan_print_scales(ui, plan, size));
                        }
                        if action.clicked() {
                            if let Some(id) = placed {
                                self.open_sheet(Sheet::Paper(id));
                            } else if let Some(size) = format {
                                self.new_form3_sheet(&model, after.map(|(id, set, _)| (id, set)), Some((plan, size)));
                                if let Some((_, _, key)) = after {
                                    ui.data_mut(|d| d.remove::<bool>(key));
                                }
                            } else {
                                self.plan_sheet(plan);
                            }
                            ui.close();
                        }
                    }
                }
            });
            crate::ribbon::command_group(ui, if ru { "Фасады шкафов" } else { "Cabinet elevations" }, |ui| {
                let mut any = false;
                for (&id, e) in &model.elements {
                    if let Element::Component(c) = e
                        && bimcraft_core::low_voltage::rack::grid(&model, c).is_some()
                    {
                        any = true;
                        crate::ribbon::command_group(ui, format!("{} №{id}", t(&c.family)), |ui| self.rack_sheet_actions(ui, id));
                    }
                }
                if !any {
                    ui.weak(if ru {
                        "Разместите стойку или щит в модели."
                    } else {
                        "Place a rack or a board first."
                    });
                }
            });
            crate::ribbon::command_group(ui, if ru { "Схемы" } else { "Diagrams" }, |ui| {
                if ui.button(t("Electrical Line Diagram")).clicked() {
                    self.open_electrical_diagram();
                    if egui::containers::menu::is_in_menu(ui) {
                        ui.close();
                    }
                }
                let nodes = ui.button(t("Electrical Equipment Nodes"));
                if nodes.clicked() {
                    Self::pass_panel_focus(&nodes, PanelFocus::Nodes);
                    self.electrical_nodes.get_or_insert_with(Default::default);
                    if egui::containers::menu::is_in_menu(ui) {
                        ui.close();
                    }
                }
                for (&id, e) in &model.elements {
                    if let Element::ElectricalNode(n) = e
                        && ui.push_id(id, |ui| ui.button(&n.name)).inner.clicked()
                    {
                        self.open_electrical_node_diagram(id);
                        ui.close();
                    }
                }
            });
            crate::ribbon::command_group(ui, if ru { "Оформление" } else { "Drawing settings" }, |ui| {
                let mut enabled = model.spds_enabled();
                let style = model.spds_lettering();
                if ui.checkbox(&mut enabled, format!("СПДС · {}", style.font)).changed() {
                    self.run("low_voltage_graphics", json!({"spds":enabled}));
                }
                if enabled {
                    let mut width = style.width_factor * 100.;
                    ui.horizontal(|ui| {
                        ui.label(if ru { "Ширина шрифта" } else { "Font width" });
                        if ui.add(egui::DragValue::new(&mut width).range(10.0..=1000.0).suffix(" %")).changed() {
                            self.run(
                                "text_type",
                                json!({"name":bimcraft_core::text::SPDS_TYPE,"font":style.font,"width_factor":width/100.}),
                            );
                        }
                    });
                }
                ui.separator();
                if ui.button(t("Low Voltage Appearance")).clicked() {
                    self.open_low_voltage_appearance();
                    ui.close();
                }
                if ui.button(if ru { "Основные надписи" } else { t("Title Blocks") }).clicked() {
                    self.open_title_blocks(None);
                    ui.close();
                }
                if ui.button(if ru { "Нормы проекта" } else { t("Technical Standards") }).clicked() {
                    self.standards_dialog = Some(crate::standards::StandardsDialog::new(&model));
                    ui.close();
                }
            });
            crate::ribbon::command_group(ui, if ru { "Лист и выпуск" } else { "Sheet and output" }, |ui| {
                if ui.button(if ru { "+ Новый лист" } else { "+ New sheet" }).clicked() {
                    if let Some(id) = self.run("sheet", json!({})).and_then(|v| v["id"].as_u64()) {
                        self.open_sheet(Sheet::Paper(id));
                    }
                    ui.close();
                }
                if ru && crate::style::dark_focus() {
                    if ui.button("+ Чертёж СПДС · А3").on_hover_text("Новый лист с формой 3 вне комплекта").clicked()
                    {
                        self.new_form3_sheet(&model, None, None);
                        ui.close();
                    }
                    if let Sheet::Paper(id) = self.sheet
                        && let Some(name) = model.numbering_set(model.guid(id))
                        && let Some(sheet) = model.sheet(id)
                        && ui
                            .button(format!("+ После листа {} · {name}", sheet.number))
                            .on_hover_text("Вставить чертёж А3 с формой 3 и перенумеровать следующие листы комплекта")
                            .clicked()
                    {
                        self.new_form3_sheet(&model, Some((id, name)), None);
                        ui.close();
                    }
                }
                if let Sheet::Paper(sheet) = self.sheet {
                    crate::ribbon::command_group(ui, if ru { "Разместить вид" } else { t("Place View") }, |ui| {
                        let views = self.unplaced_views();
                        if views.is_empty() {
                            ui.label(t("Every view is on a sheet."));
                        }
                        for (view, label) in views {
                            if ui.button(label).clicked() {
                                let mut p = json!({"sheet":sheet,"view":view});
                                if p["view"] == "{3D}"
                                    && let Some(c) = self.orbit.camera
                                {
                                    p["azimuth"] = json!(c.azimuth);
                                    p["elevation"] = json!(c.elevation);
                                }
                                self.run("place", p);
                                ui.close();
                            }
                        }
                    });
                }
                if ui.button(t(bimcraft_i18n::msg!("Cable network"))).clicked() {
                    self.cable_network.get_or_insert_with(Default::default);
                    ui.close();
                }
                if ui.button(t("Print Sets")).clicked() {
                    self.open_print_sets(None);
                    ui.close();
                }
                if ui.button(t("Export")).clicked() {
                    self.open_export(None);
                    ui.close();
                }
            });
        });
        ui.separator();
    }
}

#[cfg(test)]
mod tests {
    use crate::{BimApp, Sheet};
    #[test]
    fn plan_sheet_fits_spds_frame_and_stamp_at_the_finest_scale() {
        let mut app = BimApp::new(bimcraft_core::engine::Session::new());
        app.session
            .script(
                r#"wall {"points":[[0,0],[31000,0],[31000,43000],[0,43000]],"closed":true}
                       low_voltage_graphics {"spds":true}"#,
            )
            .unwrap();
        app.plan_sheet(100000);
        let Sheet::Paper(sheet) = app.sheet else { panic!("no sheet") };
        let vp = app
            .session
            .model
            .elements
            .values()
            .find_map(|e| match e {
                bimcraft_core::model::Element::Viewport(v) => Some(v),
                _ => None,
            })
            .unwrap();
        assert_eq!(vp.scale, 200.0);
        assert!(bimcraft_core::sheet::check_layout(&app.session.model, sheet).is_ok());
    }

    #[test]
    fn plan_sheet_does_not_create_a_sheet_when_no_scale_fits() {
        let mut app = BimApp::new(bimcraft_core::engine::Session::new());
        app.session.script(r#"wall {"points":[[0,0],[300000,0],[300000,300000],[0,300000]],"closed":true}"#).unwrap();
        app.plan_sheet(100000);
        assert!(app.status.error);
        assert!(app.session.model.sheets().is_empty());
    }

    #[test]
    fn plan_sheet_reopens_without_another_viewport() {
        let mut app = BimApp::new(bimcraft_core::engine::Session::new());
        app.plan_sheet(100000);
        let sheet = app.sheet;
        assert!(matches!(sheet, Sheet::Paper(_)));
        app.open_sheet(Sheet::Plan(100000));
        app.plan_sheet(100000);
        assert_eq!(app.sheet, sheet);
        assert_eq!(app.session.model.sheets().len(), 1);
    }
}
