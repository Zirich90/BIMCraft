//! Nonmodal live SKS tables. The XLSX and the UI use the same cells.

use crate::{
    BimApp,
    lang::{self, t},
};
use bimcraft_core::{
    ids::{Guid, Id},
    low_voltage::sks_reports::{self, Report},
    schedule::Table,
};
use bimcraft_i18n::msg;
use egui::{Button, Context, Label, RichText, ScrollArea};
use serde_json::json;

const WINDOW: &str = "sks-reports";
type Snapshot = Result<(Report, Table), String>;

pub(crate) struct ReportsWindow {
    project: u64,
    cabinet: Option<Guid>,
    cache: Option<(Guid, bool, Snapshot)>,
}

impl BimApp {
    pub(crate) fn open_sks_reports(&mut self, cabinet: Option<Id>) {
        let m = &self.session.model;
        self.sks_reports = Some(ReportsWindow { project: m.uid, cabinet: cabinet.map(|id| m.guid(id)), cache: None });
    }

    pub(crate) fn sks_reports_window(&mut self, ctx: &Context) {
        let Some(mut state) = self.sks_reports.take() else { return };
        if state.project != self.session.model.uid {
            return;
        }
        if state.cache.is_none() {
            ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, egui::Id::new(WINDOW)));
        }
        let russian = lang::get() == lang::Lang::Russian;
        let revision = self.session.revision();
        let model = &self.session.model;
        if state.cache.as_ref().is_none_or(|(rev, ru, _)| (*rev, *ru) != (revision, russian)) {
            let report = match state.cabinet {
                Some(g) => model
                    .elements
                    .id(g)
                    .ok_or_else(|| t(msg!("Cabinet is no longer available")).to_owned())
                    .and_then(|id| sks_reports::commutation(model, id).map(Report::Commutation)),
                None => sks_reports::journal(model).map(Report::Journal),
            };
            state.cache = Some((
                revision,
                russian,
                report.map(|report| {
                    let table = report.table(russian);
                    (report, table)
                }),
            ));
        }
        let Some((_, _, report)) = &state.cache else { return };
        let title = match state.cabinet {
            Some(g) => {
                format!("{} · №{}", t(msg!("Rack Patching Table")), model.elements.id(g).map_or_else(|| "—".into(), |id| id.to_string()))
            }
            None => t(msg!("SKS Cable Journal")).to_owned(),
        };
        let mut open = true;
        let mut export = false;
        let mut journal = false;
        let mut trace = None;
        let bounds = ctx.content_rect();
        let focus = self.interface == crate::settings::Interface::Engineer;
        let left = if focus { (bounds.width() - 875.).clamp(24., 445.) } else { 24. };
        let top = if focus && left < 430. { (bounds.height() * 0.42).clamp(120., 350.) } else { 120. };
        let width = (bounds.width() - left - 24.).max(220.);
        egui::Window::new(title)
            .id(egui::Id::new(WINDOW))
            .open(&mut open)
            .collapsible(false)
            .default_width(width.min(1030.))
            .max_width((bounds.width() - 36.).max(220.))
            .default_pos(bounds.left_top() + egui::vec2(left, top))
            .show(ctx, |ui| {
                let (report, table) = match report {
                    Ok(data) => data,
                    Err(err) => {
                        ui.weak(err);
                        return;
                    }
                };
                ui.horizontal_wrapped(|ui| {
                    ui.weak(format!("{} · {}", t(msg!("Rows")), table.rows.len()));
                    if state.cabinet.is_some() {
                        journal = ui.button(t(msg!("SKS Cable Journal"))).clicked();
                    }
                    export = ui.button(t(msg!("Export XLSX"))).clicked();
                });
                ui.separator();
                if table.rows.is_empty() {
                    ui.weak(t(msg!("No rows to show")));
                    return;
                }
                let widths: &[f32] = match report {
                    Report::Journal(_) => &[115., 72., 145., 150., 131., 131., 128., 88.],
                    Report::Commutation(_) => &[107., 119., 154., 155., 150., 96., 138.],
                };
                let row_height = ui.spacing().interact_size.y;
                ScrollArea::horizontal().max_width(ui.available_width()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (col, width) in table.columns.iter().zip(widths) {
                            ui.add_sized([*width, row_height], Label::new(RichText::new(&col.heading).strong()).truncate())
                                .on_hover_text(&col.heading);
                        }
                    });
                    ScrollArea::vertical().max_height((bounds.height() * 0.54).min(bounds.height() - top - 120.).max(110.)).show_rows(
                        ui,
                        row_height,
                        table.rows.len(),
                        |ui, range| {
                            for row in range {
                                ui.horizontal(|ui| {
                                    for (col, (value, width)) in table.rows[row].iter().zip(widths).enumerate() {
                                        let text = if let Some(text) = value.as_str() {
                                            text.to_owned()
                                        } else if value.is_null() {
                                            "—".to_owned()
                                        } else {
                                            value.as_f64().map_or_else(|| value.to_string(), |n| n.to_string())
                                        };
                                        if let Some(port) = report.trace_port(row, col) {
                                            let link = RichText::new(&text).color(ui.visuals().hyperlink_color);
                                            let tip = format!("{text} · №{} | {}", port.device, t(msg!("Trace Structured Cabling")));
                                            if ui
                                                .add_sized([*width, row_height], Button::new(link).frame(false).truncate())
                                                .on_hover_text(tip)
                                                .clicked()
                                            {
                                                trace = Some(port);
                                            }
                                        } else {
                                            ui.add_sized([*width, row_height], Label::new(&text).truncate()).on_hover_text(&text);
                                        }
                                    }
                                });
                            }
                        },
                    );
                });
            });

        if let Some(port) = trace {
            self.open_sks_trace(port);
            ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, egui::Id::new(super::TRACE_WINDOW)));
        }
        if export {
            let (command, filename) =
                if state.cabinet.is_some() { ("sks_commutation", "rack-patching.xlsx") } else { ("sks_journal", "sks-journal.xlsx") };
            let (project, cabinet) = (state.project, state.cabinet);
            let dialog = rfd::AsyncFileDialog::new().add_filter("XLSX", &["xlsx"]).set_file_name(filename);
            self.ask_file(ctx, dialog, true, move |app, mut path| {
                if app.session.model.uid != project {
                    return;
                }
                if path.extension().is_none() {
                    path.set_extension("xlsx");
                }
                let mut params = json!({"path":path,"lang":if russian {"ru"} else {"en"}});
                if let Some(cabinet) = cabinet {
                    params["cabinet"] = json!(cabinet);
                }
                app.run(command, params);
            });
        }
        if journal {
            self.open_sks_reports(None);
        } else if open {
            self.sks_reports = Some(state);
        }
    }
}
