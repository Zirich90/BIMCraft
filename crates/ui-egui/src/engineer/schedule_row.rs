//! The selection behind one schedule row. No visibility overrides are written to the plan.
use super::{BimApp, Element, Model, Tool, t};
use crate::{Sheet, lang};
use bimcraft_core::{geom::P2, graphics, inquiry, model::Id, schedule, units::Units};
use bimcraft_i18n::msg;
use egui::{Context, Ui};
use std::sync::{Arc, Weak};

#[derive(Clone, Copy, PartialEq)]
struct Navigation {
    sheet: Sheet,
    row: Option<(usize, egui::Id)>,
    count: usize,
}

struct Row {
    plan: Id,
    source: Weak<Model>,
    ids: Vec<Id>,
    cables: bool,
    summary: Vec<String>,
    cable: Option<(String, f64)>,
    levels: Vec<(Id, String)>,
    labels: Vec<Member>,
    marker: Option<(P2, String, bool)>,
}

struct Member {
    id: Id,
    label: String,
    level: Option<Id>,
    visible: bool,
}

impl BimApp {
    pub(super) fn schedule_navigation(&self, ctx: &Context) -> Option<(Option<usize>, usize)> {
        if !matches!(self.sheet, Sheet::Schedule(_) | Sheet::Table(_))
            || !crate::style::dark_focus()
            || lang::get() != lang::Lang::Russian
            || self.showing_panel_schedule().is_some()
        {
            return None;
        }
        let state = ctx.data(|d| d.get_temp::<Navigation>(egui::Id::new("focus-schedule-navigation")))?;
        if state.sheet != self.sheet || state.count == 0 {
            return None;
        }
        let row = state.row.filter(|(_, id)| ctx.memory(|m| m.has_focus(*id))).map(|(index, _)| index + 1);
        Some((row, state.count))
    }

    pub(crate) fn schedule_target(&self, ctx: &Context, selected: &[bool]) -> Option<usize> {
        if ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::new(("focus-enter-schedule", self.sheet)))).is_some() {
            return Some(selected.iter().position(|&s| s).unwrap_or(0));
        }
        let (Some(row), _) = self.schedule_navigation(ctx)? else {
            return None;
        };
        if ctx.text_edit_focused() || egui::Popup::is_any_open(ctx) || self.keys_taken(ctx) {
            return None;
        }
        let step = ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                1
            } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                -1
            } else {
                0
            }
        });
        if step == 0 {
            return None;
        }
        ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        Some((row - 1).saturating_add_signed(step).min(selected.len().saturating_sub(1)))
    }

    pub(crate) fn remember_schedule_row(&self, ctx: &Context, row: Option<(usize, egui::Id)>, count: usize) {
        let key = egui::Id::new("focus-schedule-navigation");
        let state = Navigation { sheet: self.sheet, row, count };
        if ctx.data(|d| d.get_temp::<Navigation>(key)) != Some(state) {
            ctx.data_mut(|d| d.insert_temp(key, state));
            ctx.request_repaint();
        }
    }

    // These strings belong to the screen only. Preserve the source values and exported schedule.
    pub(crate) fn schedule_cell(units: Units, c: &schedule::Column, v: &serde_json::Value, russian: bool) -> String {
        let text = schedule::shown(units, c.kind, v);
        if russian {
            match c.heading.as_str() {
                "Level" => return lang::level_label(&text).into_owned(),
                "Type"
                    if matches!(
                        text.as_str(),
                        "Generic - 200mm" | "Generic - 300mm" | "Generic - 20mm" | "Interior - 100mm" | "Exterior - 300mm"
                    ) =>
                {
                    return t(&text).to_owned();
                }
                _ if v.is_number() => return text.replace('.', ","),
                _ => {}
            }
        }
        if v.is_boolean() { t(&text).to_owned() } else { text }
    }

    pub(crate) fn schedule_heading(units: Units, c: &schedule::Column, russian: bool) -> String {
        let heading = if russian && c.heading == "Count" { "Количество" } else { t(&c.heading) };
        let title = schedule::heading(units, &schedule::Column { heading: heading.to_owned(), kind: c.kind });
        if russian && matches!(c.kind, schedule::Kind::Area) { title.replace("(m²)", "(м²)") } else { title }
    }

    fn focus_row_selection(&mut self, ids: &[Id], preferred: Option<Id>, inset: f32) -> Option<(Id, Arc<Model>)> {
        let m = &self.session.model;
        let level = ids
            .iter()
            .find_map(|&id| match m.elements.get(id)? {
                Element::Level(_) => Some(id),
                e => m.level_of(e).and_then(|g| m.elements.id(g)),
            })
            .or_else(|| m.levels().first().map(|&(id, _)| id));
        let plan = preferred.or(level)?;
        // Plan bounds must come from the requested floor, independent of report order.
        let local: Vec<_> = if preferred.is_some() {
            ids.iter().copied().filter(|&id| m.elements.get(id).and_then(|e| m.level_of(e)) == Some(m.guid(plan))).collect()
        } else {
            Vec::new()
        };
        self.set_tool(Tool::Modify);
        self.open_sheet(Sheet::Plan(plan));
        self.selection = ids.to_vec();
        let model = self.view_model();
        if let Some((_, [lo, hi])) = inquiry::shown(&model, if local.is_empty() { ids } else { &local }) {
            self.canvas.show(plan, lo, hi);
            if inset > 0.
                && let Some(mut view) = self.canvas.view(plan)
                && view.width as f32 > inset + 64.
            {
                let width = view.width as f32;
                view.scale *= f64::from((width - inset) / width);
                let middle = view.mm(((width + inset) * 0.5, view.height as f32 * 0.5));
                self.canvas.set_view(plan, middle.0, middle.1, view.scale);
            }
        }
        Some((plan, model))
    }

    fn member_hidden(&self, id: Id, plan: Id, graphics: &graphics::Graphics, look: &graphics::Look) -> Option<&'static str> {
        let m = &self.session.model;
        let e = m.elements.get(id)?;
        if self.issue_target_temporarily_hidden(id) {
            Some(msg!("Temporarily hidden"))
        } else if self.network_view().and_then(|v| v.visibility.as_ref()).is_some_and(|v| v.hides(id)) {
            Some(msg!("Hidden by system selection"))
        } else if graphics.elements.get(&m.guid(id)).is_some_and(|o| o.hidden) {
            Some(msg!("Hidden on this plan"))
        } else if graphics.hidden_by(graphics::category_of(m, e)).is_some() {
            Some(msg!("Hidden category"))
        } else if !look.shows(id) {
            Some(msg!("Hidden by a filter"))
        } else if m.level_of(e).is_some_and(|level| level != m.guid(plan)) {
            Some(msg!("On another level"))
        } else {
            None
        }
    }

    pub(crate) fn show_schedule_row(&mut self, ctx: &Context, ids: &[Id], cable: Option<(String, f64)>, work: Option<(String, String)>) {
        self.schedule_level(ctx, ids, cable, self.plan_level(), work);
    }

    fn schedule_level(
        &mut self,
        ctx: &Context,
        ids: &[Id],
        cable: Option<(String, f64)>,
        preferred: Option<Id>,
        work: Option<(String, String)>,
    ) {
        let m = &self.session.model;
        let dark = crate::style::dark_focus() && lang::get() == lang::Lang::Russian;
        let cables = dark && ids.iter().all(|&id| matches!(m.elements.get(id), Some(Element::Wire(_))));
        let mut counts = std::collections::BTreeMap::new();
        if cables {
            for &id in ids {
                if let Some(level) = m.elements.get(id).and_then(|e| m.level_of(e)).and_then(|g| m.elements.id(g)) {
                    *counts.entry(level).or_insert(0usize) += 1;
                }
            }
        }
        let levels: Vec<_> = if counts.len() > 1 {
            m.levels()
                .into_iter()
                .filter_map(|(id, l)| Some((id, format!("{} · {} из {}", lang::level_label(&l.name), counts.get(&id)?, ids.len()))))
                .collect()
        } else {
            Vec::new()
        };
        let preferred = preferred.filter(|l| counts.contains_key(l)).or_else(|| levels.first().map(|l| l.0));
        let inset = if cables || work.is_some() { 0. } else { self.focus_inspector_inset(ctx) };
        let Some((plan, model)) = self.focus_row_selection(ids, preferred, inset) else { return };
        let m = &self.session.model;
        let graphics = self.graphics_shown();
        let look = graphics::Look::of(&model, plan);
        let rooms = bimcraft_core::rooms::Rooms::new(m);
        let metres = |mm: f64| super::report_display::number(Some(mm / 1000.), 3);
        let (mut main, mut legs) = (0., 0.);
        let mut measured = 0;
        let mut labels: Vec<_> = ids
            .iter()
            .filter_map(|&id| {
                let e = m.elements.get(id)?;
                let level = m.level_of(e).and_then(|g| m.elements.id(g));
                let elsewhere = cables && level.is_some_and(|l| l != plan);
                let reason = self.member_hidden(id, plan, &graphics, &look);
                let mut label = if let Element::Component(c) = e {
                    let mark = ["Mark", "Марка"]
                        .iter()
                        .find_map(|name| bimcraft_core::schedule::field_text_with(m, id, name, &rooms).filter(|v| !v.trim().is_empty()));
                    let mut label = mark.map(|v| format!("{v} · ")).unwrap_or_default();
                    label.push_str(t(&c.family));
                    if !c.type_name.is_empty() && c.type_name != c.family {
                        label.push_str(" · ");
                        label.push_str(super::placement::type_label(&c.type_name));
                    }
                    format!("{label} · №{id}")
                } else if dark && let Element::Room(room) = e {
                    format!("{} · {}\n№{id} · {}", room.number, room.name, lang::category(e.category(), false))
                } else {
                    format!("№{id} · {}", lang::category(e.category(), false))
                };
                if dark
                    && let Element::Wire(wire) = e
                    && let Some(geometry) = m.run_geom(e)
                {
                    let mm = geometry.length();
                    measured += 1;
                    if wire.feeder.is_some() {
                        label = format!("№{id} · Подводка");
                        legs += mm;
                    } else {
                        main += mm;
                    }
                    let length = metres(mm);
                    label.push_str(&format!(" · {length} м"));
                }
                if let Some(reason) = reason.filter(|_| !elsewhere) {
                    label.push_str(if dark && matches!(e, Element::Room(_)) { "\n" } else { " · " });
                    label.push_str(t(reason));
                }
                if elsewhere && let Some(l) = level.and_then(|l| m.level(l)) {
                    label.push_str(&format!(" · {}", lang::level_label(&l.name)));
                }
                Some(Member { id, label, level, visible: !elsewhere && reason.is_none() })
            })
            .collect();
        if cables {
            labels.sort_unstable_by_key(|member| member.id);
        }
        let mut summary = Vec::new();
        if let Some((article, total)) = cable.as_ref().filter(|_| cables) {
            let total = *total;
            summary.push(format!("{article} · {} м", metres(total)));
            // Only the report applies reserve, including the parent rate on feeder legs.
            let reserve = total - (main + legs);
            if measured == ids.len() && reserve >= -0.001 && (legs > 0. || reserve >= 0.5) {
                summary.push(format!("Трасса {} м · Подводки {} м", metres(main), metres(legs)));
                summary.push(format!("Запас {} м", metres(reserve.max(0.))));
            }
        }
        let mut marker = None;
        if let Some((mark, name)) = work {
            summary.push(format!("{mark} · {name}"));
            // An assigned passage can refer to a route before the actual opening exists.
            if let Some(p) = m.passages.iter().find(|p| p.mark == mark) {
                let request = p.opening.is_none();
                summary.push(if request {
                    "Задание · Отверстия нет".into()
                } else {
                    format!("{} · {} мм", p.status_ru(), p.size())
                });
                if !request && !p.reference.is_empty() {
                    summary.push(format!("Основание · {}", p.reference));
                }
                if labels.iter().any(|member| {
                    member.visible && p.opening.map_or_else(|| p.routes.contains(&m.guid(member.id)), |g| g == m.guid(member.id))
                }) {
                    let at = P2(p.at[0], p.at[1]);
                    self.canvas.show(plan, at, at);
                    marker = Some((at, format!("{mark} · {}", p.status_ru()), request));
                }
            }
        }
        let row = Row { plan, source: Arc::downgrade(&model), ids: ids.to_vec(), labels, cables, summary, levels, cable, marker };
        let key = egui::Id::new("focus-schedule-row");
        let floating = dark && ctx.content_rect().width() < 840.;
        ctx.data_mut(|d| {
            if floating {
                d.insert_temp(egui::Id::new("focus-overlay"), (false, false));
            }
            if dark {
                d.insert_temp(key.with("show-summary"), true);
            }
            d.remove::<String>(key.with("search"));
            d.insert_temp(key, Arc::new(row));
        });
    }

    pub(crate) fn work_marker(&self, ctx: &Context, model: &Arc<Model>) -> Option<(P2, String, bool)> {
        if self.specification_return.is_none() || self.tool != Tool::Modify || !crate::style::dark_focus() {
            return None;
        }
        let row = ctx.data(|d| d.get_temp::<Arc<Row>>(egui::Id::new("focus-schedule-row")))?;
        if self.sheet != Sheet::Plan(row.plan) || self.selection != row.ids || !std::ptr::eq(row.source.as_ptr(), Arc::as_ptr(model)) {
            return None;
        }
        row.marker.clone()
    }

    pub(super) fn schedule_members(&mut self, ui: &mut Ui) {
        let key = egui::Id::new("focus-schedule-row");
        let Some(row) = ui.data(|d| d.get_temp::<Arc<Row>>(key)) else { return };
        if self.sheet != Sheet::Plan(row.plan)
            || self.selection != row.ids
            || !std::ptr::eq(row.source.as_ptr(), Arc::as_ptr(&self.view_model()))
        {
            ui.data_mut(|d| d.remove::<Arc<Row>>(key));
            return;
        }
        if ui.data_mut(|d| d.remove_temp::<bool>(key.with("show-summary"))).is_some() {
            ui.scroll_to_cursor(Some(egui::Align::Min));
        }
        ui.horizontal(|ui| {
            ui.strong(format!("{} · {}", t(msg!("Row members")), row.ids.len()));
            if super::chrome::button(ui, crate::icons::Icon::Close, "Close", false).clicked() {
                ui.data_mut(|d| d.remove::<Arc<Row>>(key));
            }
        });
        for line in &row.summary {
            ui.label(line);
        }
        if let Some((_, current)) = row.levels.iter().find(|(id, _)| *id == row.plan) {
            let mut active = row.plan;
            let picker = egui::ComboBox::from_id_salt(key.with("level"))
                .width(ui.available_width())
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for (id, name) in &row.levels {
                        ui.selectable_value(&mut active, *id, name);
                    }
                })
                .response
                .on_hover_text("Этаж и число участков на нём. Итог указан по всей позиции.");
            picker.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, "Этаж трассы"));
            if active != row.plan {
                self.schedule_level(ui.ctx(), &row.ids, row.cable.clone(), Some(active), None);
                return;
            }
        }
        let mut query = String::new();
        if row.cables && row.labels.len() > 8 {
            let search = key.with("search");
            query = ui.data_mut(|d| d.get_temp(search).unwrap_or_default());
            ui.horizontal(|ui| {
                let label = ui.label("Номер участка");
                let edit = ui.add(egui::TextEdit::singleline(&mut query).desired_width(76.).char_limit(20)).labelled_by(label.id);
                if edit.changed() {
                    ui.data_mut(|d| d.insert_temp(search, query.clone()));
                }
            });
        }
        let filter = query.trim().trim_start_matches('№').trim();
        let height = if !row.cables
            && crate::style::dark_focus()
            && lang::get() == lang::Lang::Russian
            && egui::TextStyle::Body.resolve(ui.style()).size > 14.
        {
            (ui.available_height() - 36.).clamp(116., 220.)
        } else {
            116.
        };
        egui::ScrollArea::vertical().id_salt(key.with(row.plan)).max_height(height).show(ui, |ui| {
            let mut found = false;
            for Member { id, label, level, visible } in &row.labels {
                if filter.is_empty() && !row.levels.is_empty() && level.is_some_and(|l| l != row.plan) {
                    continue;
                }
                if !filter.is_empty() && !id.to_string().contains(filter) {
                    continue;
                }
                found = true;
                let response = ui.push_id(*id, |ui| ui.link(label)).inner;
                let response = if crate::style::dark_focus()
                    && lang::get() == lang::Lang::Russian
                    && matches!(self.session.model.elements.get(*id), Some(Element::Wire(_)))
                {
                    if *visible && response.hovered() {
                        self.schedule_hover = Some(*id);
                    }
                    response.on_hover_text(if level.is_some_and(|l| l != row.plan) {
                        "Открыть этаж и выбрать участок"
                    } else if !*visible {
                        "Выбрать участок, сохранив настройки видимости"
                    } else {
                        "Физическая длина участка без запаса"
                    })
                } else {
                    response
                };
                if response.clicked() {
                    if let Some((plan, model)) = self.focus_row_selection(&[*id], None, 0.)
                        && row.cables
                        && !*visible
                        && let Some(reason) = self.member_hidden(*id, plan, &self.graphics_shown(), &graphics::Look::of(&model, plan))
                    {
                        self.status = crate::Status { text: format!("№{id} · {}", t(reason)), error: false };
                    }
                    ui.data_mut(|d| d.remove::<Arc<Row>>(key));
                    break;
                }
            }
            if !found {
                ui.weak("Участок не найден");
            }
        });
        ui.separator();
    }
}
