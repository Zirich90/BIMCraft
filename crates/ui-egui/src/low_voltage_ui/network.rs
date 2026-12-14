//! Review cable ownership without changing older projects on open.
use crate::{BimApp, Sheet, lang::t};
use bimcraft_core::{ids::Guid, low_voltage::network};
use bimcraft_i18n::msg;
use serde_json::{Value, json};

#[derive(Default)]
pub(crate) struct NetworkPanel {
    revision: Option<Guid>,
    report: Value,
    issues_only: bool,
}

pub(crate) fn metres(mm: f64) -> String {
    let value = format!("{:.3}", mm / 1000.);
    if crate::lang::get() == crate::lang::Lang::Russian { format!("{} м", value.replace('.', ",")) } else { format!("{value} m") }
}

pub(crate) fn status(key: &str) -> &'static str {
    t(match key {
        "automatic" => msg!("Automatic"),
        "manual" => msg!("Assigned line"),
        "ready" => msg!("Ready to assign"),
        "unnamed" => msg!("Select terminal"),
        "open" => msg!("Open end"),
        "port" => msg!("Check terminal assignment"),
        "source" => msg!("Check source port"),
        "system" => msg!("Check cable system"),
        "junction" => msg!("Check branch"),
        "multiple" => msg!("Multiple lines"),
        "manual_link" => msg!("Check existing line"),
        _ => msg!("Review connection"),
    })
}

impl BimApp {
    pub(crate) fn cable_network_window(&mut self, ctx: &egui::Context) {
        let Some(mut panel) = self.cable_network.take() else { return };
        let revision = self.session.revision();
        if panel.revision != Some(revision) {
            panel.report = network::report(&self.session.model);
            panel.revision = Some(revision);
        }
        let mut open = true;
        egui::Window::new(t(msg!("Cable network"))).id(egui::Id::new("cable-network")).open(&mut open).default_size([820., 360.]).show(
            ctx,
            |ui| {
                let data = &panel.report;
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("{} · {}", t(msg!("Outside cable journal")), data["unassigned"]));
                    ui.checkbox(&mut panel.issues_only, t(msg!("Issues only")));
                    if data["ready"].as_u64().is_some_and(|v| v > 0)
                        && ui.button(format!("{} ({})", t(msg!("Assign ready routes")), data["ready"])).clicked()
                    {
                        self.run("electrical_network", json!({"apply":true}));
                    }
                });
                ui.separator();
                let Some(rows) = data["rows"].as_array() else { return };
                let shown: Vec<_> =
                    rows.iter().filter(|r| !panel.issues_only || !(r["status"] == "manual" || r["status"] == "automatic")).collect();
                if shown.is_empty() {
                    ui.weak(t(msg!("No matching routes")));
                    return;
                }
                ui.horizontal(|ui| {
                    for (width, label) in [
                        (130., msg!("Cable")),
                        (106., msg!("System")),
                        (82., msg!("Length")),
                        (202., msg!("Status")),
                        (220., msg!("Connections")),
                    ] {
                        ui.add_sized([width, 20.], egui::Label::new(egui::RichText::new(t(label)).strong()).truncate());
                    }
                });
                egui::ScrollArea::both().show_rows(ui, ui.spacing().interact_size.y, shown.len(), |ui, range| {
                    for row in &shown[range] {
                        let Some(id) = row["wire"].as_u64() else { continue };
                        let line = row["mark"].as_str().filter(|v| !v.is_empty());
                        let m = &self.session.model;
                        let mark = crate::engineer::carriers::cable_mark(m, m.guid(id)).or(line);
                        let label = mark.map_or_else(|| format!("#{id}"), |mark| format!("#{id} {mark}"));
                        let ports = row["ports"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|p| format!("#{} · {}", p["device"], p["name"].as_str().unwrap_or("")))
                            .collect::<Vec<_>>()
                            .join(" ↔ ");
                        ui.horizontal(|ui| {
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                            let link = ui.add_sized([130., 20.], egui::Link::new(&label)).on_hover_ui(|ui| {
                                ui.label(&label);
                                if let Some(name) = line {
                                    ui.label(crate::lang::tf(msg!("Line {}"), &[name]));
                                }
                            });
                            if link.clicked()
                                && let Some(w) = self.session.model.run_of(id)
                                && let Some(level) = self.session.model.elements.id(w.level)
                            {
                                self.selection = vec![id];
                                if self.sheet == Sheet::View3D && self.interface == crate::settings::Interface::Engineer {
                                    self.act(crate::context::Action::SelectWireRoute);
                                    self.frame_current();
                                } else {
                                    self.open_sheet(Sheet::Plan(level));
                                    self.selection = vec![id];
                                }
                            }
                            let sys = row["system"].as_str().unwrap_or("");
                            let name = match sys {
                                "power" => t(msg!("AC supply")),
                                "dc" => t(msg!("DC supply")),
                                _ => bimcraft_core::low_voltage::systems::System::named(sys).map_or(sys, |p| t(super::profile_label(p))),
                            };
                            ui.add_sized([106., 20.], egui::Label::new(name).truncate()).on_hover_text(name);
                            ui.add_sized([82., 20.], egui::Label::new(metres(row["total_mm"].as_f64().unwrap_or_default())).truncate())
                                .on_hover_text(format!(
                                    "{} + {} %",
                                    metres(row["length_mm"].as_f64().unwrap_or_default()),
                                    row["reserve_percent"]
                                ));
                            ui.add_sized([202., 20.], egui::Label::new(status(row["status"].as_str().unwrap_or(""))).truncate());
                            ui.add_sized([220., 20.], egui::Label::new(&ports).truncate()).on_hover_text(&ports);
                        });
                    }
                });
            },
        );
        if open {
            self.cable_network = Some(panel);
        }
    }
}
