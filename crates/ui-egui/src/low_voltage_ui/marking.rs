//! Quick marking preview for the Focus and ribbon equipment tools.

use crate::{
    BimApp,
    lang::{t, tf},
    popup,
};
use bimcraft_core::{
    ids::{Guid, Id},
    low_voltage::marking::{
        self, Change, Field, MAX_START, Missing, Mode, NetworkKind, Order, Plan, PlanError, Route, Row, TemplateError, Templates,
    },
    model::{MAX_TEXT, Model},
};
use bimcraft_i18n::msg;
use egui::{Button, Context, DragValue, Label, RichText, ScrollArea, TextEdit, Ui};
use serde_json::json;
use std::collections::BTreeSet;

pub(crate) struct MarkingWindow {
    project: u64,
    selection: Vec<Guid>,
    project_scope: bool,
    routes: Vec<Route>,
    route: Option<Route>,
    templates: Templates,
    mark: bool,
    address: bool,
    mode: Mode,
    preview: Option<Result<Plan, String>>,
    revision: Guid,
    status: Option<String>,
    addresses: Option<super::addresses::AddressWindow>,
}

impl BimApp {
    pub(crate) fn open_equipment_marking(&mut self) {
        self.open_equipment_marking_for(&self.selection.clone());
    }

    pub(crate) fn open_equipment_marking_for(&mut self, ids: &[Id]) {
        self.start_marking(ids, Vec::new());
    }

    pub(crate) fn open_network_marking(&mut self, preferred: &[Id]) {
        let routes = marking::routes(&self.session.model, preferred);
        if routes.is_empty() {
            self.status = crate::Status { text: t(msg!("No connected lines or ports for marking.")).into(), error: true };
            return;
        }
        self.start_marking(&[], routes);
    }

    fn start_marking(&mut self, ids: &[Id], routes: Vec<Route>) {
        let m = &self.session.model;
        let selection = ids.iter().filter(|&&id| marking::eligible(m, id)).map(|&id| m.guid(id)).collect::<Vec<_>>();
        let mut state = MarkingWindow {
            project: m.uid,
            project_scope: ids.is_empty(),
            route: routes.first().copied(),
            routes,
            selection,
            templates: self.marking_templates.clone(),
            mark: true,
            address: true,
            mode: Mode::Fill,
            preview: None,
            revision: self.session.revision(),
            status: None,
            addresses: None,
        };
        if state.route.is_some() {
            state.templates.order = Order::Network;
            state.address = false;
        }
        state.refresh(&mut self.session);
        self.marking_window = Some(state);
    }

    pub(crate) fn open_line_address_settings(&mut self, line: Id) {
        let addresses = super::addresses::AddressWindow::open(self, &[], Some(line));
        self.start_marking(&[], Vec::new());
        if let Some(state) = &mut self.marking_window {
            state.addresses = Some(addresses);
        }
    }

    pub(crate) fn equipment_marking_window(&mut self, ctx: &Context) {
        let Some(mut state) = self.marking_window.take() else { return };
        if state.project != self.session.model.uid {
            return;
        }
        if let Some(mut addresses) = state.addresses.take() {
            if addresses.show(self, ctx) {
                state.addresses = Some(addresses);
            } else {
                state.refresh(&mut self.session);
            }
            self.marking_window = Some(state);
            return;
        }
        if state.revision != self.session.revision() {
            if state.route.is_some() {
                return;
            }
            state.preview = None;
            state.status = None;
            state.revision = self.session.revision();
        }
        let mut preview = false;
        let mut remember = false;
        let mut open_addresses = false;
        let mut apply = false;
        let mut close = false;
        let height = (ctx.content_rect().height() * 0.42).clamp(135., 440.);
        let width = (ctx.content_rect().width() - 80.).clamp(1040., 1480.);
        let modal = popup::Modal::new(egui::Id::new("equipment-marking"), t(msg!("Equipment Marking"))).width(width).show(ctx, |ui| {
            popup::body(ui, |ui| {
                if state.form(ui) {
                    state.preview = None;
                    state.status = None;
                }
                ui.separator();
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), height), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_min_height(height);
                    if let Some(status) = &state.status {
                        ui.add(Label::new(status).truncate()).on_hover_text(status);
                    }
                    match &state.preview {
                        Some(Ok(plan)) => show_plan(ui, plan, state.route.is_some()),
                        Some(Err(err)) => {
                            ui.label(RichText::new(t(msg!("Cannot prepare the marking preview"))).strong());
                            ui.label(err);
                        }
                        None => {
                            ui.weak(t(msg!("Refresh the preview to see the changes and duplicates.")));
                        }
                    }
                });
            });
            popup::footer(ui, |ui| {
                ui.horizontal(|ui| {
                    preview = ui.button(t(msg!("Preview"))).clicked();
                    remember = ui.button(t(msg!("Remember Templates"))).clicked();
                    open_addresses = ui.button(t(msg!("SPS Line Addresses"))).clicked();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        close = ui.button(t(msg!("Close"))).clicked();
                        let can_apply = matches!(&state.preview, Some(Ok(plan)) if plan.changed > 0);
                        apply = ui.add_enabled(can_apply, Button::new(t(msg!("Apply")))).clicked();
                    });
                });
            });
        });
        if close || modal.should_close() {
            return;
        }
        if open_addresses {
            state.addresses = Some(super::addresses::AddressWindow::open(self, &state.selection, state.route.and_then(|r| r.line)));
        }
        if preview {
            state.refresh(&mut self.session);
        }
        if remember {
            state.status = Some(match state.check_patterns(true) {
                Ok(()) => {
                    self.marking_templates = state.templates.clone();
                    t(msg!("Templates remembered")).into()
                }
                Err(err) => err,
            });
        }
        if apply {
            let mut p = json!({
                "apply": true,
                "mark": state.mark.then_some(&state.templates.mark),
                "address": state.address.then_some(&state.templates.address),
                "start": state.templates.start,
                "mode": state.mode,
                "order": state.templates.order,
            });
            if let Some(route) = state.route {
                p["route"] = json!(route);
            }
            if !state.project_scope {
                p["ids"] = json!(state.selection);
            }
            match self.exec("equipment_marking", &p) {
                Ok(_) => {
                    state.refresh(&mut self.session);
                    state.status = Some(t(msg!("Equipment identifiers updated")).into());
                    if state.route.is_none() && state.templates.validate().is_ok() {
                        self.marking_templates = state.templates.clone();
                    }
                }
                Err(err) => state.status = Some(err),
            }
        }
        self.marking_window = Some(state);
    }
}

impl MarkingWindow {
    fn refresh(&mut self, session: &mut bimcraft_core::engine::Session) {
        self.revision = session.revision();
        self.status = None;
        self.preview = Some(self.build_preview(&session.model));
    }

    fn build_preview(&self, m: &Model) -> Result<Plan, String> {
        let ids: Vec<_> = self.selection.iter().filter_map(|&g| m.elements.id(g)).collect();
        if !self.project_scope {
            if ids.is_empty() {
                return Err(
                    t(msg!("No eligible equipment selected. Choose Whole project or select equipment before opening this tool.")).into()
                );
            }
            if self.selection.len() != ids.len() {
                return Err(t(msg!("The selection changed. Close and reopen this tool.")).into());
            }
        }
        if !self.mark && !self.address {
            return Err(t(msg!("Enable at least one of Mark or Equipment Address.")).into());
        }
        self.check_patterns(false)?;
        let mut plan = marking::plan(
            m,
            (!self.project_scope).then_some(ids.as_slice()),
            self.mark.then_some(&self.templates.mark),
            self.address.then_some(&self.templates.address),
            self.templates.start,
            self.mode,
            self.templates.order,
            self.route,
        )
        .map_err(|err| match err {
            PlanError::Text(text) => text,
            PlanError::PositionConflict { field, value, id, owner } => tf(
                msg!("{} for #{} conflicts with #{}. This template gives the exact value {}. Change the template or scope."),
                &[t(field.parameter()), &id.to_string(), &owner.to_string(), &format!("«{value}»")],
            ),
        })?;
        let conflicts: BTreeSet<_> = plan.duplicates.iter().flat_map(|d| d.ids.iter().copied()).collect();
        if self.route.is_none() && !conflicts.is_empty() {
            // Bring duplicate owners forward without changing the core plan's numbering order.
            plan.rows.sort_by_key(|row| !conflicts.contains(&row.id));
        }
        Ok(plan)
    }

    fn check_patterns(&self, both: bool) -> Result<(), String> {
        for (check, field, pattern) in
            [(both || self.mark, Field::Mark, &self.templates.mark), (both || self.address, Field::Address, &self.templates.address)]
        {
            if check {
                marking::validate_pattern(pattern).map_err(|err| format!("{} · {}", t(field.parameter()), pattern_issue(err)))?;
            }
        }
        Ok(())
    }

    fn form(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        if let Some(route) = &mut self.route {
            ui.horizontal_wrapped(|ui| {
                ui.strong(t(msg!("Source")));
                let label = |r: Route| {
                    format!(
                        "#{} · {}",
                        r.source,
                        r.line.map_or_else(|| t(msg!("Structured cabling ports")).to_owned(), |id| format!("{} #{id}", t(msg!("Line"))))
                    )
                };
                egui::ComboBox::from_id_salt("marking-source").selected_text(label(*route)).show_ui(ui, |ui| {
                    for &choice in &self.routes {
                        let choice = Route { reverse: route.reverse, ..choice };
                        changed |= ui.selectable_value(route, choice, label(choice)).changed();
                    }
                });
                changed |= ui.radio_value(&mut route.reverse, false, t(msg!("Connection direction"))).changed();
                changed |= ui.radio_value(&mut route.reverse, true, t(msg!("Reverse direction"))).changed();
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.strong(t(msg!("Equipment scope")));
                changed |= ui.radio_value(&mut self.project_scope, true, t(msg!("Whole project"))).changed();
                changed |= ui
                    .add_enabled_ui(!self.selection.is_empty(), |ui| {
                        ui.radio_value(
                            &mut self.project_scope,
                            false,
                            format!("{} ({})", t(msg!("Selected equipment")), self.selection.len()),
                        )
                        .changed()
                    })
                    .inner;
            });
            ui.horizontal_wrapped(|ui| {
                ui.strong(t(msg!("Numbering order")));
                for (order, label) in [
                    (Order::Id, msg!("By equipment ID")),
                    (Order::Network, msg!("By network")),
                    (Order::Location, msg!("By level and room")),
                ] {
                    changed |= ui.radio_value(&mut self.templates.order, order, t(label)).changed();
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(t(msg!("Existing values")));
            for (mode, label) in [
                (Mode::Fill, msg!("Fill blanks")),
                (Mode::Repair, msg!("Fill blanks and fix duplicates")),
                (Mode::Replace, msg!("Renumber selected scope")),
            ] {
                changed |= ui.radio_value(&mut self.mode, mode, t(label)).changed();
            }
        });
        let hint = t(match self.mode {
            Mode::Fill => msg!("Existing values are kept."),
            Mode::Repair => msg!("Fill empty fields and renumber only the duplicates that need repair."),
            Mode::Replace => msg!("Manual values in the enabled fields will also be replaced."),
        });
        ui.add(Label::new(RichText::new(hint).weak()).truncate()).on_hover_text(hint);
        changed |= template(ui, msg!("Mark"), &mut self.mark, &mut self.templates.mark);
        changed |= template(ui, msg!("Equipment Address"), &mut self.address, &mut self.templates.address);
        ui.horizontal(|ui| {
            let label = ui.label(t(msg!("Starting number")));
            changed |= ui.add(DragValue::new(&mut self.templates.start).range(1..=MAX_START)).labelled_by(label.id).changed();
        });
        ui.horizontal_wrapped(|ui| {
            ui.weak(t(msg!("{kind} — device kind · {system} — system · {level} — level · {n:03} — number with three digits")));
            ui.weak(t(msg!("{room} — room number · {line} — line ID · {pos} or {pos:02} — full line position or source port")));
        });
        ui.weak(t(msg!("{addr} or {addr:03} — assigned SPS line address. Use {pos} or {addr} without {n} for the exact value.")));
        ui.weak(t(msg!("Project addresses do not change circuit, terminal or IP addresses.")));
        changed
    }
}

fn template(ui: &mut Ui, label: &str, enabled: &mut bool, template: &mut String) -> bool {
    ui.horizontal(|ui| {
        let toggle = ui.checkbox(enabled, t(label));
        let text = ui
            .add_enabled(*enabled, TextEdit::singleline(template).desired_width((ui.available_width() - 4.).max(90.)).char_limit(MAX_TEXT));
        toggle.changed() | text.labelled_by(toggle.id).changed()
    })
    .inner
}

fn pattern_issue(err: TemplateError) -> String {
    match err {
        TemplateError::Text => t(msg!("Template is too long or contains a line break or surrounding spaces.")).into(),
        TemplateError::Braces => t(msg!("Check the opening and closing braces in the template.")).into(),
        TemplateError::NumberCount => t(msg!("Use exactly one {n} token, or use {pos} or {addr} without {n}.")).into(),
        TemplateError::NumberWidth => t(msg!("Number width must be 1–9, for example {n:03} or {pos:02}.")).into(),
        TemplateError::UnknownToken(token) => format!("{} {{{token}}}", t(msg!("Unknown template token"))),
    }
}

fn show_plan(ui: &mut Ui, plan: &Plan, routed: bool) {
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!("{}: {}", t(msg!("Equipment in scope")), plan.rows.len()));
        ui.label(format!("{}: {}", t(msg!("Will change")), plan.changed));
        ui.label(format!("{}: {}", t(msg!("Duplicate groups")), plan.duplicates.len()));
        let skipped = plan.rows.iter().flat_map(|row| [&row.mark, &row.address]).filter(|change| change.skipped.is_some()).count();
        if skipped > 0 {
            ui.colored_label(ui.visuals().warn_fg_color, format!("{}: {skipped}", t(msg!("Fields skipped for missing data"))));
        }
    });
    if !plan.duplicates.is_empty() {
        let row_height = (ui.spacing().interact_size.y + 3.).max(22.);
        let height = 3. * (row_height + ui.spacing().item_spacing.y);
        ScrollArea::vertical().id_salt("duplicates").max_height(height).auto_shrink([false, true]).show_rows(
            ui,
            row_height,
            plan.duplicates.len(),
            |ui, range| {
                for duplicate in &plan.duplicates[range] {
                    let value = |ids: &[Id]| ids.iter().map(|id| format!("#{id}")).collect::<Vec<_>>().join(", ");
                    let remaining = if duplicate.remaining.is_empty() {
                        t(msg!("Resolved in preview")).to_owned()
                    } else {
                        format!("{} {}", t(msg!("Still duplicated")), value(&duplicate.remaining))
                    };
                    let text = format!("{} {} · {} → {remaining}", t(duplicate.field.parameter()), duplicate.value, value(&duplicate.ids));
                    ui.add(Label::new(RichText::new(&text).color(ui.visuals().warn_fg_color)).truncate()).on_hover_text(text);
                }
            },
        );
    }
    if !plan.rows.is_empty() {
        ui.separator();
        let width = ui.available_width() - 4. * ui.spacing().item_spacing.x - 16.;
        let widths = if routed {
            [width * 0.23, width * 0.23, width * 0.18, width * 0.19, width * 0.17]
        } else {
            [width * 0.29, width * 0.23, width * 0.17, width * 0.14, width * 0.17]
        };
        ui.horizontal(|ui| {
            let headings = [
                msg!("Equipment"),
                if routed { msg!("Locks and primary line") } else { msg!("Level and room") },
                msg!("Network context"),
                Field::Mark.parameter(),
                Field::Address.parameter(),
            ];
            for (width, heading) in widths.into_iter().zip(headings) {
                cell(ui, width, RichText::new(t(heading)).strong());
            }
        });
        let row_height = ui.spacing().interact_size.y;
        let max_height = 14. * (row_height + ui.spacing().item_spacing.y);
        let height = ui.available_height().clamp(row_height, max_height);
        ScrollArea::vertical().id_salt("equipment").max_height(height).auto_shrink([false, true]).show_rows(
            ui,
            row_height,
            plan.rows.len(),
            |ui, range| {
                for row in &plan.rows[range] {
                    ui.horizontal(|ui| {
                        cell(ui, widths[0], RichText::new(format!("#{} · {}", row.id, t(&row.name))));
                        if routed {
                            let mut notes = Vec::new();
                            if let Some(mark) = &row.locked_mark {
                                notes.push(format!("{} {mark}", t(msg!("Fixed mark"))));
                            }
                            if let Some(addr) = row.locked_address {
                                notes.push(format!("{} {addr}", t(msg!("Fixed address"))));
                            }
                            if let Some(id) = row.primary {
                                notes.push(format!("{} #{id}", t(msg!("Primary line"))));
                            }
                            let text = if notes.is_empty() { "—".to_owned() } else { notes.join(" · ") };
                            cell(ui, widths[1], RichText::new(text));
                        } else {
                            cell(ui, widths[1], RichText::new(location(row)));
                        }
                        let (label, detail) = network(row);
                        preview_cell(ui, widths[2], RichText::new(label)).on_hover_text(detail);
                        change_cell(ui, widths[3], &row.mark);
                        change_cell(ui, widths[4], &row.address);
                    });
                }
            },
        );
    }
}

fn why(missing: Missing) -> &'static str {
    t(match missing {
        Missing::NoRoom => msg!("Outside an enclosed room"),
        Missing::RoomWithoutNumber => msg!("Room number is missing"),
        Missing::NoNetwork => msg!("No connected line"),
        Missing::NoLineAddress => msg!("No SPS address assigned on the selected line"),
    })
}

fn location(row: &Row) -> String {
    let room = match &row.room {
        Some(room) if !room.number.is_empty() => format!("{} {}", room.number, room.name),
        Some(room) => format!("{} · {}", room.name, why(Missing::RoomWithoutNumber)),
        None => why(Missing::NoRoom).to_owned(),
    };
    format!("{} · {room}", row.level)
}

fn network(row: &Row) -> (String, String) {
    let Some(network) = row.network else {
        let why = why(Missing::NoNetwork);
        return (why.to_owned(), why.to_owned());
    };
    let kind = t(match network.kind {
        NetworkKind::Line => msg!("Position in line"),
        NetworkKind::Port => msg!("Switch port"),
        NetworkKind::PatchPort => msg!("Patch port"),
    });
    let label = format!("#{} · {kind} {}", network.line, network.position);
    let mut detail = format!("{label}\n{} #{}", t(msg!("Source")), network.source);
    if let Some(address) = network.line_address {
        detail.push_str(&format!("\n{} {address}", t(msg!("SPS line address"))));
    }
    if network.kind == NetworkKind::PatchPort {
        detail.push('\n');
        detail.push_str(t(msg!("No switch connected to this patch port")));
    }
    (label, detail)
}

fn change_cell(ui: &mut Ui, width: f32, change: &Change) {
    let show = |s: &Option<String>| s.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or("—").to_owned();
    if let Some(missing) = change.skipped {
        let label = RichText::new(format!("{} · {}", show(&change.before), t(msg!("Not assigned")))).color(ui.visuals().warn_fg_color);
        preview_cell(ui, width, label).on_hover_text(why(missing));
        return;
    }
    let label = if change.changed() {
        RichText::new(format!("{} → {}", show(&change.before), show(&change.after))).strong()
    } else {
        RichText::new(show(&change.before)).color(ui.visuals().weak_text_color())
    };
    cell(ui, width, label);
}

fn cell(ui: &mut Ui, width: f32, label: RichText) {
    let tooltip = label.text().to_owned();
    preview_cell(ui, width, label).on_hover_text(tooltip);
}

fn preview_cell(ui: &mut Ui, width: f32, label: RichText) -> egui::Response {
    ui.add_sized([width.max(30.), ui.spacing().interact_size.y], Label::new(label).halign(egui::Align::Min).truncate())
}
