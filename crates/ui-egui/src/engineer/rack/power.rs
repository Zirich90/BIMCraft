//! The power view uses the same mounted instances and terminals as the model.
use super::{BimApp, Draft, Guid, Ui, rack, title};
use bimcraft_core::{
    family::Category,
    low_voltage::rack::power::{Circuit, Port},
};
use egui::{Button, Color32, RichText};
use serde_json::json;
const ACTIVE: Color32 = Color32::from_rgb(101, 202, 175);
const WARN: Color32 = Color32::from_rgb(247, 188, 93);
fn status(code: &str, ru: bool) -> (&'static str, Color32) {
    let (a, b, color) = match code {
        "ups" => ("Через ИБП", "Via UPS", ACTIVE),
        "separate_ups" => ("Разные ИБП", "Separate UPS units", ACTIVE),
        "common_source" => ("Общий источник A/B", "Shared supply", WARN),
        "two_feeds" => ("Два пути питания", "Two paths", Color32::LIGHT_BLUE),
        "single" => ("Один источник", "One supply", Color32::LIGHT_BLUE),
        "unfed" => ("Нет ввода на PDU", "PDU input missing", WARN),
        "unverified" => ("Проверить ввод", "Check input", WARN),
        _ => ("Нет подключения", "Not connected", WARN),
    };
    (if ru { a } else { b }, color)
}
impl BimApp {
    pub(super) fn rack_power_ui(&mut self, ui: &mut Ui, host: Guid, draft: &mut Draft, ru: bool) {
        let m = self.session.model.clone();
        let net = Circuit::read(&m);
        let mut placed = rack::members(&m, host).collect::<Vec<_>>();
        placed.sort_by_key(|r| std::cmp::Reverse(r.3));
        let selected = draft.ac.and_then(|g| net.ports.get(&m.elements.id(g)?)).filter(|p| placed.iter().any(|v| v.0 == p.device));
        let describe = |p: &Port| format!("№{} · {}", p.device, p.name);
        ui.horizontal(|ui| {
            if let Some(p) = selected {
                ui.strong(describe(p));
                if let Some(peer) = p.peer.and_then(|id| net.ports.get(&id)) {
                    ui.colored_label(ACTIVE, format!(" ↔ {}", describe(peer)));
                    if let Some(cable) = p.cable
                        && placed.iter().any(|v| v.0 == peer.device)
                        && ui.button(if ru { "Отключить" } else { "Disconnect" }).clicked()
                    {
                        self.run("delete", json!({"ids":[cable]}));
                        draft.ac = None;
                    }
                } else if !p.busy {
                    ui.label(if ru { "Выберите парный разъём" } else { "Choose the other end" });
                    if !p.output && ui.button(if ru { "Удалить свободный ввод" } else { "Remove unused input" }).clicked()
                    {
                        self.run("delete", json!({"ids":[p.id]}));
                        draft.ac = None;
                    }
                } else {
                    ui.label(if ru { "Занят в модели" } else { "Connected in model" });
                }
                if ui.button(if ru { "Отмена" } else { "Cancel" }).clicked() {
                    draft.ac = None;
                }
            } else {
                ui.label(if ru {
                    "Выберите выход ИБП или PDU и ввод прибора. Нажмите занятый порт для проверки связи."
                } else {
                    "Select a UPS or PDU output and an equipment input. Click a busy jack to inspect its connection."
                });
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt("ac-jacks").max_height(465.).show(ui, |ui| {
            for (id, c, _, slot, _) in placed.iter().copied() {
                let ports = net.on(id).collect::<Vec<_>>();
                if ports.is_empty()
                    && (rack::organizer::is_guide(&c.family)
                        || m.families.get(&c.family).is_some_and(|f| f.category == Category::PatchPanel))
                {
                    continue;
                }
                ui.push_id(id, |ui| {
                    let count = ports.iter().filter(|p| !p.output).count();
                    let sources = ports.len() - count;
                    ui.horizontal(|ui| {
                        ui.monospace(format!("U{slot:02}"));
                        ui.strong(title(id, c));
                        if count > 0 {
                            let code = net.status(&m, id);
                            let (text, color) = if code == "unconnected" && rack::power::output_count(&c.family) > 0 {
                                (if ru { "Ввод не подключён" } else { "Input not connected" }, WARN)
                            } else {
                                status(code, ru)
                            };
                            ui.colored_label(color, text);
                        }
                        if sources > 0 {
                            let used = ports.iter().filter(|p| p.output && p.busy).count();
                            ui.weak(format!("{used} / {sources}"));
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(34.);
                        for port in &ports {
                            let pair = selected
                                .filter(|a| a.output != port.output && !a.busy && !port.busy)
                                .map(|a| if a.output { (a, *port) } else { (*port, a) });
                            let invalid = pair.and_then(|(a, b)| net.valid_pair(a, b).err());
                            let related = selected.is_some_and(|a| a.id == port.id || a.peer == Some(port.id));
                            let name = if port.output { port.name.strip_prefix("OUT ").unwrap_or(&port.name) } else { &port.name };
                            let text = RichText::new(name).monospace().color(if port.busy {
                                ACTIVE
                            } else if port.output {
                                Color32::LIGHT_BLUE
                            } else {
                                WARN
                            });
                            let button = Button::new(text).selected(related).min_size(egui::vec2(47., 28.));
                            let response = ui.add_enabled(invalid.is_none(), button);
                            if response.clicked() {
                                if let Some((from, to)) = pair {
                                    if self.run("rack_supply", json!({"from":from.id,"to":to.id})).is_some() {
                                        draft.ac = None;
                                    }
                                } else {
                                    draft.ac = (draft.ac != Some(m.guid(port.id))).then(|| m.guid(port.id));
                                }
                            }
                            if let Some(why) = invalid {
                                response.on_disabled_hover_text(why);
                            } else if let Some(other) = port.peer.and_then(|i| net.ports.get(&i)) {
                                response.on_hover_text(describe(other));
                            }
                        }
                        if count < 2 && rack::power::output_count(&c.family) == 0 {
                            let spare =
                                count > 0 && !ports.iter().any(|p| !p.output && matches!(p.name.as_str(), "B" | "Ввод B" | "Input B"));
                            let name = match (ru, spare) {
                                (true, false) => "Ввод A",
                                (true, true) => "Ввод B",
                                (false, false) => "Input A",
                                (false, true) => "Input B",
                            };
                            if ui
                                .button(format!("+ {name}"))
                                .on_hover_text(if ru {
                                    "Добавить только при наличии физического ввода на приборе"
                                } else {
                                    "Only add an inlet that exists on the device"
                                })
                                .clicked()
                            {
                                self.run(
                                    "electrical_terminal",
                                    json!({"device":id,"name":name,"system":"power","purpose":"ac","output":false}),
                                );
                            }
                        }
                        for port in ports.iter().filter(|p| !p.output) {
                            if let Some(peer) = port.peer.and_then(|i| net.ports.get(&i)) {
                                ui.weak(format!("{} ← {}", port.name, describe(peer)));
                            }
                        }
                    });
                    ui.separator();
                });
            }
        });
        ui.weak(if ru {
            "Разные ИБП показывают пути в модели. Проверьте их внешние вводы и автономность отдельно."
        } else {
            "Separate UPS units describe modeled paths. Check incoming supplies and runtime separately."
        });
        if self.status.error {
            ui.colored_label(ui.visuals().error_fg_color, &self.status.text);
        }
    }
}
