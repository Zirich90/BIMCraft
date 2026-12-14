//! Modal draft for assigning SPS line addresses.

use crate::{
    BimApp,
    lang::{t, tf},
    popup,
};
use bimcraft_core::{
    ids::{Guid, Id},
    low_voltage::addresses::{self, Address, MAX_ADDRESS, Plan, PlanError, Settings},
    model::{Element, MAX_POINTS, Model},
};
use bimcraft_i18n::msg;
use egui::{Button, ComboBox, Context, DragValue, Label, ScrollArea, TextEdit, Ui};
use serde_json::json;
use std::collections::BTreeMap;

pub(super) struct AddressWindow {
    line: Option<Id>,
    settings: Settings,
    reservations: String,
    plan: Option<Plan>,
    refreshed: bool,
    status: Option<(String, bool)>,
    revision: Guid,
    other_primary: BTreeMap<Guid, Id>,
}

impl AddressWindow {
    pub(super) fn open(app: &mut BimApp, selected: &[Guid], preferred: Option<Id>) -> Self {
        let revision = app.session.revision();
        let model = &app.session.model;
        let matching = preferred
            .filter(|&p| lines(model).any(|(id, _)| id == p))
            .or_else(|| lines(model).find(|(_, line)| line.members().any(|g| selected.contains(&g))).map(|(id, _)| id));
        let mut state = Self {
            line: None,
            settings: Settings::default(),
            reservations: String::new(),
            plan: None,
            refreshed: false,
            status: None,
            revision,
            other_primary: BTreeMap::new(),
        };
        state.load(model, matching.or_else(|| lines(model).next().map(|(id, _)| id)));
        state
    }

    fn load(&mut self, model: &Model, id: Option<Id>) {
        self.line = id;
        self.settings = id
            .and_then(|id| addresses::line(model, id))
            .and_then(|line| line.addressing.as_ref())
            .map(|data| data.settings.clone())
            .unwrap_or_default();
        self.reservations = self
            .settings
            .reserved
            .iter()
            .map(|[a, b]| if a == b { a.to_string() } else { format!("{a}-{b}") })
            .collect::<Vec<_>>()
            .join(", ");
        self.other_primary = lines(model)
            .filter(|(other, _)| Some(*other) != id)
            .flat_map(|(id, line)| {
                line.addressing.iter().flat_map(move |data| data.settings.primary.iter().map(move |&device| (device, id)))
            })
            .collect();
        self.plan = None;
        self.refresh(model);
    }

    fn refresh(&mut self, model: &Model) {
        self.status = None;
        self.refreshed = false;
        let Some(id) = self.line else { return };
        let result = parse_reservations(&self.reservations).and_then(|reserved| {
            self.settings.reserved = reserved;
            addresses::plan(model, id, self.settings.clone()).map_err(plan_error)
        });
        match result {
            Ok(plan) => {
                self.plan = Some(plan);
                self.refreshed = true;
            }
            Err(err) => self.status = Some((err, true)),
        }
    }

    pub(super) fn show(&mut self, app: &mut BimApp, ctx: &Context) -> bool {
        let revision = app.session.revision();
        let model = &app.session.model;
        if self.revision != revision {
            self.revision = revision;
            let line = self.line.filter(|&id| addresses::line(model, id).is_some()).or_else(|| lines(model).next().map(|(id, _)| id));
            self.load(model, line);
            self.status = Some((t(msg!("The project changed. The line settings were reloaded.")).into(), true));
        }
        let mut chosen = self.line;
        let mut preview = false;
        let mut apply = false;
        let mut back = false;
        let width = (ctx.content_rect().width() - 56.).clamp(540., 925.);
        let modal = popup::Modal::new(egui::Id::new("sps-line-addresses"), t(msg!("SPS Line Addresses"))).width(width).show(ctx, |ui| {
            popup::body(ui, |ui| {
                if let Some(id) = self.line
                    && let Some(line) = addresses::line(model, id)
                {
                    let source = |line: &bimcraft_core::model::ElectricalLine| model.elements.id(line.source);
                    let label = |id, line: &bimcraft_core::model::ElectricalLine| {
                        let shape = if line.ring_to.is_some() { t(msg!("Ring line")) } else { t(msg!("Radial line")) };
                        let panel = source(line).map_or_else(|| "—".to_owned(), |id| format!("#{id}"));
                        format!("#{id} · {} {panel} · {shape}", t(msg!("Line source")))
                    };
                    ui.horizontal(|ui| {
                        ui.strong(t(msg!("SPS line")));
                        ComboBox::from_id_salt("sps-line").selected_text(label(id, line)).show_ui(ui, |ui| {
                            for (id, line) in lines(model) {
                                ui.selectable_value(&mut chosen, Some(id), label(id, line));
                            }
                        });
                    });
                    self.form(ui);
                } else {
                    ui.label(t(msg!("No SPS electrical lines in this project.")));
                }
            });
            popup::footer(ui, |ui| {
                ui.horizontal(|ui| {
                    preview = ui.add_enabled(self.line.is_some(), Button::new(t(msg!("Preview")))).clicked();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        back = ui.button(t(msg!("Back to Marking"))).clicked();
                        let ready = self.refreshed && self.plan.as_ref().is_some_and(|plan| plan.capacity.deficit == 0);
                        apply = ui.add_enabled(ready, Button::new(t(msg!("Apply")))).clicked();
                    });
                });
            });
        });
        if back || modal.should_close() {
            return false;
        }
        if chosen != self.line {
            self.load(model, chosen);
        } else if preview {
            self.refresh(model);
        }
        if apply && let Some(id) = self.line {
            self.status = Some(match app.exec(addresses::COMMAND_ID, &json!({"id":id,"settings":self.settings,"apply":true})) {
                Ok(_) => {
                    self.revision = app.session.revision();
                    self.load(&app.session.model, Some(id));
                    (t(msg!("Line addresses saved")).into(), false)
                }
                Err(err) => (err, true),
            });
        }
        true
    }

    fn form(&mut self, ui: &mut Ui) {
        let mut changed = ui
            .horizontal(|ui| {
                let first = ui.label(t(msg!("First address")));
                let a = ui.add(DragValue::new(&mut self.settings.first).range(1..=MAX_ADDRESS)).labelled_by(first.id);
                let last = ui.label(t(msg!("Last address")));
                let b = ui.add(DragValue::new(&mut self.settings.last).range(1..=MAX_ADDRESS)).labelled_by(last.id);
                a.changed() || b.changed()
            })
            .inner;
        ui.weak(t(msg!("Set the range for your equipment. The source and standalone isolators do not use addresses.")));
        changed |= ui
            .horizontal(|ui| {
                let label = ui.label(t(msg!("Reserved addresses")));
                ui.add(TextEdit::singleline(&mut self.reservations).hint_text("3, 8-12").char_limit(MAX_POINTS * 22))
                    .labelled_by(label.id)
                    .changed()
            })
            .inner;
        if changed {
            self.refreshed = false;
            self.status = None;
        }
        if let Some((status, error)) = &self.status {
            if *error {
                ui.colored_label(ui.visuals().warn_fg_color, status);
            } else {
                ui.label(status);
            }
        }
        if let Some(plan) = self.plan.as_ref().filter(|_| self.refreshed) {
            let c = &plan.capacity;
            ui.horizontal_wrapped(|ui| {
                for (label, count) in [
                    (msg!("Used addresses"), c.used.to_string()),
                    (msg!("Free addresses"), c.free.to_string()),
                    (msg!("Reserved addresses"), c.reserved.to_string()),
                ] {
                    ui.label(format!("{} · {count}", t(label)));
                }
                if c.deficit > 0 {
                    ui.colored_label(ui.visuals().warn_fg_color, tf(msg!("Not enough addresses · {} missing"), &[&c.deficit.to_string()]));
                }
            });
        } else if self.status.is_none() {
            ui.weak(t(msg!("Refresh the preview to check the address range and capacity.")));
        }
        ui.separator();
        ui.weak(t(msg!("Leave a lock at 0 for automatic assignment. A primary line controls the marking template context.")));
        let Some(plan) = &self.plan else { return };
        let row_height = ui.spacing().interact_size.y;
        let width = (ui.available_width() * 0.42).max(160.);
        ui.horizontal(|ui| {
            ui.add_sized([width, row_height], Label::new(t(msg!("Equipment"))).halign(egui::Align::Min));
            ui.add_sized([100., row_height], Label::new(t(msg!("Current → Preview"))));
            ui.add_sized([95., row_height], Label::new(t(msg!("Locked address"))));
        });
        ScrollArea::vertical().id_salt("sps-address-rows").max_height(12. * row_height).auto_shrink([false, true]).show_rows(
            ui,
            row_height,
            plan.rows.len(),
            |ui, range| {
                for row in &plan.rows[range] {
                    ui.push_id(row.id, |ui| {
                        ui.horizontal(|ui| {
                            let name = format!("#{} · {}", row.id, t(&row.name));
                            ui.add_sized([width, row_height], Label::new(&name).halign(egui::Align::Min).truncate()).on_hover_text(name);
                            let number = |n: Option<u32>| n.map_or_else(|| "—".to_owned(), |n| n.to_string());
                            let after = if self.refreshed { number(row.after) } else { "…".into() };
                            ui.add_sized([100., row_height], Label::new(format!("{} → {after}", number(row.before))));
                            let mut lock = self.settings.locks.iter().find(|a| a.device == row.device).map_or(0, |a| a.address);
                            if ui.add_sized([95., row_height], DragValue::new(&mut lock).range(0..=MAX_ADDRESS)).changed() {
                                self.settings.locks.retain(|a| a.device != row.device);
                                if lock != 0 {
                                    self.settings.locks.push(Address { device: row.device, address: lock });
                                }
                                changed = true;
                            }
                            let mut primary = self.settings.primary.contains(&row.device);
                            let select = ui.checkbox(&mut primary, t(msg!("Primary line")));
                            if select.changed() {
                                self.settings.primary.retain(|&device| device != row.device);
                                if primary {
                                    self.settings.primary.push(row.device);
                                }
                                changed = true;
                            }
                            if !primary && let Some(other) = self.other_primary.get(&row.device) {
                                ui.weak(format!("↔ #{other}")).on_hover_text(t(msg!("Current primary line")));
                            }
                        })
                    });
                }
            },
        );
        if changed {
            self.refreshed = false;
            self.status = None;
        }
    }
}

fn lines(model: &Model) -> impl Iterator<Item = (Id, &bimcraft_core::model::ElectricalLine)> {
    model.elements.iter().filter_map(|(&id, e)| {
        if let Element::ElectricalLine(line) = e
            && addresses::is_sps(line)
        {
            Some((id, line))
        } else {
            None
        }
    })
}

fn parse_reservations(text: &str) -> Result<Vec<[u32; 2]>, String> {
    if text.trim().is_empty() {
        return Ok(vec![]);
    }
    let mut reserved = Vec::new();
    for entry in text.split(',') {
        if reserved.len() == MAX_POINTS {
            return Err(t(msg!("Too many address reservations.")).to_owned());
        }
        let (a, b) = entry.split_once(['-', '–']).unwrap_or((entry, entry));
        let parse = |s: &str| {
            s.trim()
                .parse::<u32>()
                .map_err(|_| tf(msg!("Invalid reservation {}. Use individual numbers or ranges, for example 3, 8-12."), &[entry.trim()]))
        };
        reserved.push([parse(a)?, parse(b)?]);
    }
    Ok(reserved)
}

fn plan_error(error: PlanError) -> String {
    use PlanError::*;
    match error {
        NotSps => t(msg!("Choose an SPS electrical line")).into(),
        Bounds => {
            tf(msg!("Address bounds must be between 1 and {}. The first address cannot exceed the last."), &[&MAX_ADDRESS.to_string()])
        }
        TooMany => t(msg!("Too many address reservations, locks, or primary choices")).into(),
        InvalidReservation { range: [a, b], bounds: [x, y] } => {
            tf(msg!("Reservation {}–{} is not inside {}–{}"), &[&a.to_string(), &b.to_string(), &x.to_string(), &y.to_string()])
        }
        Overlap { first: [a, b], second: [c, d] } => {
            tf(msg!("Reservations {}–{} and {}–{} overlap"), &[&a.to_string(), &b.to_string(), &c.to_string(), &d.to_string()])
        }
        Device(address) => {
            tf(msg!("Address {} can be locked only once to a device on the line, not the source or an isolator."), &[&address.to_string()])
        }
        Outside { address, bounds: [a, b] } => {
            tf(msg!("Address {} is outside {}–{}"), &[&address.to_string(), &a.to_string(), &b.to_string()])
        }
        Reserved(address) => tf(msg!("Address {} is reserved"), &[&address.to_string()]),
        Duplicate(address) => tf(msg!("Address {} is used by more than one device"), &[&address.to_string()]),
        Primary => t(msg!("Choose each primary device once, from addressed devices on this line")).into(),
    }
}
