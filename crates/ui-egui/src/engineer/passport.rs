//! Device defaults belong to a family type. Editing them never rewires an instance.
use super::{BimApp, Element, Guid, Status, symbols, t};
use crate::{low_voltage_ui::profile_label, popup};
use bimcraft_core::low_voltage::{
    passport::{DevicePassport, MAX_PORTS, Port},
    systems::System,
};
use bimcraft_i18n::msg;
use egui::{ComboBox, Ui};
use serde_json::json;

pub(super) fn system_label(code: &str) -> &'static str {
    match code {
        "dc" => t(msg!("DC supply")),
        "power" => t(msg!("AC supply")),
        _ => System::named(code).map_or(t(msg!("System")), |s| t(profile_label(s))),
    }
}
pub(super) const PURPOSES: [(&str, &str); 4] =
    [("als", msg!("Address loop")), ("data", msg!("Data")), ("dc", msg!("DC supply")), ("ac", msg!("AC supply"))];

pub(crate) struct Draft {
    front: Option<bimcraft_core::low_voltage::rack::front::Panel>,
    project: u64,
    family: String,
    source: String,
    affected: usize,
    ty: String,
    owner: Option<Guid>,
    data: DevicePassport,
    shape: super::shape::Editor,
    add_missing: bool,
    error: String,
}

impl BimApp {
    pub(super) fn edit_passport(&mut self, family: String, ty: String, owner: Option<Guid>) {
        let m = &self.session.model;
        let Some(f) = m.families.get(&family) else { return };
        let mut data = f.device_passports.get(&ty).cloned().unwrap_or_else(|| {
            let mut data = DevicePassport::default();
            if let Some(guid) = owner
                && let Some(Element::Component(c)) = m.elements.get(guid)
            {
                data.systems = c.systems.clone();
                data.ports = m
                    .elements
                    .with_guids()
                    .filter_map(|(_, _, e)| match e {
                        Element::ElectricalTerminal(p) if p.device == guid && p.network_port.is_none() => Some(Port::from(p)),
                        _ => None,
                    })
                    .collect();
            }
            if let Some(d) = symbols::starter(m, &family) {
                if data.systems.is_empty() {
                    data.systems.extend(System::named(d.system));
                }
                if data.ports.is_empty() {
                    data.ports = d
                        .ports
                        .iter()
                        .map(|&(name, system, purpose)| Port {
                            name: name.into(),
                            system: system.into(),
                            purpose: purpose.into(),
                            ..Default::default()
                        })
                        .collect();
                }
            }
            data
        });
        if let Some(item) = bimcraft_core::low_voltage::passport::product(m, &family, &ty) {
            data.designation.clone_from(&item.description);
            data.brand.clone_from(&item.brand);
            data.article.clone_from(&item.article);
            data.manufacturer.clone_from(&item.manufacturer);
        }
        let shape = super::shape::Editor::new(f, &ty, &data);
        self.passport = Some(Draft {
            front: owner.and_then(|g| m.elements.id(g)).and_then(|i| bimcraft_core::low_voltage::rack::front::panel(m, i)),
            shape,
            project: m.uid,
            affected: m
                .elements
                .values()
                .filter(|e| matches!(e, Element::Component(c) if c.family == family && c.type_name == ty && c.is_placed()))
                .count(),
            family,
            source: ty.clone(),
            ty,
            owner,
            data,
            add_missing: false,
            error: String::new(),
        });
    }

    pub(crate) fn passport_window(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.passport.take() else { return };
        if d.project != self.session.model.uid {
            return;
        }
        let mut save = false;
        let mut cancel = false;
        let response = popup::Modal::new(egui::Id::new("device-passport"), t(msg!("Type passport"))).width(740.0).show(ctx, |ui| {
            popup::body(ui, |ui| d.form(ui));
            popup::footer(ui, |ui| {
                ui.horizontal(|ui| {
                    save = ui.button(t(msg!("Save passport"))).clicked();
                    cancel = ui.button(t("Cancel")).clicked();
                });
            });
        });
        if cancel || response.should_close() {
            return;
        }
        if save {
            match self.save_passport(&d) {
                Ok(()) => {
                    self.status = Status { text: t(msg!("Type passport saved")).into(), error: false };
                    return;
                }
                Err(e) => d.error = e,
            }
        }
        self.passport = Some(d);
    }

    fn save_passport(&mut self, d: &Draft) -> Result<(), String> {
        d.data.check()?;
        let m = &self.session.model;
        let missing = || t(msg!("Missing family")).to_owned();
        let f = m.families.get(&d.family).ok_or_else(missing)?;
        let source = f.types.get(&d.source).ok_or_else(missing)?;
        let ty = d.ty.trim();
        if ty.is_empty() || (ty != d.source && f.types.contains_key(ty)) {
            return Err(t(msg!("Enter a unique type name.")).into());
        }
        let mut passports = f.device_passports.clone();
        passports.insert(ty.to_owned(), d.data.clone());
        let mut params = json!({"name":d.family,"device_passports":passports});
        if ty != d.source {
            params["types"] = json!({(ty):source});
        }
        let mut commands = vec![("family", params)];
        if d.add_missing
            && ty == d.source
            && let Some(g) = d.owner
        {
            if !matches!(m.elements.get(g),Some(Element::Component(c)) if c.family==d.family && c.type_name==ty && c.is_placed()) {
                return Err(missing());
            }
            let names: std::collections::BTreeSet<_> = m
                .elements
                .with_guids()
                .filter_map(|(_, _, e)| match e {
                    Element::ElectricalTerminal(p) if p.device == g => Some(p.name.trim().to_lowercase()),
                    _ => None,
                })
                .collect();
            for port in &d.data.ports {
                if !names.contains(&port.name.to_lowercase()) {
                    let mut p = json!(port);
                    p["device"] = json!(g);
                    commands.push(("electrical_terminal", p));
                }
            }
        }
        self.exec_batch(t(msg!("Type passport")), &commands)?;
        if ty != d.source || d.owner.is_none() {
            self.choose_device(d.family.clone(), ty.to_owned());
        }
        Ok(())
    }
}

fn number(ui: &mut Ui, label: &str, value: &mut Option<f64>) {
    let mut on = value.is_some();
    if ui.checkbox(&mut on, t(label)).changed() {
        *value = on.then_some(0.0);
    }
    if let Some(v) = value {
        ui.add(egui::DragValue::new(v).speed(0.1).range(0.0..=1e9).max_decimals(5));
    }
}

impl Draft {
    fn form(&mut self, ui: &mut Ui) {
        let compact = crate::style::dark_focus()
            && crate::lang::get() == crate::lang::Lang::Russian
            && (ui.available_width() < 700. || egui::TextStyle::Body.resolve(ui.style()).size > 14.);
        super::shape::editor_row(ui, compact, |ui| {
            ui.strong(t(&self.family));
            ui.separator();
            let caption = ui.label(t(msg!("Type name")));
            let width = if compact { (ui.available_size_before_wrap().x - 265.).clamp(120., 280.) } else { ui.spacing().text_edit_width };
            ui.add(egui::TextEdit::singleline(&mut self.ty).desired_width(width)).labelled_by(caption.id);
            if self.ty.trim() != self.source {
                ui.weak(t(msg!("Creates a new type")));
            } else {
                ui.weak(format!("{} · {}", t(msg!("Affected instances")), self.affected));
            }
        });
        ui.horizontal(|ui| {
            let general = ui.selectable_value(&mut self.shape.open, false, t(msg!("Passport and ports")));
            if !ui.is_sizing_pass() && ui.data_mut(|d| d.remove_temp::<bool>(egui::Id::new("focus-passport-tabs"))).is_some() {
                general.request_focus();
            }
            ui.selectable_value(&mut self.shape.open, true, t(msg!("Housing and symbol")));
        });
        ui.separator();
        let data = &mut self.data;
        if self.shape.open {
            self.shape.show(ui, data, compact);
            if !self.error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &self.error);
            }
            return;
        }
        if let Some(mut panel) = self.front {
            use bimcraft_core::low_voltage::{rack::front::LayoutSpec, sks::PortSide};
            let ru = crate::lang::get() == crate::lang::Lang::Russian;
            ui.strong(format!("RJ45 · {}", panel.ports));
            let mut custom = data.front.is_some();
            let standard = LayoutSpec::standard(panel.side == PortSide::Switch, panel.ports);
            if ui.checkbox(&mut custom, if ru { "Своя лицевая панель для всего типа" } else { "Custom faceplate for this type" }).changed()
            {
                data.front = custom.then_some(standard);
            }
            if let Some(spec) = &mut data.front {
                ui.horizontal(|ui| {
                    ui.label(if ru { "Рядов" } else { "Rows" });
                    ui.add(egui::DragValue::new(&mut spec.rows).range(1..=4));
                    ui.label(if ru { "В группе" } else { "Per group" });
                    ui.add(egui::DragValue::new(&mut spec.group).range(1..=96));
                    ui.checkbox(&mut spec.vertical, if ru { "По столбцам" } else { "Number vertically" });
                });
                ui.horizontal(|ui| {
                    ui.label(if ru { "Границы поля портов, %" } else { "Port area, %" });
                    for v in [&mut spec.left, &mut spec.right] {
                        let mut pct = *v * 100.;
                        if ui.add(egui::DragValue::new(&mut pct).range(0..=100)).changed() {
                            *v = pct / 100.;
                        }
                    }
                });
                panel.layout = *spec;
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 48.), egui::Sense::hover());
                let painter = ui.painter_at(r);
                painter.rect_filled(r, 3., egui::Color32::from_gray(34));
                for i in 1..=panel.ports {
                    if let Some([x, y]) = panel.jack(i) {
                        painter.text(
                            r.lerp_inside(egui::vec2(x as f32, y as f32)),
                            egui::Align2::CENTER_CENTER,
                            i.to_string(),
                            egui::FontId::monospace(10.),
                            egui::Color32::LIGHT_BLUE,
                        );
                    }
                }
            }
        }
        let description_width = if compact { (ui.available_width() - 185.).clamp(100., 370.) } else { 370. };
        egui::Grid::new("passport-description").num_columns(2).show(ui, |ui| {
            for (label, value) in [
                (msg!("Designation"), &mut data.designation),
                (msg!("Brand"), &mut data.brand),
                (msg!("Manufacturer"), &mut data.manufacturer),
                (msg!("Article number"), &mut data.article),
            ] {
                let caption = ui.label(t(label));
                ui.add(egui::TextEdit::singleline(value).desired_width(description_width)).labelled_by(caption.id);
                ui.end_row();
            }
        });
        ui.horizontal_wrapped(|ui| {
            number(ui, msg!("Voltage (V)"), &mut data.voltage_v);
            number(ui, msg!("Rated power (W)"), &mut data.power_w);
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t(msg!("Systems in order of priority")));
            let mut remove = None;
            for (i, s) in data.systems.iter().enumerate() {
                if ui.button(format!("{} · {} ×", i + 1, t(profile_label(*s)))).clicked() {
                    remove = Some(i);
                }
            }
            if let Some(i) = remove {
                data.systems.remove(i);
            }
            ui.menu_button(t(msg!("Add system")), |ui| {
                for s in System::GRAPHIC_SYSTEMS {
                    if !data.systems.contains(&s) && ui.button(t(profile_label(s))).clicked() {
                        data.systems.push(s);
                        ui.close();
                    }
                }
            });
        });
        ui.separator();
        let mut added = None;
        ui.horizontal(|ui| {
            let label = if self.front.is_none() {
                t(msg!("Ports"))
            } else if crate::lang::get() == crate::lang::Lang::Russian {
                "Дополнительные клеммы"
            } else {
                "Additional terminals"
            };
            ui.strong(format!("{} · {}", label, data.ports.len()));
            if ui.add_enabled(data.ports.len() < MAX_PORTS, egui::Button::new(t(msg!("Add port")))).clicked() {
                let system = data.systems.first().copied().unwrap_or(System::Sps);
                added = Some(data.ports.len());
                data.ports.push(Port {
                    name: String::new(),
                    system: system.code().into(),
                    purpose: if system == System::Sps { "als" } else { "data" }.into(),
                    ..Default::default()
                });
            }
        });
        let system_width = if compact { 144. } else { 165. };
        if !data.ports.is_empty() {
            ui.horizontal(|ui| {
                for (width, title) in
                    [(115.0, msg!("Port name")), (system_width, msg!("System")), (130.0, msg!("Purpose")), (150.0, msg!("Port role"))]
                {
                    ui.allocate_ui_with_layout(egui::vec2(width, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_min_width(width);
                        ui.weak(t(title));
                    });
                }
            });
        }
        let mut remove = None;
        for (i, p) in data.ports.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let response = ui.add(egui::TextEdit::singleline(&mut p.name).hint_text(t(msg!("Port name"))).desired_width(115.0));
                    if added == Some(i) {
                        response.request_focus();
                        response.scroll_to_me(Some(egui::Align::Center));
                    }
                    ComboBox::from_id_salt("system").width(system_width).selected_text(system_label(&p.system)).show_ui(ui, |ui| {
                        for code in System::GRAPHIC_SYSTEMS.into_iter().map(System::code).chain(["dc", "power"]) {
                            if ui.selectable_value(&mut p.system, code.into(), system_label(code)).changed() {
                                p.purpose = match code {
                                    "dc" => "dc",
                                    "power" => "ac",
                                    "sps" => "als",
                                    _ => "data",
                                }
                                .into();
                            }
                        }
                    });
                    ComboBox::from_id_salt("purpose")
                        .width(130.0)
                        .selected_text(t(PURPOSES.iter().find(|(k, _)| *k == p.purpose).map_or(msg!("Purpose"), |x| x.1)))
                        .show_ui(ui, |ui| {
                            for (code, label) in PURPOSES {
                                ui.selectable_value(&mut p.purpose, code.into(), t(label));
                            }
                        });
                    let roles = [(None, msg!("Automatic")), (Some(true), msg!("Source port")), (Some(false), msg!("Receiving port"))];
                    ComboBox::from_id_salt("role")
                        .width(150.0)
                        .selected_text(t(roles.iter().find(|(k, _)| *k == p.output).map_or(msg!("Automatic"), |x| x.1)))
                        .show_ui(ui, |ui| {
                            for (role, label) in roles {
                                ui.selectable_value(&mut p.output, role, t(label));
                            }
                        });
                    if ui.small_button("×").on_hover_text(t(msg!("Remove port"))).clicked() {
                        remove = Some(i);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    number(ui, msg!("Load (mA)"), &mut p.load_ma);
                    number(ui, msg!("Standby (mA)"), &mut p.standby_ma);
                    number(ui, msg!("Alarm (mA)"), &mut p.fire_ma);
                    number(ui, msg!("Limit (mA)"), &mut p.limit_ma);
                });
                ui.separator();
            });
        }
        if let Some(i) = remove {
            data.ports.remove(i);
        }
        ui.weak(t(msg!("Defaults apply to new devices. Existing connections and addresses are preserved.")));
        if self.owner.is_some() && self.ty.trim() == self.source {
            ui.checkbox(&mut self.add_missing, t(msg!("Add missing ports to the selected device")));
        }
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
    }
}
