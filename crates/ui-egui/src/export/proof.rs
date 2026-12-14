//! Non-blocking, advisory review of the sheets selected for PDF output.
//! Changing the preview never changes the job's sources or their order.
use super::*;
use crate::engineer::sheet_review::{Review, check_pages};
use bimcraft_core::model::Guid;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Placement {
    Header,
    Below,
    Beside,
}

#[derive(Default)]
pub(super) struct Proof {
    revision: Option<Guid>,
    of: Of,
    sources: Vec<Id>,
    index: usize,
    filter: String,
    preview_tab: bool,
    pending: Option<Receiver<Arc<Review>>>,
    report: Option<Arc<Review>>,
}

impl Proof {
    pub(super) fn update(&mut self, ctx: &Context, m: &Arc<Model>, revision: Guid, of: &Of, ids: &[Id]) {
        if self.revision != Some(revision) || of != &self.of || self.sources != ids {
            let keep = (&self.of == of).then(|| self.current()).flatten();
            *self = Self {
                revision: Some(revision),
                preview_tab: self.preview_tab,
                of: of.clone(),
                sources: ids.to_vec(),
                index: ids.iter().position(|id| Some(*id) == keep).unwrap_or(0),
                ..Self::default()
            };
            let sheets: Vec<_> = ids.iter().copied().filter(|&id| m.sheet(id).is_some()).collect();
            if sheets.is_empty() {
                self.sources.clear();
                return;
            }
            let scope = match of {
                Of::Set(name) => Some(name.clone()),
                _ => None,
            };
            let (tx, rx) = channel();
            let (model, repaint) = (Arc::clone(m), ctx.clone());
            self.pending = std::thread::Builder::new()
                .name("sheet-review".into())
                .spawn(move || {
                    let report = check_pages(&model, revision, scope, sheets, true);
                    let _ = tx.send(report);
                    repaint.request_repaint();
                })
                .ok()
                .map(|_| rx);
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(report) => {
                    self.report = Some(report);
                    self.pending = None;
                }
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
                Err(TryRecvError::Disconnected) => self.pending = None,
            }
        }
    }

    pub(super) fn current(&self) -> Option<Id> {
        self.sources.get(self.index).copied()
    }

    pub(super) fn tabs(&mut self, ui: &mut Ui) -> bool {
        let title = self.report.as_ref().map_or_else(|| "Просмотр".to_owned(), |r| format!("Просмотр · {}", r.count()));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.preview_tab, false, "Параметры");
            ui.selectable_value(&mut self.preview_tab, true, title).on_hover_text("Просмотр листов и число замечаний");
        });
        ui.separator();
        self.preview_tab
    }

    pub(super) fn choose(&mut self, ui: &mut Ui, m: &Model) {
        if self.sources.len() > 1 {
            let name = |i: usize| {
                let key = self.sources[i];
                m.sheet(key)
                    .map(|sh| format!("Лист {} · {}", sh.number, sh.name))
                    .unwrap_or_else(|| crate::lang::level_label(m.view_name(key).unwrap_or_default()).into_owned())
            };
            let position = |i: usize, label: &str| format!("{} / {}    {label}", i + 1, self.sources.len());
            let current = position(self.index, &name(self.index));
            let width = ui.available_width();
            let response = ComboBox::from_id_salt("proof-source")
                .width(width)
                .truncate()
                .selected_text(&current)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show_ui(ui, |ui| {
                    ui.set_width(width - 16.);
                    if self.sources.len() >= 10 {
                        let hint = "Номер или название листа";
                        let input = ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text(hint).desired_width(f32::INFINITY));
                        input.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, hint));
                    }
                    let query = self.filter.trim().to_lowercase();
                    let mut found = false;
                    for (i, &key) in self.sources.iter().enumerate() {
                        let title = name(i);
                        if !query.is_empty() && !title.to_lowercase().contains(&query) {
                            continue;
                        }
                        let text = position(i, &title);
                        found = true;
                        let warning = self.report.as_ref().is_some_and(|r| r.has_issues(key));
                        let label = if warning { RichText::new(&text).color(ui.visuals().warn_fg_color) } else { RichText::new(&text) };
                        if ui
                            .add(egui::Button::selectable(self.index == i, label).wrap())
                            .on_hover_text(if warning { "Есть замечания" } else { &text })
                            .clicked()
                        {
                            self.index = i;
                            ui.close();
                        }
                    }
                    if !found {
                        ui.weak("Нет совпадений");
                    }
                });
            response.response.on_hover_text(current);
            if response.inner.is_none() {
                self.filter.clear();
            }
        }
    }

    pub(super) fn controls(&mut self, app: &mut BimApp, ui: &mut Ui, placement: Placement) -> bool {
        let Some(id) = self.current() else { return false };
        let compact = placement == Placement::Header;
        let Some(report) = &self.report else {
            ui.weak(if self.pending.is_some() {
                "Проверяем листы…"
            } else {
                "Проверка листов недоступна"
            });
            return false;
        };
        if !compact {
            ui.horizontal_wrapped(|ui| {
                let count = report.count();
                let summary = format!("Замечаний на листах · {count}");
                if count == 0 {
                    ui.weak(summary);
                } else {
                    ui.colored_label(ui.visuals().warn_fg_color, summary);
                    let next = (1..self.sources.len())
                        .map(|offset| (self.index + offset) % self.sources.len())
                        .find(|&i| report.has_issues(self.sources[i]));
                    if let Some(next) = next
                        && ui.link(if report.has_issues(id) { "Следующий" } else { "К замечаниям" }).clicked()
                    {
                        self.index = next;
                    }
                }
            });
        }
        if self.current() != Some(id) {
            ui.ctx().request_repaint();
            return false;
        }
        if compact && app.session.model.sheet(id).is_none() {
            return false;
        }
        if !compact && report.has_issues(id) {
            return egui::ScrollArea::vertical()
                .id_salt(("proof-links", id))
                .max_height(if placement == Placement::Beside { 270. } else { 92. })
                .auto_shrink([false, true])
                .show(ui, |ui| report.paper_links(app, ui, id, false))
                .inner;
        }
        report.paper_links(app, ui, id, compact)
    }
}

/// Keep the dialog itself: destination, options, typed page list, and print-size
/// centre are session state. Do not retain rendered data from before the edit.
pub(crate) struct PrintReturn {
    dialog: Dialog,
    project: u64,
    source: Option<Guid>,
    sheet: Guid,
}

impl PrintReturn {
    fn valid(&self, m: &Model) -> bool {
        self.project == m.uid
            && self.dialog.source.is_none_or(|id| m.elements.get(id).is_some() && Some(m.guid(id)) == self.source)
            && m.sheet(self.sheet).is_some()
            && match &self.dialog.of {
                Of::Set(name) => m.print_sets.get(name).is_some_and(|s| s.views.contains(&self.sheet)),
                _ => true,
            }
    }
}

impl BimApp {
    pub(crate) fn print_or_resume(&mut self) {
        if crate::style::dark_focus()
            && crate::lang::get() == crate::lang::Lang::Russian
            && let Some(saved) = self.print_return.take()
            && saved.valid(&self.session.model)
        {
            self.export_dialog = Some(saved.dialog);
            return;
        }
        self.open_export(Some("pdf"));
    }

    pub(super) fn leave_for_repair(&mut self, mut dialog: Dialog) {
        let Some(id) = dialog.proof.current() else { return };
        let m = &self.session.model;
        let source = dialog.source.map(|s| m.guid(s));
        dialog.preview = Preview { detail: dialog.preview.detail, ..Preview::default() };
        self.print_return = Some(Box::new(PrintReturn { dialog, project: m.uid, source, sheet: m.guid(id) }));
    }

    pub(crate) fn print_return_button(&mut self, ui: &mut Ui) {
        if !crate::style::dark_focus() || crate::lang::get() != crate::lang::Lang::Russian {
            return;
        }
        let Some(saved) = self.print_return.as_ref() else { return };
        let m = &self.session.model;
        if saved.project != m.uid {
            self.print_return = None;
            return;
        }
        let valid = saved.valid(m);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(valid, egui::Button::new("Вернуться к печати"))
                .on_disabled_hover_text("Лист или комплект изменён. Откройте печать заново.")
                .clicked()
            {
                self.export_dialog = self.print_return.take().map(|saved| saved.dialog);
            }
            if ui.small_button("×").on_hover_text("Завершить проверку без печати").clicked() {
                self.print_return = None;
            }
        });
    }
}

#[cfg(test)]
impl Dialog {
    pub(crate) fn proof_ready(&self, key: Id) -> bool {
        self.preview_ready()
            && self.proof.report.is_some()
            && self.proof.current() == Some(key)
            && self.preview.of.is_some_and(|v| v.0 == Some(key))
    }
}

/// The source sheet has its own margins. An additional output margin may
/// clip the frame or format label even when the sheet fits on one page.
impl Dialog {
    pub(super) fn check_paper_edges(&mut self, ui: &mut Ui, m: &Model) {
        let Some(id) = self.proof.current() else { return };
        if !m.sheet(id).and_then(|s| m.title_blocks.get(&s.title_block)).is_some_and(|t| t.spds_form3) {
            return;
        }
        let Some(Ok(l)) = self.preview.layout(&self.options.page) else { return };
        let (_, size) = l.placed;
        let fits = size.0 <= f64::from(l.cols) * (l.paper.0 - 2. * l.margin) + 1e-6
            && size.1 <= f64::from(l.rows) * (l.paper.1 - 2. * l.margin) + 1e-6;
        if fits || l.margin == 0. {
            return;
        }
        ui.colored_label(ui.visuals().warn_fg_color, "Поля обрезают края листа")
            .on_hover_text("Проверьте рамку и обозначение формата. У листа СПДС уже есть свои поля.");
        if matches!(self.destination, Destination::File)
            && ui
                .button("Поля PDF · 0 мм")
                .on_hover_text("Убрать дополнительные поля для всего задания. Размер полей на чертеже сохранится.")
                .clicked()
        {
            self.options.page.margin = 0.;
        }
    }
}
