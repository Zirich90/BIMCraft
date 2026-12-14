//! Present consequences of commands run on a detached project, never on the live undo stack.
use crate::{BimApp, Sheet, Tool, lang::t, low_voltage_ui::metres, popup};
use bimcraft_core::{
    engine::Session,
    geom::P2,
    low_voltage::{carrier_edit::capacity_used, load::connected_load},
    model::{Element, Guid, Id, Model},
};
use bimcraft_i18n::msg;
use egui::{Button, Context, Ui};
use serde_json::Value;
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct Impact {
    pub rows: Vec<String>,
    pub warnings: Vec<String>,
}

fn number(n: f64) -> String {
    let s = format!("{n:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if crate::lang::get() == crate::lang::Lang::Russian { s.replace('.', ",") } else { s.to_owned() }
}

fn value(n: Option<f64>, format: impl FnOnce(f64) -> String) -> String {
    n.map_or_else(|| t(msg!("Unknown")).into(), format)
}

pub(crate) fn heading(ui: &mut Ui) {
    ui.separator();
    ui.strong(t(msg!("Before applying")));
}

impl Impact {
    pub fn show(&self, ui: &mut Ui) {
        heading(ui);
        for row in &self.rows {
            ui.label(row);
        }
        for row in &self.warnings {
            ui.colored_label(ui.visuals().warn_fg_color, row);
        }
    }

    pub fn length(&mut self, label: &str, before: Option<f64>, after: Option<f64>) {
        self.rows.push(format!("{} · {} → {}", t(label), value(before, metres), value(after, metres)));
    }

    pub fn ports(&mut self, before: &Model, after: &Model, terminals: [Guid; 2]) {
        let name = |guid| {
            let Some(Element::ElectricalTerminal(port)) = before.elements.get(guid) else { return None };
            let id = before.elements.id(port.device)?;
            let device = match before.elements.get(port.device) {
                Some(Element::Component(c)) => t(&c.family),
                _ => "",
            };
            Some((port, format!("{device} #{id} · {}", port.name)))
        };
        let [Some((a, source)), Some((b, target))] = terminals.map(name) else { return };
        self.rows.push(format!("{source} → {target}"));
        // A link can be drawn from the input back to the supply.
        let index = usize::from(a.output == Some(false) || b.output == Some(true));
        let port = [a, b][index];
        let old = connected_load(before, terminals[index]);
        let new = connected_load(after, terminals[index]);
        let total = |v: &bimcraft_core::low_voltage::load::Load| v.missing.is_empty().then_some(v.known);
        self.rows.push(format!("{} · {} → {}", t(msg!("Load (mA)")), value(total(&old), number), value(total(&new), number)));
        for id in new.missing.iter().filter_map(|&id| after.elements.id(id)) {
            self.warnings.push(format!("{} · #{id}", t(msg!("Missing current"))));
        }
        if port.limit_ma.is_some_and(|limit| new.known > limit) {
            self.warnings.push(format!("{} · {}", t(msg!("Overload")), port.name));
        }
    }

    pub fn carrier(&mut self, id: Id, before: &Model, after: &Model) {
        let fill = |m: &Model| {
            let Element::CableCarrier(host) = m.elements.get(id)? else { return None };
            let area = m.carrier_sections().get(&m.guid(id)).copied().unwrap_or_default();
            capacity_used(m, id, area, &host.type_name).ok()
        };
        let percent = |n| format!("{} %", number(n));
        self.rows.push(format!("{} #{id} · {}", t(msg!("Cable Carrier")), t(msg!("Capacity used before and after"))));
        self.rows.push(format!("{} → {}", value(fill(before), percent), value(fill(after), percent)));
    }
}

pub(crate) fn conflict_label(error: &str) -> &str {
    if error.ends_with("Check fire protection and other circuits separately before sharing this carrier.") {
        t(msg!("Sharing this carrier is not permitted"))
    } else if error.contains("compartment") && error.contains("cable envelope does not fit its usable section") {
        t(msg!("The cable does not fit the selected compartment."))
    } else if error.contains("compartment") && error.contains("separation conflict") {
        t(msg!("The selected compartment does not allow this system."))
    } else if error.contains("available section") || error.contains("no longer fits") || error.contains("not fit") {
        t(msg!("Insufficient carrier capacity"))
    } else if error.contains("incompatible") {
        t(msg!("Incompatible"))
    } else {
        t(error)
    }
}

pub(crate) fn blocked(ui: &mut Ui, error: &str) {
    ui.colored_label(ui.visuals().error_fg_color, conflict_label(error)).on_hover_text(error);
}

// Sum actual spatial segments and drops, with the same per-segment reserve rule as the materials takeoff.
pub(crate) fn length(m: &Model, ids: impl IntoIterator<Item = Id>, reserve: bool) -> Option<f64> {
    let mut total = 0.;
    for id in ids {
        let e = m.elements.get(id)?;
        let w = e.run()?;
        let r = if !reserve {
            0.
        } else {
            match &w.feeder {
                Some(f) => m.elements.get(f.wire)?.run()?.reserve,
                None => w.reserve,
            }
        };
        total += m.run_geom(e)?.length() * (1. + r / 100.);
    }
    Some(total)
}

pub(crate) fn ids(result: &Value) -> impl Iterator<Item = Id> + '_ {
    result["ids"].as_array().into_iter().flatten().filter_map(Value::as_u64)
}

impl BimApp {
    fn trial_session(&mut self) -> Session {
        self.made_in();
        let mut trial = Session::new();
        trial.model = self.session.model.clone();
        trial.phase = self.session.phase.clone();
        trial.option = self.session.option.clone();
        trial
    }

    pub(crate) fn preview_commands(&mut self, commands: &[(&str, Value)]) -> Result<Arc<Model>, String> {
        let mut trial = self.trial_session();
        for (command, request) in commands {
            trial.execute(command, request)?;
        }
        Ok(trial.model)
    }

    pub(crate) fn preview_command(&mut self, command: &str, request: &Value) -> Result<(Arc<Model>, Value), String> {
        let mut trial = self.trial_session();
        let result = trial.execute(command, request)?;
        Ok((trial.model, result))
    }
}

pub(crate) struct Connection {
    request: Value,
    project: u64,
    revision: Guid,
    selection: Vec<Id>,
    sheet: Sheet,
    tool: Tool,
    end: (Guid, f64),
    at: P2,
    report: Result<Impact, String>,
    refreshed: bool,
}

impl BimApp {
    fn connection_impact(&mut self, request: &Value) -> Result<Impact, String> {
        let (after, result) = self.preview_command("wire", request)?;
        let before = &self.session.model;
        let mut report = Impact::default();
        // A direct wire returns its primary segments; dynamic drops have their own IDs.
        let primary = ids(&result).map(|id| after.guid(id)).collect::<Vec<_>>();
        report.length(
            msg!("Length"),
            Some(0.),
            length(
                &after,
                after.elements.with_guids().filter_map(|(id, guid, e)| {
                    let w = e.run()?;
                    primary.contains(&w.feeder.as_ref().map_or(guid, |f| f.wire)).then_some(id)
                }),
                false,
            ),
        );
        if let [Some(a), Some(b)] =
            ["start_connection", "end_connection"].map(|side| request[side]["terminal"].as_str().and_then(Guid::parse))
        {
            report.ports(before, &after, [a, b]);
        }
        Ok(report)
    }

    pub(crate) fn review_connection(&mut self, request: Value, end: (Guid, f64), at: P2) {
        self.connection_preview = Some(Connection {
            report: self.connection_impact(&request),
            request,
            project: self.session.model.uid,
            revision: self.session.revision(),
            selection: self.selection.clone(),
            sheet: self.sheet,
            tool: self.tool.clone(),
            end,
            at,
            refreshed: false,
        });
    }

    pub(crate) fn connection_preview_window(&mut self, ctx: &Context) {
        let Some(mut view) = self.connection_preview.take() else { return };
        if self.session.model.uid != view.project || self.sheet != view.sheet || self.selection != view.selection || self.tool != view.tool
        {
            return;
        }
        let revision = self.session.revision();
        let changed = revision != view.revision;
        if changed {
            view.revision = revision;
            view.report = self.connection_impact(&view.request);
            view.refreshed = true;
            ctx.request_repaint();
        }
        let mut apply = false;
        let mut cancel = false;
        let modal = popup::Modal::new(egui::Id::new("direct-cable-preview"), t(msg!("Connect devices"))).width(460.).show(ctx, |ui| {
            popup::body(ui, |ui| {
                if view.refreshed {
                    ui.weak(t(msg!("The project changed. Review the updated preview.")));
                }
                match &view.report {
                    Ok(report) => report.show(ui),
                    Err(error) => blocked(ui, error),
                }
            });
            popup::footer(ui, |ui| {
                ui.horizontal(|ui| {
                    apply = ui.add_enabled(!changed && view.report.is_ok(), Button::new(t(msg!("Place cable")))).clicked();
                    cancel = ui.button(t(msg!("Cancel"))).clicked();
                });
            });
        });
        if apply {
            if self.run("wire", view.request.clone()).is_some() {
                self.advance_connected_run(view.end, view.at);
                return;
            }
            view.report = Err(self.status.text.clone());
        }
        if !cancel && !modal.should_close() {
            self.connection_preview = Some(view);
        }
    }
}
