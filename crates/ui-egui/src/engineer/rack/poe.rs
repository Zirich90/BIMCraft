use super::{BimApp, Element, Guid, Id, Ui, rack, sks};
use crate::lang::{self, t};
use bimcraft_core::{
    family::Category,
    low_voltage::rack::power::poe::{Issue, Port, Settings, Switch},
};
use bimcraft_i18n::msg;
use egui::{Button, DragValue};
use serde_json::json;
use std::collections::BTreeMap;

fn words(ru: bool, russian: &'static str, english: &'static str) -> &'static str {
    if ru { russian } else { english }
}

fn amount(w: Option<f64>) -> String {
    w.map_or_else(|| "—".into(), |w| format!("{w:.2}"))
}

pub(super) fn port_label(port: &Port, ru: bool) -> String {
    let tr = |a, b| words(ru, a, b);
    let issue = match port.issue {
        Some(Issue::SwitchUnconfigured) => tr("настройте PoE коммутатора", "configure switch PoE"),
        Some(Issue::PortDisabled) => tr("PoE на порту выключено", "PoE disabled on this port"),
        Some(Issue::MissingCameraWatts) => tr("нет мощности камеры", "missing camera demand"),
        Some(Issue::PortOverload) => tr("превышен предел порта", "port limit exceeded"),
        None => "",
    };
    let mut text = format!(
        "PoE · {} №{} ({} {}) · {} / {} {}",
        tr("камера", "camera"),
        port.camera,
        amount(port.camera_w),
        tr("Вт", "W"),
        amount(port.required_w),
        amount(port.limit_w),
        tr("Вт", "W"),
    );
    if !issue.is_empty() {
        text.push_str(" · ");
        text.push_str(issue);
    }
    text
}

pub(super) fn switch_label(s: &Switch, ru: bool) -> String {
    if s.budget_w.is_none() {
        return words(ru, "PoE не настроено", "PoE not configured").into();
    }
    let required = s.ports.values().all(|p| p.required_w.is_some()).then_some(s.required_w);
    let mut text = format!(
        "PoE · {} {} / {} {} · {} {} {}",
        words(ru, "требуется", "required"),
        amount(required),
        amount(s.budget_w),
        words(ru, "Вт", "W"),
        words(ru, "ввод AC (известно)", "AC input (known)"),
        amount(s.ac_w),
        words(ru, "Вт", "W"),
    );
    if s.overload {
        text.push_str(words(ru, " · превышен бюджет PoE", " · PoE budget exceeded"));
    }
    if s.base_w.is_none() {
        text.push_str(words(ru, " · нет собственного потребления", " · missing base demand"));
    }
    text
}

pub(super) fn show_switch(ui: &mut Ui, switch: &Switch, ru: bool) {
    let color = if switch.overload { ui.visuals().error_fg_color } else { ui.visuals().warn_fg_color };
    if switch.incomplete() {
        ui.colored_label(color, switch_label(switch, ru));
    } else {
        ui.strong(switch_label(switch, ru));
    }
    for (n, port) in &switch.ports {
        let label = format!("{n:02} · {}", port_label(port, ru));
        if port.issue.is_some() {
            ui.colored_label(ui.visuals().warn_fg_color, label);
        } else {
            ui.label(label);
        }
    }
}

#[derive(Clone)]
struct Draft {
    saved: Option<Settings>,
    fields: Settings,
    port: usize,
}

impl BimApp {
    pub(super) fn edit_poe(&mut self, ui: &mut Ui, id: Id, ports: usize, saved: Option<&Settings>, ru: bool) {
        let tr = |a, b| words(ru, a, b);
        let key = ui.make_persistent_id(("poe-draft", self.session.model.uid, self.session.model.guid(id)));
        let mut draft = ui.data(|d| d.get_temp::<Draft>(key)).filter(|d| d.saved.as_ref() == saved).unwrap_or_else(|| Draft {
            saved: saved.cloned(),
            fields: saved.cloned().unwrap_or(Settings { base_w: None, budget_w: 0., port_w: 0., loss_percent: 0., ports: BTreeMap::new() }),
            port: 1,
        });
        let pinned = self.session.model.is_pinned(id);
        ui.collapsing(tr("Настройки PoE", "PoE settings"), |ui| {
            ui.add_enabled_ui(!pinned, |ui| {
                let f = &mut draft.fields;
                let value = |ui: &mut Ui, w: &mut f64| ui.add(DragValue::new(w).range(0.0..=1e9).speed(0.1));
                ui.weak(tr(
                    "Введите собственное потребление без камер. При включении прежняя полная мощность не используется.",
                    "Enter demand without cameras. Enabling PoE replaces previous total demand in the calculation.",
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut known = f.base_w.is_some();
                    if ui.checkbox(&mut known, tr("Собственное потребление, Вт", "Base demand, W")).changed() {
                        f.base_w = known.then_some(0.);
                    }
                    if let Some(w) = &mut f.base_w {
                        value(ui, w);
                    }
                    ui.label(tr("Бюджет, Вт", "Budget, W"));
                    value(ui, &mut f.budget_w);
                    ui.label(tr("Предел порта, Вт", "Default port limit, W"));
                    value(ui, &mut f.port_w);
                    ui.label(tr("Потери, %", "Loss, %"));
                    ui.add(DragValue::new(&mut f.loss_percent).range(0.0..=99.99).speed(0.1));
                });
                ui.weak(tr(
                    "Ввод AC = собственные Вт + Σ (Вт камеры / (1 − потери / 100)). 0 Вт на порту выключает PoE.",
                    "AC input = base W + Σ (camera W / (1 − loss / 100)). 0 W disables PoE on a port.",
                ));
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr("Индивидуальный предел порта", "Individual port limit"));
                    draft.port = draft.port.clamp(1, ports);
                    ui.add(DragValue::new(&mut draft.port).range(1..=ports));
                    let mut custom = f.ports.contains_key(&draft.port);
                    if ui.checkbox(&mut custom, tr("Переопределить", "Override")).changed() {
                        if custom {
                            f.ports.insert(draft.port, f.port_w);
                        } else {
                            f.ports.remove(&draft.port);
                        }
                    }
                    if let Some(w) = f.ports.get_mut(&draft.port) {
                        value(ui, w);
                        ui.label(tr("Вт", "W"));
                    } else {
                        ui.weak(format!("{} {:.2}", tr("По умолчанию, Вт", "Default, W"), f.port_w));
                    }
                });
                let clear = ui
                    .horizontal_wrapped(|ui| {
                        let mut clear = false;
                        if ui
                            .add_enabled(
                                saved != Some(f),
                                Button::new(if saved.is_some() {
                                    tr("Применить", "Apply")
                                } else {
                                    tr("Включить учёт PoE", "Enable PoE accounting")
                                }),
                            )
                            .clicked()
                        {
                            let mut p =
                                json!({"device":id,"budget_w":f.budget_w,"port_w":f.port_w,"loss_percent":f.loss_percent,"ports":f.ports});
                            if let Some(base) = f.base_w {
                                p["base_w"] = json!(base);
                            }
                            clear = self.run("rack_poe", p).is_some();
                        }
                        if saved.is_some() && ui.button(tr("Выключить учёт PoE", "Disable PoE accounting")).clicked() {
                            clear = self.run("rack_poe", json!({"device":id,"reset":true})).is_some();
                        }
                        ui.button(tr("Отмена", "Cancel")).clicked() || clear
                    })
                    .inner;
                if clear {
                    ui.data_mut(|d| d.remove::<Draft>(key));
                } else {
                    ui.data_mut(|d| d.insert_temp(key, draft));
                }
            });
        });
    }

    pub(in crate::engineer) fn camera_poe(&mut self, ui: &mut Ui, device: Guid) {
        let m = &self.session.model;
        let Some(id) = m.elements.id(device) else { return };
        let Some(info) = sks::device(m, id).filter(|d| d.category == Category::Camera) else { return };
        let Some(Element::Component(c)) = m.elements.get(id) else { return };
        let ru = lang::get() == lang::Lang::Russian;
        let tr = |a, b| words(ru, a, b);
        let unit = tr("Вт", "W");
        let saved = rack::power::loads::watts(m, c);
        let overridden = c.rack_rating.as_ref().is_some_and(|r| r.watts.is_some());
        let pinned = m.is_pinned(id);
        let key = egui::Id::new(("camera-poe", m.uid, device));
        let mut demand = ui
            .data(|d| d.get_temp::<(Option<f64>, f64)>(key))
            .filter(|(old, _)| *old == saved)
            .map_or(saved.unwrap_or_default(), |(_, w)| w);
        ui.separator();
        ui.strong(tr("Камера · питание PoE", "Camera · PoE input"));
        ui.weak(format!(
            "{} · {}",
            info.name,
            if saved.is_none() {
                tr("Нет мощности", "Missing demand")
            } else if overridden {
                tr("Мощность экземпляра", "Instance demand")
            } else {
                tr("Мощность из паспорта", "Passport demand")
            },
        ));
        ui.add_enabled_ui(!pinned, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(DragValue::new(&mut demand).range(0.0..=1e9).speed(0.1).suffix(format!(" {unit}")));
                let apply = ui.add_enabled(Some(demand) != saved && demand >= 0.001, Button::new(tr("Применить", "Apply"))).clicked();
                let reset = overridden && ui.button(tr("Из паспорта", "Use passport")).clicked();
                let done = (apply || reset)
                    && self
                        .run("rack_rating", if reset { json!({"device":id,"reset":true}) } else { json!({"device":id,"watts":demand}) })
                        .is_some();
                if done || Some(demand) == saved {
                    ui.data_mut(|d| d.remove::<(Option<f64>, f64)>(key));
                } else {
                    ui.data_mut(|d| d.insert_temp(key, (saved, demand)));
                }
            });
        });
        let revision = self.session.revision();
        let m = &self.session.model;
        let endpoint = ui.data_mut(|d| {
            let saved = d.get_temp_mut_or_default::<Option<(Guid, Option<sks::Endpoint>)>>(key.with("switch"));
            if let Some((cached, end)) = *saved
                && cached == revision
            {
                return end;
            }
            let end = sks::rows(&sks::links(m)).into_iter().find(|r| r.outlet.is_some_and(|e| e.device == id)).and_then(|r| r.switch);
            *saved = Some((revision, end));
            end
        });
        if let Some(end) = endpoint
            && let Some(Element::Component(c)) = m.elements.get(end.device)
            && matches!(c.rack, Some(rack::Layout::Member { .. }))
            && ui.button(format!("{} · №{} / {:02}", t(msg!("Switch port")), end.device, end.port)).clicked()
        {
            self.show_rack_port(ui.ctx(), end);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_poe_distinguishes_missing_power_from_an_empty_switch() {
        let mut s = Switch { budget_w: Some(60.), base_w: Some(120.), ac_w: Some(120.), ..Default::default() };
        assert!(switch_label(&s, true).contains("0.00 / 60.00"));
        s.ports
            .insert(26, Port { camera: 12, camera_w: None, required_w: None, limit_w: Some(30.), issue: Some(Issue::MissingCameraWatts) });
        assert!(switch_label(&s, true).contains("— / 60.00"));
        assert!(!switch_label(&s, true).contains("требуется 0.00"));
    }
}
