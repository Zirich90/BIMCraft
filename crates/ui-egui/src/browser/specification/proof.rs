//! Separate specification without a title page. The code belongs to this
//! preview, never to the project or a sheet in a graphical print set.
use super::{Guid, Ui, quantity};
use bimcraft_core::model::Model;
use quantity::SpecificationProof;
use std::sync::{
    Arc,
    mpsc::{self, Receiver, TryRecvError},
};

#[derive(Default, PartialEq)]
enum Detail {
    #[default]
    Page,
    Rows,
    Stamp,
}

#[derive(Default)]
pub(super) struct Proof {
    pub open: bool,
    code: Option<String>,
    prepared: Option<(Guid, String)>,
    pending: Option<Receiver<Result<SpecificationProof, String>>>,
    pub result: Option<Result<Arc<SpecificationProof>, String>>,
    index: usize,
    pub jump: Option<usize>,
    selected: Option<usize>,
    resume_position: Option<usize>,
    reveal: bool,
    detail: Detail,
}

impl Proof {
    pub fn resume(&mut self, position: usize) {
        self.open = true;
        self.resume_position = Some(position);
    }

    pub fn return_page(&self, position: usize) -> Option<usize> {
        (self.selected == Some(position)).then_some(self.index + 1)
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        m: &Arc<Model>,
        revision: Guid,
        report: Option<&serde_json::Value>,
    ) -> Option<Arc<SpecificationProof>> {
        let code = self.code.get_or_insert_with(|| {
            m.title_values
                .get("PROJECT_NUMBER")
                .filter(|s| !s.is_empty())
                .cloned()
                .unwrap_or_else(|| m.info_title_values().remove("PROJECT_NUMBER").unwrap_or_default())
        });
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Обозначение СО");
            let input = ui
                .add(egui::TextEdit::singleline(code).char_limit(80).desired_width(204.).hint_text("Шифр документа"))
                .labelled_by(label.id);
            if self.prepared.as_ref().is_some_and(|(_, old)| old != code) {
                refresh = ui.button("Обновить").clicked() || (input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            }
            ui.weak("Без титульного листа");
        });
        if refresh || self.prepared.as_ref().is_none_or(|(rev, _)| *rev != revision) {
            self.selected = None;
            self.prepared = Some((revision, code.clone()));
            self.result = None;
            let (send, recv) = mpsc::channel();
            let (model, key, ctx) = (Arc::clone(m), code.clone(), ui.ctx().clone());
            self.pending = Some(recv);
            if std::thread::Builder::new()
                .name("specification-pages".into())
                .spawn(move || {
                    let _ = send.send(quantity::specification_proof(&model, &key));
                    ctx.request_repaint();
                })
                .is_err()
            {
                self.pending = None;
                self.result = Some(Err("Не удалось начать подготовку листов".into()));
            }
        }
        if self.prepared.as_ref().is_some_and(|(_, old)| old != code) {
            ui.weak("Обновите листы после изменения обозначения.");
            return None;
        }
        if let Some(rx) = &self.pending {
            let result = match rx.try_recv() {
                Ok(v) => v.map(Arc::new),
                Err(TryRecvError::Empty) => {
                    ui.weak("Подготовка листов…");
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                    return None;
                }
                Err(TryRecvError::Disconnected) => Err("Подготовка листов прервана".into()),
            };
            self.result = Some(result);
            self.pending = None;
        }
        let proof = match self.result.as_ref()? {
            Ok(v) => v,
            Err(e) => {
                ui.colored_label(ui.visuals().warn_fg_color, e);
                return None;
            }
        };
        if let Some(position) = self.resume_position.take()
            && let Some(row) = proof.rows.iter().find(|r| r.position == position)
        {
            self.selected = Some(position);
            self.index = row.page;
            self.reveal = true;
        }
        let count = proof.pages.len();
        self.index = self.index.min(count - 1);
        let mut save = false;
        let original = self.index;
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(self.index > 0, egui::Button::new("Назад")).clicked() {
                self.index -= 1;
            }
            ui.label(format!("Лист {} из {count}", self.index + 1));
            if ui.add_enabled(self.index + 1 < count, egui::Button::new("Далее")).clicked() {
                self.index += 1;
            }
            ui.strong(if self.index == 0 { "Форма 3 · А3" } else { "Форма 6 · А3" });
            ui.separator();
            ui.selectable_value(&mut self.detail, Detail::Page, "Весь лист");
            ui.selectable_value(&mut self.detail, Detail::Rows, "Строки").on_hover_text("Перетаскивайте таблицу для просмотра граф");
            ui.selectable_value(&mut self.detail, Detail::Stamp, "Штамп");
            ui.separator();
            save = ui.button("Сохранить PDF…").clicked();
        });
        if original != self.index {
            self.selected = None;
        }
        let rows = &proof.rows[proof.rows.partition_point(|r| r.page < self.index)..proof.rows.partition_point(|r| r.page <= self.index)];
        let mut jump = None;
        ui.horizontal_wrapped(|ui| {
            if code.trim().is_empty() {
                ui.colored_label(ui.visuals().warn_fg_color, "Не заполнено обозначение СО");
            }
            if !proof.ready {
                ui.colored_label(ui.visuals().warn_fg_color, "Рабочий отчёт").on_hover_text("Проверьте замечания в спецификации");
            }
            let missing = rows.iter().filter(|r| r.incomplete);
            if let Some(next) = missing.clone().find(|r| Some(r.position) > self.selected).or_else(|| missing.clone().next()) {
                ui.label(format!("Уточнить на листе · {}", missing.count())).on_hover_text("Позиции с незаполненными полями каталога");
                if ui.link(format!("К позиции {}", next.position)).clicked() {
                    jump = Some(next.position);
                }
            }
        });
        let wire_summary = |pos: usize| -> Option<String> {
            let report = report?;
            let item = &report["items"][pos - 1];
            if item["kind"] != "wire" {
                return None;
            }
            let row = &report["rows"][pos - 1];
            let brand = row[2].as_str().filter(|s| !s.trim().is_empty()).unwrap_or("Марка не задана");
            let brand = match row[3].as_str().map(str::trim) {
                Some(code) if !code.is_empty() && !brand.contains(code) => format!("{brand} · {code}"),
                _ => brand.to_owned(),
            };
            let count = item["elements"].as_array()?.len();
            let total = super::quantity_label(&row[6], row[5].as_str()?, 3);
            Some(format!("№{pos} · {brand} · Отрезков {count} · Всего {total}"))
        };
        if self.detail != Detail::Stamp
            && let Some(pos) = self.selected.or_else(|| rows.first().filter(|_| rows.len() == 1).map(|r| r.position))
            && let Some(summary) = wire_summary(pos)
        {
            ui.label(summary).on_hover_text("Суммарная длина позиции с учётом заданного запаса");
        }
        let reveal = std::mem::take(&mut self.reveal);
        let paper = egui::vec2(420., 297.);
        let mut paint = |ui: &Ui, view: egui::Rect, scale: f32| {
            let origin = view.right_bottom() - paper * scale;
            let painter = ui.painter_at(view);
            painter.rect_filled(view, 0., egui::Color32::WHITE);
            let at = crate::canvas::Place { origin, k: scale / bimcraft_core::sheet::DENSITY as f32, paper: true, hide: None };
            crate::canvas::paint(&painter, at, &proof.pages[self.index], &[], None, false, &[]);
            if self.detail == Detail::Stamp {
                return;
            }
            for row in rows {
                let area = egui::Rect::from_min_size(origin + egui::vec2(20., row.top) * scale, egui::vec2(395., row.height) * scale);
                if reveal
                    && self.selected == Some(row.position)
                    && self.detail == Detail::Rows
                    && !painter.clip_rect().contains(area.left_center())
                {
                    ui.scroll_to_rect(egui::Rect::from_min_size(area.min, egui::vec2(80., area.height())), None);
                }
                let hit = area.intersect(painter.clip_rect());
                if !hit.is_positive() {
                    continue;
                }
                let pos = row.position;
                let response = ui.interact(hit, ui.id().with(("spec-position", pos)), egui::Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Открыть позицию {pos}")));
                if row.incomplete {
                    painter.rect_filled(
                        egui::Rect::from_min_max(area.left_top() - egui::vec2(5., 0.), area.left_bottom() - egui::vec2(2., 1.)),
                        1.,
                        ui.visuals().warn_fg_color,
                    );
                }
                if response.hovered() || self.selected == Some(pos) {
                    painter.rect_filled(area, 0., egui::Color32::from_rgba_unmultiplied(38, 133, 236, 40));
                    painter.rect_stroke(area, 0., egui::Stroke::new(1., egui::Color32::from_rgb(35, 106, 175)), egui::StrokeKind::Inside);
                }
                let hint = if row.incomplete {
                    format!("Позиция {pos} · Уточнить поля каталога")
                } else {
                    format!("Открыть позицию {pos}")
                };
                let hint = if let Some(summary) = wire_summary(pos) { format!("{summary}\n{hint}") } else { hint };
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint).clicked() {
                    jump = Some(pos);
                }
            }
        };
        if self.detail == Detail::Rows {
            egui::ScrollArea::both().id_salt(("spec-rows", self.index)).auto_shrink([false, false]).show(ui, |ui| {
                let scale = bimcraft_core::sheet::DENSITY as f32;
                let (view, _) = ui.allocate_exact_size(paper * scale, egui::Sense::hover());
                paint(ui, view, scale);
            });
        } else {
            let space = ui.available_size().max(egui::vec2(240., 160.));
            let (rect, _) = ui.allocate_exact_size(space, egui::Sense::hover());
            let size = if self.detail == Detail::Stamp { egui::vec2(195., 65.) } else { paper };
            let scale = (rect.width() / size.x).min(rect.height() / size.y);
            paint(ui, egui::Rect::from_center_size(rect.center(), size * scale), scale);
        }
        if let Some(pos) = jump {
            self.reveal = true;
            self.jump = Some(pos);
            self.selected = Some(pos);
        }
        save.then(|| Arc::clone(proof))
    }
}
