mod proof;
use super::{BimApp, Ui, t};
use crate::engineer::PanelFocus;
use crate::engineer::report_display::{self, specification_warning};
use bimcraft_core::low_voltage::quantity::{self, Group};
use bimcraft_core::{engine::Session, model::Guid};
use bimcraft_i18n::msg;
use egui::{Key, Modifiers};
use serde_json::{Value, json};

#[derive(Clone, Default)]
struct Draft {
    groups: Vec<Group>,
    template: String,
    error: String,
}

impl BimApp {
    pub(super) fn specification_structure(&mut self, ui: &mut Ui) {
        let spec = ui.button(t(msg!("Specification and work quantities")));
        if spec.clicked() {
            Self::pass_panel_focus(&spec, PanelFocus::Spec);
            self.open_specification();
        }
        let uid = self.session.model.uid;
        let key = egui::Id::new(("spec-structure", self.focus_document));
        let mut state = ui.data_mut(|d| d.get_temp::<Draft>(key));
        if ui.button(t(msg!("Specification structure"))).clicked() && state.is_none() {
            state = Some(Draft { groups: quantity::layout(&self.session.model), ..Draft::default() });
        }
        let Some(mut draft) = state else { return };
        let mut open = true;
        egui::Window::new(t(msg!("Specification structure")))
            .open(&mut open)
            .default_width(540.)
            .default_height(680.)
            .resizable(true)
            .vscroll(true)
            .show(ui.ctx(), |ui| {
                ui.label(t(msg!(
                    "Drag a system to another group. The first participating group accounts for shared carriers and fire-resistant lines."
                )));
                ui.weak(t(msg!("100 V voice lines remain separate.")));
                edit_groups(ui, &mut draft.groups);
                ui.horizontal_wrapped(|ui| {
                    if ui.button(t(msg!("Add group"))).clicked() {
                        draft.groups.push(Group { name: format!("{} {}", t(msg!("Group")), draft.groups.len() + 1), systems: vec![] });
                    }
                    if ui.button(t(msg!("Restore defaults"))).clicked() {
                        draft.groups = quantity::defaults();
                        draft.error.clear();
                    }
                });
                ui.collapsing(t(msg!("Structure template")), |ui| {
                    ui.label(t(msg!("Paste a JSON template here or copy the current structure for another project.")));
                    ui.text_edit_multiline(&mut draft.template);
                    ui.horizontal(|ui| {
                        if ui.button(t(msg!("Copy template"))).clicked()
                            && let Ok(text) = serde_json::to_string(&draft.groups)
                        {
                            draft.template = text.clone();
                            ui.ctx().copy_text(text);
                        }
                        if ui.button(t(msg!("Load template"))).clicked() {
                            match serde_json::from_str::<Vec<Group>>(&draft.template)
                                .map_err(|e| e.to_string())
                                .and_then(|v| quantity::check(&v).map(|()| v))
                            {
                                Ok(v) => {
                                    draft.groups = if v.is_empty() { quantity::defaults() } else { v };
                                    draft.error.clear();
                                }
                                Err(e) => draft.error = e,
                            }
                        }
                    });
                });
                let validation = quantity::check(&draft.groups);
                if let Err(e) = &validation {
                    ui.colored_label(ui.visuals().warn_fg_color, e);
                }
                if !draft.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &draft.error);
                }
                ui.separator();
                let changed = draft.groups != quantity::layout(&self.session.model);
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(changed && validation.is_ok(), egui::Button::new(t(msg!("Apply structure")))).clicked()
                        && self.run("spec_structure", json!({"groups":draft.groups})).is_some()
                    {
                        draft.groups = quantity::layout(&self.session.model);
                        draft.error.clear();
                    }
                    if ui.add_enabled(!changed, egui::Button::new(t("Preview"))).clicked() {
                        self.open_specification();
                    }
                    for ext in ["ods", "pdf"] {
                        if ui.add_enabled(!changed, egui::Button::new(ext.to_uppercase())).clicked() {
                            let dialog = rfd::AsyncFileDialog::new()
                                .add_filter(ext.to_uppercase(), &[ext])
                                .set_file_name(format!("specification.{ext}"));
                            self.ask_file(ui.ctx(), dialog, true, move |app, path| {
                                if app.session.model.uid == uid {
                                    app.run("electrical_specification", json!({"path":path}));
                                }
                            });
                        }
                    }
                });
            });
        ui.data_mut(|d| {
            if open {
                d.insert_temp(key, draft);
            } else {
                d.remove::<Draft>(key)
            }
        });
    }
}

/// A read-only window independent of the browser tab and the unapplied group editor.
#[derive(Default)]
pub(crate) struct SpecificationWindow {
    pub(crate) work: bool,
    proof: proof::Proof,
    restore_sheets: bool,
    passage: Option<PassageSource>,
    search: String,
    keyboard_focus: bool,
    narrow: bool,
    raise_next: bool,
    search_key: Option<Key>,
    changed: bool,
    focus: Option<(Guid, usize)>,
    scroll: bool,
    cached: Option<(Guid, Result<Value, String>)>,
}

// A request points at its routes. Approval replaces those report members with the opening.
struct PassageSource {
    host: Guid,
    routes: std::collections::BTreeSet<Guid>,
    opening: Option<Guid>,
}
impl PassageSource {
    fn for_mark(session: &Session, mark: &str) -> Option<Self> {
        let p = session.model.passages.iter().find(|p| p.mark == mark)?;
        Some(Self { host: p.host, routes: p.routes.iter().copied().collect(), opening: p.opening })
    }
}

impl SpecificationWindow {
    #[cfg(test)]
    pub(crate) fn proof_ready(&self) -> bool {
        self.proof.result.is_some()
    }

    fn report(&mut self, session: &mut Session) -> Result<&Value, &String> {
        let revision = session.revision();
        self.cached.take_if(|(id, _)| *id != revision);
        self.cached.get_or_insert_with(|| (revision, session.execute("electrical_specification", &json!({})))).1.as_ref()
    }
}

impl BimApp {
    pub(crate) fn specification_keys(&mut self, ctx: &egui::Context) -> bool {
        if !crate::style::dark_focus() || crate::lang::get() != crate::lang::Lang::Russian {
            return false;
        }
        if self.specification.is_none()
            && self.specification_return.as_ref().is_some_and(|(project, _, _)| *project == self.session.model.uid)
            && self.tool == crate::Tool::Modify
            && matches!(self.sheet, crate::Sheet::Plan(_))
            && !ctx.egui_wants_keyboard_input()
            && ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::ArrowLeft))
        {
            self.return_to_specification(true);
            return true;
        }
        let Some(view) = &mut self.specification else { return false };
        if view.work || view.proof.open {
            return false;
        }
        let id = egui::Id::new("spec-search");
        // Keep multi-letter plan commands (including ZF) intact.
        if self.typed.is_empty()
            && ctx.input_mut(|i| {
                let mut commands = i.events.iter().filter_map(|event| match event {
                    egui::Event::Key { pressed: true, modifiers, key, .. } if modifiers.command => Some((*key, *modifiers)),
                    _ => None,
                });
                matches!(commands.next(), Some((Key::F, m)) if !m.shift && !m.alt)
                    && commands.next().is_none()
                    && i.consume_key(Modifiers::COMMAND, Key::F)
            })
        {
            ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, egui::Id::new(Some(t(msg!("Specification and work quantities"))))));
            view.keyboard_focus = true;
            return true;
        }
        if !ctx.memory(|m| m.has_focus(id)) {
            return false;
        }
        for key in [Key::Escape, Key::Enter, Key::ArrowDown, Key::ArrowUp] {
            if ctx.input_mut(|i| !i.modifiers.any() && i.consume_key(Modifiers::NONE, key)) {
                if key == Key::Escape {
                    if view.search.is_empty() {
                        ctx.memory_mut(|m| m.surrender_focus(id));
                    } else {
                        view.search.clear();
                        view.scroll = true;
                    }
                } else {
                    view.search_key = Some(key);
                }
                return true;
            }
        }
        false
    }

    pub(crate) fn specification_return_button(&mut self, ui: &mut Ui) {
        if !crate::style::dark_focus() || crate::lang::get() != crate::lang::Lang::Russian {
            return;
        }
        let Some((project, _, saved)) = &self.specification_return else { return };
        if *project != self.session.model.uid || self.specification.is_some() {
            self.specification_return = None;
            return;
        }
        let back = if saved.work { "Вернуться к ВОР" } else { "Вернуться к СО" };
        ui.horizontal(|ui| {
            if ui.button(back).on_hover_text("Alt+← · Найти позицию по составу объектов").clicked() {
                self.return_to_specification(false);
            }
            ui.weak("Alt+←");
            if ui.small_button("×").on_hover_text("Завершить просмотр позиции").clicked() {
                self.specification_return = None;
            }
        });
    }

    fn return_to_specification(&mut self, keyboard: bool) {
        let Some((_, pos, mut view)) = self.specification_return.take() else { return };
        let revision = self.session.revision();
        let old = view.cached.take();
        let target = if old.as_ref().is_some_and(|(rev, _)| *rev == revision) {
            view.cached = old;
            Some(pos)
        } else {
            let previous = old.as_ref().and_then(|(_, value)| value.as_ref().ok()).map(|v| &v["items"][pos - 1]);
            previous.and_then(|item| {
                let switched = if let Some(old) = &view.passage {
                    let new = PassageSource::for_mark(&self.session, item["mark"].as_str()?)?;
                    // The same route can cross different hosts with a reused mark.
                    if old.host != new.host || old.routes != new.routes {
                        return None;
                    }
                    old.opening.is_some() != new.opening.is_some()
                } else {
                    false
                };
                find_position(item, view.report(&mut self.session).ok()?, switched)
            })
        };
        view.narrow = false;
        view.keyboard_focus = keyboard && !view.proof.open;
        view.changed = target.is_none();
        let from_page = !view.work && view.proof.return_page(pos).is_some();
        view.focus = target.map(|n| (revision, n));
        view.scroll = true;
        if let Some(n) = target
            && from_page
        {
            view.proof.resume(n);
        }
        if std::mem::take(&mut view.restore_sheets) && self.focus_layout.navigator.is_none() {
            self.focus_layout.navigator = Some(crate::engineer::layout::Navigator::Sheets);
        }
        self.specification = Some(*view);
    }

    fn open_specification(&mut self) {
        self.specification.get_or_insert_with(|| SpecificationWindow { work: self.focus_layout.bill_of_quantities, ..Default::default() });
    }

    pub(crate) fn show_specification_row(&mut self, ctx: &egui::Context, position: usize) {
        let view = self.specification.get_or_insert_with(Default::default);
        view.proof.open = false;
        view.work = false;
        view.search.clear();
        view.scroll = true;
        view.focus = Some((self.session.revision(), position));
        ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, egui::Id::new(t(msg!("Specification and work quantities")))));
    }

    pub(crate) fn specification_window(&mut self, ctx: &egui::Context) {
        let Some(view) = &mut self.specification else { return };
        let mut open = true;
        let mut members = None;
        let mut save = None;
        let dark = crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian;
        view.proof.open &= dark;
        let on_plan = self.interface == crate::settings::Interface::Engineer;
        let mut window = egui::Window::new(t(msg!("Specification and work quantities"))).open(&mut open).default_size([840., 460.]);
        let mut bounds = ctx.content_rect();
        if dark && on_plan && bounds.height() >= 560. {
            bounds.max.y -= 48.;
            window = window.constrain_to(bounds);
        }
        window.show(ctx, |ui| {
            // A newly floating palette also asks to be on top in its first frame.
            // Raise the report once on the following frame, leaving later clicks in control.
            let narrow = dark && on_plan && ctx.content_rect().width() < 840.;
            if narrow && view.raise_next {
                ctx.move_to_top(ui.layer_id());
                ctx.request_repaint();
            }
            view.raise_next = narrow && !view.narrow;
            view.narrow = narrow;
            if view.raise_next {
                ctx.request_repaint();
            }
            let mut places = self.report_places;
            ui.horizontal_wrapped(|ui| {
                for (work, label) in [(false, t(msg!("Specification"))), (true, t(msg!("Bill of quantities")))] {
                    let tab = ui.selectable_label(!view.proof.open && view.work == work, label);
                    if !view.proof.open && (work == view.work || tab.has_focus()) {
                        Self::panel_target(&tab, PanelFocus::Spec);
                    }
                    if tab.clicked() {
                        if work != view.work {
                            view.scroll = true;
                            if view.focus.is_some() {
                                view.search.clear();
                            }
                        }
                        view.work = work;
                        self.focus_layout.bill_of_quantities = work;
                        view.proof.open = false;
                    }
                }
                if dark && ui.selectable_label(view.proof.open, "СО · PDF").on_hover_text("Спецификация без титульного листа").clicked()
                {
                    view.proof.open = true;
                }
                if view.proof.open {
                    return;
                }
                ui.label(t(msg!("Decimal Places")));
                if ui.add(egui::DragValue::new(&mut places).range(0..=6)).changed() {
                    self.report_places = places;
                }
            });
            ui.separator();
            if view.proof.open {
                let revision = self.session.revision();
                if view.cached.as_ref().is_none_or(|(rev, _)| *rev != revision) {
                    let _ = view.report(&mut self.session);
                }
                let report = view.cached.as_ref().and_then(|(_, v)| v.as_ref().ok());
                save = view.proof.show(ui, &self.session.model, revision, report);
                if let Some(position) = view.proof.jump.take() {
                    view.proof.open = false;
                    view.work = false;
                    view.search.clear();
                    view.focus = Some((revision, position));
                    view.scroll = true;
                }
                return;
            }
            if view.changed && dark {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(ui.visuals().warn_fg_color, "Состав позиции изменился. Выберите строку заново.");
                    if ui.small_button("×").clicked() {
                        view.changed = false;
                    }
                });
            }
            let work = view.work;
            let keyboard_focus = std::mem::take(&mut view.keyboard_focus);
            let mut query = String::new();
            let viewport = ui.available_width();
            let compact = dark && on_plan && !work && (viewport < 810. || egui::TextStyle::Body.resolve(ui.style()).size > 14.);
            let mut show_keys = false;
            let hints = "↑ ↓  Выбор   Enter  На плане   Esc  Сброс";
            if dark && !work {
                ui.horizontal_wrapped(|ui| {
                    let label = ui.label("Поиск в СО");
                    let input = ui
                        .add(
                            egui::TextEdit::singleline(&mut view.search)
                                .id(egui::Id::new("spec-search"))
                                .event_filter(egui::EventFilter {
                                    horizontal_arrows: true,
                                    vertical_arrows: true,
                                    escape: true,
                                    tab: false,
                                })
                                .hint_text("Наименование, марка или артикул")
                                .desired_width(266.)
                                .char_limit(120),
                        )
                        .labelled_by(label.id);
                    if keyboard_focus {
                        input.request_focus();
                        ui.ctx().request_repaint();
                    }
                    if input.changed() {
                        view.focus = None;
                    }
                    if !view.search.is_empty() && ui.small_button("Сбросить поиск").clicked() {
                        view.search.clear();
                        view.scroll = true;
                        input.request_focus();
                        ui.ctx().request_repaint();
                    }
                    show_keys = compact && input.has_focus();
                    if !show_keys {
                        ui.weak(if input.has_focus() { hints } else { "Ctrl+F" });
                    }
                });
                query = view.search.trim().to_lowercase();
            }
            let focus = view.focus.filter(|(rev, _)| *rev == self.session.revision()).map(|(_, n)| n);
            let scroll = std::mem::take(&mut view.scroll);
            if focus.is_none() {
                view.focus = None;
            }
            let page = focus.and_then(|pos| view.proof.return_page(pos));
            let mut return_to_proof = false;
            let key = view.search_key.take();
            let mut cursor = SpecCursor { focus, scroll, key, compact };
            let revision = self.session.revision();
            match view.report(&mut self.session) {
                Err(error) => {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                Ok(report) => {
                    if dark
                        && !work
                        && let (Some(page), Some(pos)) = (page, focus)
                    {
                        ui.horizontal_wrapped(|ui| {
                            return_to_proof = ui.button(format!("К листу СО · {page}")).clicked();
                            ui.strong(format!("Позиция {pos}"));
                            if let Some(fields) = report_display::missing_fields(&report["items"][pos - 1]) {
                                ui.colored_label(ui.visuals().warn_fg_color, format!("Не заполнено · {fields}"));
                            }
                        });
                    }
                    let items = report["items"].as_array().map_or(&[][..], Vec::as_slice);
                    let filtered = if work { Vec::new() } else { spec_matches(report, items, &query) };
                    if !query.is_empty() || show_keys {
                        ui.horizontal_wrapped(|ui| {
                            if !query.is_empty() {
                                ui.weak(format!("Найдено позиций · {} из {}", filtered.len(), items.len()));
                            }
                            if show_keys {
                                ui.weak(hints);
                            }
                        });
                    }
                    egui::ScrollArea::new([!compact, !(work && dark && on_plan)]).id_salt(work).auto_shrink([false, false]).show(
                        ui,
                        |ui| {
                            if work {
                                if dark && on_plan {
                                    ui.set_width(viewport.max(460.));
                                }
                                // A button at the same screen position can represent different work after an edit.
                                members = ui
                                    .push_id(revision, |ui| work_rows(ui, report, places, &cursor, keyboard_focus, dark && on_plan))
                                    .inner;
                            } else {
                                members = spec_rows(ui, report, &mut cursor, places, on_plan, &filtered, !query.is_empty());
                            }
                        },
                    );
                }
            }
            if key.is_some() {
                view.focus = cursor.focus.map(|n| (self.session.revision(), n));
                if members.is_some() {
                    ui.memory_mut(|m| m.surrender_focus(egui::Id::new("spec-search")));
                }
            }
            if return_to_proof {
                view.proof.open = true;
            }
        });
        if let Some(proof) = save {
            let revision = self.session.revision();
            let dialog = rfd::AsyncFileDialog::new().add_filter("PDF", &["pdf"]).set_file_name("СО.pdf");
            self.ask_file(ctx, dialog, true, move |app, path| {
                let result = if app.session.revision() != revision {
                    Err("Проект изменён. Проверьте листы заново.".into())
                } else if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf")) {
                    proof.save_pdf(&path)
                } else {
                    Err("Для спецификации выберите файл с расширением .pdf".into())
                };
                app.status = match result {
                    Ok(()) => crate::Status { text: format!("Сохранено · {}", path.display()), error: false },
                    Err(text) => crate::Status { text, error: true },
                };
            });
        }
        if let Some(PlanRow { pos, ids, cable, work }) = members {
            if dark
                && (cable.is_some() || work.is_some())
                && self.focus_layout.navigator == Some(crate::engineer::layout::Navigator::Sheets)
            {
                self.focus_layout.navigator = None;
                if let Some(view) = &mut self.specification {
                    view.restore_sheets = true;
                }
            }
            if let Some(view) = &mut self.specification {
                view.passage = work.as_ref().and_then(|(mark, _)| PassageSource::for_mark(&self.session, mark));
            }
            self.show_schedule_row(ctx, &ids, cable, work);
            if dark {
                self.specification_return = self.specification.take().map(|view| (self.session.model.uid, pos, Box::new(view)));
            }
            open = false;
        }
        if !open {
            self.specification = None;
        }
    }
}

// Positions may be renumbered by grouping. Only follow an unambiguous
// match of the same members, never an old ordinal after a model edit.
fn find_position(item: &Value, report: &Value, switched: bool) -> Option<usize> {
    fn guids(v: &Value) -> Option<std::collections::BTreeSet<&str>> {
        v["guids"].as_array()?.iter().map(Value::as_str).collect()
    }
    let original = guids(item)?;
    if original.is_empty() {
        return None;
    }
    let mut matches = report["items"].as_array()?.iter().filter(|row| {
        row["kind"] == item["kind"]
            && (item["kind"] != "penetration" || (row["work"] == item["work"] && row["mark"] == item["mark"]))
            && ((switched && item["kind"] == "penetration") || guids(row).as_ref() == Some(&original))
    });
    let first = matches.next()?["position"].as_u64()? as usize;
    matches.next().is_none().then_some(first)
}

fn quantity_label(quantity: &Value, unit: &str, places: usize) -> String {
    let Some(quantity) = quantity.as_f64() else { return "—".into() };
    let unit = match unit {
        "pcs" | "шт." => t(msg!("pcs")),
        "m" | "м" => t(msg!("m")),
        other => other,
    };
    let number = report_display::number(Some(quantity), places);
    if unit.is_empty() { number } else { format!("{number} {unit}") }
}

fn work_rows(ui: &mut Ui, report: &Value, places: usize, cursor: &SpecCursor, keyboard_focus: bool, on_plan: bool) -> Option<PlanRow> {
    let mut members = None;
    let Some(rows) = report["work"].as_array().filter(|v| !v.is_empty()) else {
        ui.weak(t(msg!("No sleeve installation or sealing work in this project.")));
        return None;
    };
    let headers = [
        msg!("Position"),
        msg!("Network section"),
        msg!("System"),
        msg!("Mark"),
        msg!("Work description"),
        msg!("Material"),
        msg!("Quantity"),
        msg!("Status"),
        msg!("Article"),
    ];
    let cells = |r: &Value| {
        let field = |key: &str| r[key].as_str().unwrap_or_default().to_owned();
        let work = match r["work"].as_str().unwrap_or_default() {
            "Монтаж закладной" => t(msg!("Install sleeve")).to_owned(),
            "Заделка проходки" => t(msg!("Seal penetration")).to_owned(),
            _ => field("work"),
        };
        let status = match r["status"].as_str().unwrap_or_default() {
            "Согласовано" => t(msg!("Approved")).to_owned(),
            "Создано" => t(msg!("Created")).to_owned(),
            "Запрещено" => t(msg!("Blocked")).to_owned(),
            "Задание" => t(msg!("Requested")).to_owned(),
            _ => field("status"),
        };
        [
            field("album"),
            field("network"),
            field("mark"),
            work,
            field("material"),
            quantity_label(&r["quantity"], r["unit"].as_str().unwrap_or_default(), places),
            status,
            field("article"),
        ]
    };
    if !on_plan {
        egui::Grid::new("work-rows").striped(true).max_col_width(108.).spacing([10., 6.]).show(ui, |ui| {
            for label in headers {
                ui.strong(t(label));
            }
            ui.end_row();
            for r in rows {
                ui.label(r["position"].to_string());
                for cell in cells(r) {
                    ui.label(cell);
                }
                ui.end_row();
            }
        });
        return None;
    }
    let font = egui::TextStyle::Body.resolve(ui.style()).size;
    let stacked = ui.available_width() < 810.
        || font > 14.
        || rows.iter().any(|r| ["material", "article"].iter().any(|key| r[key].as_str().is_some_and(|v| v.chars().count() > 24)));
    let mut reveal = false;
    ui.horizontal_wrapped(|ui| {
        ui.set_min_height(22.);
        ui.weak(format!("Работ · {}", rows.len()));
        if let Some(pos) = cursor.focus
            && let Some(row) = rows.iter().find(|r| r["position"].as_u64() == Some(pos as u64))
        {
            ui.strong(format!("№{pos} · {} · {}", row["mark"].as_str().unwrap_or_default(), row["work"].as_str().unwrap_or_default()));
            reveal = ui.small_button("К строке").clicked();
        } else {
            ui.weak("Монтаж закладных и заделка проходок. Длины кабелей — в спецификации.");
        }
    });
    // Share column widths and horizontal scroll while only the rows scroll vertically.
    let position = (font * 7.5).max(100.);
    let status = (font * 7.).max(104.);
    let details = (ui.available_width() - position - status - 34.).max(135.);
    let widths = [96., 74., 64., 62., 107., 92., 64., 85., 88.];
    ui.spacing_mut().item_spacing.x = 8.;
    let label = |ui: &mut Ui, width, text| {
        ui.allocate_ui_with_layout(egui::vec2(width, 20.), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(width);
            ui.add(egui::Label::new(text).wrap());
        });
    };
    ui.horizontal(|ui| {
        if stacked {
            for (title, width) in [("Позиция", position), ("Работа и материал", details), ("Состояние", status)]
            {
                label(ui, width, egui::RichText::new(title).strong());
            }
        } else {
            for (title, width) in headers.into_iter().zip(widths) {
                label(ui, width, egui::RichText::new(t(title)).strong());
            }
        }
    });
    ui.separator();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for (index, r) in rows.iter().enumerate() {
            let pos = r["position"].as_u64().unwrap_or_default() as usize;
            let selected = cursor.focus == Some(pos);
            let fill = if selected {
                ui.visuals().selection.bg_fill.gamma_multiply(0.48)
            } else if index % 2 == 1 {
                ui.visuals().faint_bg_color
            } else {
                egui::Color32::TRANSPARENT
            };
            egui::Frame::NONE.fill(fill).inner_margin(egui::Margin::symmetric(0, 2)).show(ui, |ui| {
                let mut plan = |ui: &mut Ui, width| {
                    let item = &report["items"][pos.saturating_sub(1)];
                    if item["position"] == r["position"]
                        && let Some(ids) = item["elements"].as_array().filter(|ids| !ids.is_empty())
                    {
                        let caption = if selected { format!("▶ {pos} · План") } else { format!("№{pos} · План") };
                        let button = ui
                            .add_sized([width, 20.], egui::Button::new(caption).small().selected(selected))
                            .on_hover_text(format!("Показать на плане · Объектов {}", ids.len()));
                        if selected && (keyboard_focus || reveal) {
                            button.request_focus();
                            ui.ctx().request_repaint();
                        }
                        if selected && (cursor.scroll || reveal) {
                            button.scroll_to_me(Some(egui::Align::Center));
                        }
                        if button.clicked() {
                            button.surrender_focus();
                            let work = r["mark"].as_str().zip(r["work"].as_str()).map(|(mark, name)| (mark.to_owned(), name.to_owned()));
                            members = Some(PlanRow { pos, ids: ids.iter().filter_map(Value::as_u64).collect(), cable: None, work });
                        }
                    } else {
                        ui.add_sized([width, 20.], egui::Label::new(r["position"].to_string()));
                    }
                };
                if stacked {
                    let [album, network, mark, work, material, quantity, state, article] = cells(r);
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(position);
                            plan(ui, position);
                            ui.strong(mark);
                            ui.weak(format!("{album} · {network}"));
                        });
                        ui.vertical(|ui| {
                            ui.set_width(details);
                            ui.strong(work);
                            ui.add(egui::Label::new(material).wrap());
                            if !article.is_empty() {
                                ui.add(egui::Label::new(article).wrap()).on_hover_text("Артикул");
                            }
                        });
                        ui.vertical(|ui| {
                            ui.set_width(status);
                            ui.label(state);
                            ui.strong(quantity);
                        });
                    });
                } else {
                    ui.horizontal(|ui| {
                        plan(ui, widths[0]);
                        for (text, width) in cells(r).into_iter().zip(&widths[1..]) {
                            label(ui, *width, egui::RichText::new(text));
                        }
                    });
                }
            });
        }
    });
    members
}

struct PlanRow {
    pos: usize,
    ids: Vec<bimcraft_core::model::Id>,
    cable: Option<(String, f64)>,
    work: Option<(String, String)>,
}

struct SpecCursor {
    focus: Option<usize>,
    scroll: bool,
    key: Option<Key>,
    compact: bool,
}

fn spec_matches<'a>(report: &'a Value, items: &'a [Value], query: &str) -> Vec<&'a Value> {
    // Match the displayed product fields without changing report positions or export contents.
    items
        .iter()
        .filter(|item| {
            if query.is_empty() {
                return true;
            }
            let pos = item["position"].as_u64().unwrap_or_default() as usize;
            let row = &report["rows"][pos.saturating_sub(1)];
            [&item["name"], &row[1], &row[2], &row[3], &row[4]].iter().filter_map(|v| v.as_str()).any(|v| v.to_lowercase().contains(query))
        })
        .collect()
}

fn compact_spec_row(
    ui: &mut Ui,
    row: &Value,
    selected: bool,
    quantity: String,
    position: impl FnOnce(&mut Ui),
    product: impl FnOnce(&mut Ui),
) {
    let font = egui::TextStyle::Body.resolve(ui.style()).size;
    let left = (font * 7.6).max(112.);
    let right = (font * 4.8).max(76.);
    let details = (ui.available_width() - left - right - 2. * ui.spacing().item_spacing.x - 12.).max(100.);
    let fill = if selected { ui.visuals().selection.bg_fill.gamma_multiply(0.48) } else { ui.visuals().faint_bg_color };
    egui::Frame::NONE.fill(fill).inner_margin(egui::Margin::symmetric(0, 4)).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(left);
                position(ui);
            });
            ui.vertical(|ui| {
                ui.set_width(details);
                product(ui);
                let article = row[3].as_str().unwrap_or_default();
                if !article.is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(article).strong()).wrap()).on_hover_text("Артикул");
                }
                let brand = row[2].as_str().unwrap_or_default();
                let maker = row[4].as_str().unwrap_or_default();
                ui.horizontal_wrapped(|ui| {
                    if !brand.is_empty() {
                        ui.weak(if brand == maker { "Марка и изготовитель" } else { "Марка" });
                        ui.label(brand);
                    }
                    if !maker.is_empty() && maker != brand {
                        ui.weak("Изготовитель");
                        ui.label(maker);
                    }
                });
            });
            ui.vertical(|ui| {
                ui.set_width(right);
                ui.weak("Кол-во");
                ui.strong(quantity);
            });
        });
    });
}

fn spec_rows(
    ui: &mut Ui,
    report: &Value,
    cursor: &mut SpecCursor,
    places: usize,
    on_plan: bool,
    filtered: &[&Value],
    searching: bool,
) -> Option<PlanRow> {
    let mut members = None;
    let items = report["items"].as_array().map_or(&[][..], Vec::as_slice);
    if items.is_empty() {
        ui.weak(t(msg!("None yet")));
    }
    let mut activate = false;
    if let Some(key) = cursor.key {
        let position = |item: &&Value| item["position"].as_u64().map(|p| p as usize);
        let current = filtered.iter().position(|item| position(item) == cursor.focus);
        let next = match key {
            Key::ArrowDown => Some(current.map_or(0, |n| (n + 1).min(filtered.len().saturating_sub(1)))),
            Key::ArrowUp => Some(current.map_or_else(|| filtered.len().saturating_sub(1), |n| n.saturating_sub(1))),
            Key::Enter => {
                activate = current.is_some() || filtered.len() == 1;
                Some(current.unwrap_or(0))
            }
            _ => None,
        };
        cursor.focus = next.and_then(|n| filtered.get(n)).and_then(position);
        cursor.scroll = true;
    }
    let focus = cursor.focus;
    let scroll = cursor.scroll;
    let mut group = "";
    for section in filtered.chunk_by(|a, b| a["group"] == b["group"] && a["section"] == b["section"]) {
        let first = &section[0];
        let owner = first["group"].as_str().unwrap_or_default();
        if group != owner {
            group = owner;
            ui.heading(group);
        }
        let title = first["section"].as_str().unwrap_or_default();
        ui.strong(quantity::label(title.strip_prefix(group).and_then(|s| s.strip_prefix(" / ")).unwrap_or(title)));
        let mut rows = |ui: &mut Ui| {
            if !cursor.compact {
                if on_plan {
                    ui.strong(t(msg!("Row members")));
                }
                for label in [msg!("Position"), msg!("Name"), msg!("Brand"), msg!("Quantity"), msg!("Article"), msg!("Manufacturer")] {
                    ui.strong(t(label));
                }
                ui.end_row();
            }
            for item in section {
                let i = item["position"].as_u64().unwrap_or_default().saturating_sub(1) as usize;
                let row = &report["rows"][i];
                let mut position = |ui: &mut Ui| {
                    if on_plan {
                        // Quantity can include reserves or material lengths. Only the report owns row membership.
                        if let Some(ids) = item["elements"].as_array().filter(|ids| !ids.is_empty()) {
                            if ui
                                .add(
                                    egui::Button::new(format!("{} · {}", t(msg!("On plan")), ids.len()))
                                        .small()
                                        .selected(focus == Some(i + 1)),
                                )
                                .clicked()
                                || (activate && focus == Some(i + 1))
                            {
                                let cable = item["length_mm"].as_f64().filter(|_| item["kind"] == "wire").map(|mm| {
                                    let article = row[3].as_str().filter(|s| !s.trim().is_empty()).unwrap_or("Без артикула");
                                    (article.to_owned(), mm)
                                });
                                members =
                                    Some(PlanRow { pos: i + 1, ids: ids.iter().filter_map(Value::as_u64).collect(), cable, work: None });
                            }
                        } else {
                            ui.label("—");
                        }
                    }
                    let number = |ui: &mut Ui| {
                        if focus == Some(i + 1) {
                            let pos = ui.colored_label(ui.visuals().selection.stroke.color, format!("▶ {}", i + 1));
                            if scroll {
                                pos.scroll_to_me(Some(egui::Align::Center));
                            }
                        } else {
                            ui.label(row[0].to_string());
                        }
                    };
                    if cursor.compact {
                        ui.horizontal(|ui| {
                            ui.weak("Поз.");
                            number(ui);
                        });
                    } else {
                        number(ui);
                    }
                };
                let product = |ui: &mut Ui| {
                    let name = row[1].as_str().unwrap_or_default();
                    // A product description overrides the catalogue name and belongs to the project.
                    if on_plan && item["name"].as_str() == Some(name) {
                        let display = match (item["kind"].as_str(), name.split_once(": ")) {
                            (Some("equipment"), Some((family, ty))) => format!("{}: {}", t(family), t(ty)),
                            (Some("wire" | "carrier"), _) => t(name).to_owned(),
                            _ => name.to_owned(),
                        };
                        if display != name {
                            ui.label(display).on_hover_text(name);
                        } else {
                            ui.label(name);
                        }
                    } else {
                        ui.label(name);
                    }
                };
                let quantity = quantity_label(&row[6], row[5].as_str().unwrap_or_default(), places);
                if cursor.compact {
                    compact_spec_row(ui, row, focus == Some(i + 1), quantity, position, product);
                } else {
                    position(ui);
                    product(ui);
                    ui.label(row[2].as_str().unwrap_or_default());
                    ui.label(quantity);
                    for col in [3, 4] {
                        ui.label(row[col].as_str().unwrap_or_default());
                    }
                    ui.end_row();
                }
            }
        };
        if cursor.compact {
            rows(ui);
        } else {
            egui::Grid::new(("spec-rows", first["position"].as_u64())).striped(true).max_col_width(142.).spacing([10., 5.]).show(ui, rows);
        }
        ui.add_space(6.);
    }
    let notes = |ui: &mut Ui| {
        for reference in report["references"].as_array().into_iter().flatten() {
            ui.label(format!(
                "{} → {}",
                reference["group"].as_str().unwrap_or_default(),
                reference["section"].as_str().unwrap_or_default()
            ));
        }
        for (index, warning) in report["diagnostics"].as_array().into_iter().flatten().enumerate() {
            let text = report["diagnostic_positions"][index]
                .as_u64()
                .and_then(|n| n.checked_sub(1))
                .and_then(|i| items.get(i as usize))
                .and_then(report_display::product_warning)
                .unwrap_or_else(|| specification_warning(warning.as_str().unwrap_or_default()));
            ui.colored_label(ui.visuals().warn_fg_color, text);
        }
    };
    let warnings = report["diagnostics"].as_array().map_or(0, Vec::len);
    if !searching {
        notes(ui);
    } else if warnings > 0 || report["references"].as_array().is_some_and(|r| !r.is_empty()) {
        ui.separator();
        ui.collapsing(format!("Вся СО · замечаний {warnings}"), notes);
    }
    members
}

fn edit_groups(ui: &mut Ui, groups: &mut Vec<Group>) {
    let count = groups.len();
    let mut reorder = None;
    let mut transfer = None;
    let mut remove = None;
    let mut swap = None;
    let mut discard = None;
    for (i, g) in groups.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            let (_, drop) = ui.dnd_drop_zone::<(usize, usize), _>(egui::Frame::group(ui.style()), |ui| {
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut g.name);
                    if ui.add_enabled(i > 0, egui::Button::new("↑")).clicked() {
                        reorder = Some((i, i - 1));
                    }
                    if ui.add_enabled(i + 1 < count, egui::Button::new("↓")).clicked() {
                        reorder = Some((i, i + 1));
                    }
                    if ui.small_button(t(msg!("Remove group"))).clicked() {
                        discard = Some(i);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    for (j, code) in g.systems.iter().enumerate() {
                        ui.dnd_drag_source(ui.id().with(j), (i, j), |ui| {
                            egui::Frame::group(ui.style()).show(ui, |ui| {
                                ui.label(quantity::label(&quantity::key(code)));
                            });
                        });
                    }
                });
                ui.collapsing(t(msg!("System codes and order")), |ui| {
                    let size = g.systems.len();
                    for (j, code) in g.systems.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.text_edit_singleline(code);
                            if ui.add_enabled(j > 0, egui::Button::new("↑")).clicked() {
                                swap = Some((i, j, j - 1));
                            }
                            if ui.add_enabled(j + 1 < size, egui::Button::new("↓")).clicked() {
                                swap = Some((i, j, j + 1));
                            }
                            if ui.small_button("×").clicked() {
                                remove = Some((i, j));
                            }
                        });
                    }
                    if ui.button(t(msg!("Add system"))).clicked() {
                        g.systems.push(String::new());
                    }
                });
            });
            if let Some(source) = drop {
                transfer = Some((*source, i));
            }
        });
    }
    if let Some(((a, b), target)) = transfer {
        if a != target && groups.get(a).is_some_and(|g| b < g.systems.len()) {
            let code = groups[a].systems.remove(b);
            groups[target].systems.push(code);
        }
    } else if let Some((i, a, b)) = swap {
        groups[i].systems.swap(a, b);
    } else if let Some(i) = discard {
        groups.remove(i);
    } else if let Some((i, j)) = remove {
        groups[i].systems.remove(j);
    } else if let Some((a, b)) = reorder {
        groups.swap(a, b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_specification_and_work_follow_edits_and_undo_from_one_revision() {
        let mut s = bimcraft_core::engine::Session::new();
        let rows = s
            .script(
                r#"
            @wall = wall {"points":[[0,0],[6000,0]],"height":3000}
            @tray = cable_carrier {"points":[[3000,-2400],[3000,2400]],"offset":1800,"type":"Tray 100 x 50"}
            wire {"in_carrier":"@tray.ids.0","system":"sps"}
            wire {"in_carrier":"@tray.ids.0","system":"soue_light"}
            passage {"host":"@wall.ids.0","route":"@tray.ids.0","insert":"D110","seal":"Seal","width":500,"height":400}
        "#,
            )
            .unwrap();
        let mut view = SpecificationWindow::default();
        let rev = s.revision();
        let original = view.report(&mut s).unwrap().clone();
        assert_eq!(s.revision(), rev);
        assert_eq!(original["items"].as_array().unwrap().iter().filter(|v| v["kind"] == "carrier").count(), 1);
        assert_eq!(original["work"].as_array().unwrap().len(), 2);
        s.execute("passage", &json!({"mark":rows[4]["mark"],"installer":"ИОС1","insert":"D160"})).unwrap();
        let changed = view.report(&mut s).unwrap();
        let work = changed["work"].as_array().unwrap();
        assert_eq!(work.len(), 2);
        assert!(work.iter().all(|r| r["album"] == "ИОС1"));
        let sleeve = work.iter().find(|r| r["material"] == "D160").unwrap();
        assert_eq!(changed["rows"][sleeve["position"].as_u64().unwrap() as usize - 1][1], "D160");
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(view.report(&mut s).unwrap(), &original);
    }
}

#[cfg(test)]
mod presentation_tests {
    use super::*;
    use crate::lang::{self, Lang};

    #[test]
    fn quantities_keep_the_report_and_localize_visible_units_and_precision() {
        let row = json!([4, "Wire 2.5", "КПС.01", "A.2", "", "m", 11.678392447889536]);
        let before = row.clone();
        let previous = lang::get();
        lang::set(Lang::Russian);
        assert_eq!(quantity_label(&row[6], "m", 3), "11,678 м");
        assert_eq!(quantity_label(&row[6], "м", 6), "11,678392 м");
        assert_eq!(quantity_label(&json!(2.0), "pcs", 3), "2 шт.");
        assert_eq!(quantity_label(&json!(0.00001), "m", 3), "<0,001 м");
        assert_eq!(quantity_label(&Value::Null, "m", 3), "—");
        assert_eq!(
            specification_warning("Wire 2.5: missing product fields brand, article"),
            "Wire 2.5 · Заполните карточку изделия в каталоге"
        );
        let product = json!({"name":"Wire 2.5","position":5,"type_guid":"id","missing_product_fields":["brand","article"]});
        assert_eq!(
            report_display::product_warning(&product).unwrap(),
            "№5 · Wire 2.5 · Заполните карточку изделия в каталоге · Марка, Артикул"
        );
        assert_eq!(
            specification_warning("№42 · Без КНС · Уточните исполнение и сертификат ОКЛ"),
            "№42 · Без КНС · Уточните исполнение и сертификат ОКЛ"
        );
        let article = "X.Y-1";
        assert_eq!(specification_warning(article), article);
        lang::set(Lang::English);
        assert_eq!(quantity_label(&row[6], "м", 3), "11.678 m");
        assert_eq!(quantity_label(&json!(2), "шт.", 3), "2 pcs");
        assert_eq!(row, before);
        lang::set(previous);
    }
}
