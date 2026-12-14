//! Edit instance ratings without mutating family passports.
use super::{BimApp, Guid, Id, Ui, poe, rack, sks, title};
use bimcraft_core::family::Category;
use egui::{Button, DragValue, TextEdit};
use rack::power::{
    Circuit,
    loads::{self, Rating},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Default)]
pub(super) struct Edits {
    ups: Option<UpsEdit>,
    demands: BTreeMap<Guid, (Option<f64>, f64)>,
}

#[derive(Clone)]
struct UpsEdit {
    device: Guid,
    saved: Option<Rating>,
    fields: UpsFields,
}

#[derive(Clone)]
struct UpsFields {
    watts: String,
    runtime: RuntimeDraft,
    required: String,
}

#[derive(Clone)]
enum RuntimeDraft {
    Energy(String),
    Curve(Vec<[String; 2]>),
}

fn label(ru: bool, russian: &'static str, english: &'static str) -> &'static str {
    if ru { russian } else { english }
}

fn input(ui: &mut Ui, value: &mut String) {
    ui.add(TextEdit::singleline(value).desired_width(84.).hint_text("—"));
}

impl RuntimeDraft {
    fn blank_curve() -> Self {
        Self::Curve(vec![[String::new(), String::new()]; 2])
    }
}

impl UpsFields {
    fn from_rating(saved: Option<&Rating>) -> Self {
        let text = |n: Option<f64>| n.map_or_else(String::new, |n| n.to_string());
        Self {
            watts: text(saved.and_then(|r| r.watts)),
            runtime: match saved {
                Some(r) if !r.curve.is_empty() => RuntimeDraft::Curve(r.curve.iter().map(|p| p.map(|n| n.to_string())).collect()),
                _ => RuntimeDraft::Energy(text(saved.and_then(|r| r.usable_wh))),
            },
            required: text(saved.and_then(|r| r.required_minutes)),
        }
    }

    fn rating(&self, ru: bool) -> Result<Rating, &'static str> {
        let tr = |a, b| label(ru, a, b);
        let number = |s: &str| s.trim().replace(',', ".").parse::<f64>().ok().filter(|v| (0.001..=1e9).contains(v));
        let watts = number(&self.watts).ok_or(tr("Предел: от 0,001 до 1 млрд Вт.", "Power limit: enter 0.001 to 1 billion W."))?;
        let required_minutes = if self.required.trim().is_empty() {
            None
        } else {
            Some(
                number(&self.required)
                    .ok_or(tr("Требование: от 0,001 до 1 млрд мин.", "Required runtime: enter 0.001 to 1 billion min."))?,
            )
        };
        let mut rating = Rating { watts: Some(watts), required_minutes, ..Rating::default() };
        match &self.runtime {
            RuntimeDraft::Energy(wh) => {
                rating.usable_wh = Some(
                    number(wh).ok_or(tr("Полезная энергия: от 0,001 до 1 млрд Вт·ч.", "Usable energy: enter 0.001 to 1 billion Wh."))?,
                );
            }
            RuntimeDraft::Curve(rows) => {
                if !(2..=64).contains(&rows.len()) {
                    return Err(tr("Укажите от 2 до 64 точек.", "Enter 2 to 64 points."));
                }
                for [w, min] in rows {
                    let (Some(w), Some(min)) = (number(w), number(min)) else {
                        return Err(tr(
                            "В каждой точке укажите Вт и мин от 0,001 до 1 млрд.",
                            "Enter 0.001 to 1 billion W and min for every point.",
                        ));
                    };
                    if w > watts {
                        return Err(tr("Мощность точки превышает предел ИБП.", "Point power exceeds the UPS limit."));
                    }
                    if let Some([prev_w, prev_min]) = rating.curve.last() {
                        if w <= *prev_w {
                            return Err(tr(
                                "Расположите точки по строго возрастающей мощности.",
                                "List points in strictly increasing power order.",
                            ));
                        }
                        if min > *prev_min {
                            return Err(tr("Время не должно расти с увеличением мощности.", "Runtime must not increase as power rises."));
                        }
                    }
                    rating.curve.push([w, min]);
                }
            }
        }
        Ok(rating)
    }
}

impl UpsEdit {
    fn show(&mut self, ui: &mut Ui, id: Id, ru: bool) -> (Option<Value>, bool) {
        let tr = |a, b| label(ru, a, b);
        let fields = &mut self.fields;
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Предел, Вт", "Limit, W"));
            input(ui, &mut fields.watts);
            ui.label(tr("Требуемое время, мин (необязательно)", "Required runtime, min (optional)"));
            input(ui, &mut fields.required);
        });
        ui.horizontal_wrapped(|ui| {
            let curve = matches!(fields.runtime, RuntimeDraft::Curve(_));
            let energy_clicked = ui.selectable_label(!curve, tr("По полезной энергии", "Usable energy")).clicked();
            let curve_clicked = ui.selectable_label(curve, tr("По паспортной таблице", "Passport table")).clicked();
            if (curve && energy_clicked) || (!curve && curve_clicked) {
                let saved = UpsFields::from_rating(self.saved.as_ref()).runtime;
                fields.runtime = match (curve_clicked, saved) {
                    (true, p @ RuntimeDraft::Curve(_)) | (false, p @ RuntimeDraft::Energy(_)) => p,
                    (true, _) => RuntimeDraft::blank_curve(),
                    (false, _) => RuntimeDraft::Energy(String::new()),
                };
            }
        });
        match &mut fields.runtime {
            RuntimeDraft::Energy(wh) => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr("Полезная энергия на выходе, Вт·ч", "Usable output energy, Wh"));
                    input(ui, wh);
                });
                ui.weak(tr(
                    "Оценка = 60 × Вт·ч / Вт. Учитывайте потери и режим разряда.",
                    "Estimate = 60 × Wh / W. Allow for losses and discharge rate.",
                ));
            }
            RuntimeDraft::Curve(points) => {
                ui.weak(tr(
                    "Перенесите точки из паспорта. Расчёт только между крайними точками.",
                    "Enter manufacturer data. Runtime is calculated only within the table range.",
                ));
                let mut remove = None;
                let mut insert = None;
                let can_remove = points.len() > 2;
                let can_add = points.len() < 64;
                egui::ScrollArea::vertical().id_salt("runtime-table").max_height(185.).show(ui, |ui| {
                    egui::Grid::new("runtime-points").striped(true).show(ui, |ui| {
                        ui.weak("№");
                        ui.weak(tr("Нагрузка, Вт", "Load, W"));
                        ui.weak(tr("Время, мин", "Runtime, min"));
                        ui.weak("");
                        ui.weak("");
                        ui.end_row();
                        for (i, [w, min]) in points.iter_mut().enumerate() {
                            ui.monospace((i + 1).to_string());
                            input(ui, w);
                            input(ui, min);
                            if ui.add_enabled(can_add, Button::new(tr("+ Ниже", "+ Below"))).clicked() {
                                insert = Some(i + 1);
                            }
                            if ui.add_enabled(can_remove, Button::new(tr("Удалить", "Delete"))).clicked() {
                                remove = Some(i);
                            }
                            ui.end_row();
                        }
                    });
                });
                if let Some(i) = remove {
                    points.remove(i);
                } else if let Some(i) = insert {
                    points.insert(i, [String::new(), String::new()]);
                }
            }
        }
        let rating = fields.rating(ru);
        if let Err(reason) = rating {
            ui.colored_label(ui.visuals().warn_fg_color, reason);
        }
        let mut args = None;
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            let changed = rating.as_ref().is_ok_and(|r| Some(r) != self.saved.as_ref());
            if ui.add_enabled(changed, Button::new(tr("Применить", "Apply"))).clicked()
                && let Ok(r) = rating
            {
                let mut p = json!({"device":id, "watts":r.watts});
                if let Some(wh) = r.usable_wh {
                    p["usable_wh"] = json!(wh);
                } else {
                    p["curve"] = json!(r.curve);
                }
                if let Some(min) = r.required_minutes {
                    p["required_minutes"] = json!(min);
                }
                args = Some(p);
            }
            if self.saved.is_some() && ui.button(tr("Сбросить", "Reset")).clicked() {
                args = Some(json!({"device":id, "reset":true}));
            }
            close = ui.button(tr("Отмена", "Cancel")).clicked();
        });
        (args, close)
    }
}

fn ups_result(ui: &mut Ui, load: &loads::Load, rating: Option<&Rating>, ru: bool) {
    let tr = |a, b| label(ru, a, b);
    let warn = ui.visuals().warn_fg_color;
    let min = tr("мин", "min");
    let unit = tr("Вт", "W");
    let amount = |minutes: f64| {
        if minutes > 0. && minutes < 0.001 {
            return tr("< 0,001", "< 0.001").to_owned();
        }
        let formatted = format!("{minutes:.3}");
        let value = formatted.trim_end_matches('0').trim_end_matches('.');
        if ru { value.replace('.', ",") } else { value.to_owned() }
    };
    ui.horizontal_wrapped(|ui| {
        let label = if load.missing.is_empty() { tr("Нагрузка", "Load") } else { tr("Известно", "Known") };
        ui.label(format!("{label} {:.2} {unit}", load.watts)).on_hover_text(format!("{} {:?}", tr("Приборы", "Devices"), load.consumers));
        if let Some(r) = rating
            && let Some(watts) = r.watts
        {
            ui.label(format!("{} {:.2} {unit} ({:.1}%)", tr("Предел", "Limit"), watts, load.watts / watts * 100.));
            ui.weak(if r.curve.is_empty() {
                tr("По энергии", "Energy estimate")
            } else {
                tr("Паспортная таблица", "Passport table")
            });
        }
        if load.overload {
            ui.colored_label(ui.visuals().error_fg_color, tr("Перегрузка", "Overload"));
        }
        if !load.missing.is_empty() {
            ui.colored_label(
                warn,
                format!(
                    "{} {}",
                    tr("Уточнить данные", "Check ratings or feeds"),
                    load.missing.iter().map(|n| format!("№{n}")).collect::<Vec<_>>().join(", ")
                ),
            );
        }
        if load.outside_curve
            && let Some(r) = rating
            && let (Some(first), Some(last)) = (r.curve.first(), r.curve.last())
        {
            ui.colored_label(warn, format!("{} ({}–{} {unit})", tr("Нагрузка вне таблицы", "Load outside table"), first[0], last[0]));
        }
        if load.watts == 0. && load.missing.is_empty() {
            ui.weak(tr("Нет нагрузки", "No load"));
        }
        if rating.is_none() {
            ui.colored_label(warn, tr("Задайте параметры ИБП", "Set UPS ratings"));
        }
    });
    ui.horizontal_wrapped(|ui| {
        if let Some(minutes) = load.minutes {
            ui.strong(format!("{} ≈ {} {min}", tr("Автономность", "Runtime"), amount(minutes)));
        } else {
            ui.weak(tr("Автономность не рассчитана", "Runtime unavailable"));
        }
        if let Some(target) = rating.and_then(|r| r.required_minutes) {
            ui.label(format!("{} {} {min}", tr("Требуется", "Required"), amount(target)));
            if let (Some(minutes), Some(meets)) = (load.minutes, load.meets_requirement) {
                if meets && minutes <= target {
                    ui.strong(tr("Требование выполнено без запаса", "Requirement met with no margin"));
                } else if meets {
                    ui.strong(format!("{} {} {min}", tr("Запас", "Margin"), amount(minutes - target)));
                } else {
                    ui.colored_label(warn, format!("{} {} {min}", tr("Дефицит", "Shortfall"), amount(target - minutes)));
                }
            }
        }
    });
}

impl BimApp {
    pub(super) fn rack_loads_ui(&mut self, ui: &mut Ui, host: Guid, edits: &mut Edits, ru: bool) {
        let m = self.session.model.clone();
        let net = Circuit::read(&m);
        let report = loads::report(&m, host, &net);
        let tr = |a, b| label(ru, a, b);
        let warn = ui.visuals().warn_fg_color;
        let unit = tr("Вт", "W");
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{}   {:.2} {unit}", tr("Подключено · известная мощность", "Connected · known power"), report.watts));
            if !report.missing.is_empty() {
                ui.colored_label(warn, format!("{} {}", tr("Уточнить данные", "Check ratings or feeds"), report.missing.len()));
            }
        });
        ui.weak(tr(
            "В стойке каждый прибор учтён один раз. A/B — полная нагрузка на каждом ИБП при отказе второго ввода.",
            "Rack totals count each load once. A/B assumes each UPS carries the full load if the other feed fails.",
        ));
        ui.separator();
        let mut placed = rack::members(&m, host).collect::<Vec<_>>();
        placed.retain(|(id, c, ..)| {
            loads::is_ups(c)
                || (rack::power::output_count(&c.family) == 0 && net.on(*id).any(|p| !p.output))
                || sks::device(&m, *id).is_some_and(|d| d.category == Category::NetworkSwitch)
        });
        placed.sort_by_key(|v| (!loads::is_ups(v.1), std::cmp::Reverse(v.3)));
        if edits.ups.as_ref().is_some_and(|edit| !placed.iter().any(|(id, c, ..)| m.guid(*id) == edit.device && loads::is_ups(c))) {
            edits.ups = None;
        }
        edits.demands.retain(|guid, _| placed.iter().any(|(id, c, ..)| m.guid(*id) == *guid && !loads::is_ups(c)));
        egui::ScrollArea::vertical().id_salt("ups-loads").max_height(475.).show(ui, |ui| {
            if placed.is_empty() {
                ui.label(tr("Добавьте ИБП или прибор с вводом питания.", "Add a UPS or a device with an AC input."));
            }
            for v in &report.poe.unmatched {
                ui.colored_label(
                    warn,
                    format!(
                        "PoE · {} №{} → {} №{} / {:02} · {}",
                        tr("камера", "camera"),
                        v.camera,
                        tr("панель", "panel"),
                        v.panel.device,
                        v.panel.port,
                        tr("нет патч-корда к коммутатору", "no link to a switch"),
                    ),
                );
            }
            for (id, c, _, slot, _) in placed {
                let device = m.guid(id);
                let old = c.rack_rating.as_ref();
                ui.push_id(device, |ui| {
                    let current = loads::watts(&m, c);
                    let conf = old.and_then(|r| r.poe.as_ref());
                    let switch = sks::device(&m, id).filter(|d| d.category == Category::NetworkSwitch);
                    let load = report.ups.iter().find(|l| l.device == id);
                    ui.horizontal_wrapped(|ui| {
                        ui.monospace(format!("U{slot:02}"));
                        ui.strong(title(id, c));
                        if load.is_none() {
                            if !net.on(id).any(|p| !p.output && p.peer.is_some()) {
                                ui.weak(tr("Не подключён", "Disconnected"));
                            }
                            if conf.is_none() && current.is_none() {
                                ui.colored_label(warn, tr("Нет мощности", "Missing watts"));
                            } else if conf.is_none() && old.is_none() {
                                ui.weak(tr("Из паспорта", "From type"));
                            }
                        }
                    });
                    if let Some(load) = load {
                        ups_result(ui, load, old, ru);
                        if let Some(edit) = &mut edits.ups
                            && edit.device == device
                        {
                            if edit.saved.as_ref() != old {
                                edit.saved = old.cloned();
                                edit.fields = UpsFields::from_rating(old);
                            }
                            let (args, close) = edit.show(ui, id, ru);
                            if close || args.is_some_and(|p| self.run("rack_rating", p).is_some()) {
                                edits.ups = None;
                            }
                        } else if ui
                            .add_enabled(edits.ups.is_none(), Button::new(tr("Параметры ИБП…", "UPS settings…")))
                            .on_disabled_hover_text(tr("Примените или отмените открытые правки.", "Apply or cancel the open edit first."))
                            .clicked()
                        {
                            edits.ups = Some(UpsEdit { device, saved: old.cloned(), fields: UpsFields::from_rating(old) });
                        }
                    } else if conf.is_none() && net.on(id).any(|p| !p.output) {
                        let saved = current.unwrap_or_default();
                        let mut demand = edits.demands.get(&device).filter(|(base, _)| *base == current).map_or(saved, |(_, value)| *value);
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(34.);
                            ui.label(tr("Потребление", "Demand"));
                            ui.add(DragValue::new(&mut demand).range(0.0..=1e9).speed(0.1).suffix(format!(" {unit}")));
                            let changed = demand != saved;
                            let apply = ui.add_enabled(changed && demand >= 0.001, Button::new(tr("Применить", "Apply"))).clicked();
                            let reset = old.is_some() && ui.button(tr("Сбросить", "Reset")).clicked();
                            let cancel = changed && ui.button(tr("Отмена", "Cancel")).clicked();
                            let done = (apply || reset)
                                && self
                                    .run(
                                        "rack_rating",
                                        if reset { json!({"device":id,"reset":true}) } else { json!({"device":id,"watts":demand}) },
                                    )
                                    .is_some();
                            if changed && !cancel && !done {
                                edits.demands.insert(device, (current, demand));
                            } else {
                                edits.demands.remove(&device);
                            }
                        });
                    }
                    if let Some(switch) = switch {
                        if let Some(status) = report.poe.switches.get(&id) {
                            if let Some(settings) = conf {
                                let base = settings.base_w.map_or_else(|| "—".into(), |w| w.to_string());
                                ui.weak(format!(
                                    "{} {base} {unit} · {} {} %",
                                    tr("Без PoE", "Base load"),
                                    tr("Потери", "Losses"),
                                    settings.loss_percent
                                ));
                            }
                            poe::show_switch(ui, status, ru);
                        }
                        self.edit_poe(ui, id, switch.ports, conf, ru);
                    }
                    ui.separator();
                });
            }
        });
        if self.status.error {
            ui.colored_label(ui.visuals().error_fg_color, &self.status.text);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ups_curve_needs_complete_points_in_passport_order() {
        let mut fields = UpsFields::from_rating(None);
        fields.watts = "500".into();
        fields.runtime = RuntimeDraft::blank_curve();
        assert!(fields.rating(false).is_err());
        fields.runtime = RuntimeDraft::Curve([["100".into(), "60,5".into()], ["500".into(), "15".into()]].into());
        fields.required = "30".into();
        let rating = fields.rating(false).expect("complete passport");
        assert_eq!(rating.usable_wh, None);
        assert_eq!(rating.curve, [[100., 60.5], [500., 15.]]);
        assert_eq!(rating.required_minutes, Some(30.));
        fields.required.clear();
        if let RuntimeDraft::Curve(points) = &mut fields.runtime {
            points.swap(0, 1);
        }
        assert!(fields.rating(false).is_err());
    }
}
