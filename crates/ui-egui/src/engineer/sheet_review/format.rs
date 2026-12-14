//! Preview the new paper before committing either its size or a local placement edit.
use super::{BimApp, Element, Id, Model, Sheet, sheet};
use crate::low_voltage_ui::PLAN_FORMATS;
use bimcraft_core::language::Language;
use serde_json::json;

impl BimApp {
    pub(super) fn paper_conflict_link(
        &self,
        ui: &mut egui::Ui,
        m: &Model,
        id: Id,
        hit: sheet::PaperConflict,
        number: Option<&str>,
    ) -> bool {
        let reason = Self::paper_reason(hit.obstacle);
        let short = |text: &str| {
            let mut chars = text.trim().lines().next().unwrap_or("Надпись").chars();
            let mut title: String = chars.by_ref().take(45).collect();
            if chars.next().is_some() {
                title.push('…');
            }
            title
        };
        let kind = match m.elements.get(hit.id) {
            Some(Element::Text(n)) => short(&n.text),
            Some(Element::Viewport(vp)) => format!("Вид {}", crate::lang::level_label(m.view_name(vp.view).unwrap_or_default())),
            Some(Element::Component(_)) => format!("Фасад {}", Self::rack_mark(m, hit.id)),
            Some(Element::ElectricalNode(n)) => format!("Узел {}", n.name),
            Some(Element::DetailLine(_)) => "Линия".to_owned(),
            Some(Element::FilledRegion(_)) => "Заливка".to_owned(),
            Some(Element::DetailGroup(_)) => "Группа".to_owned(),
            Some(Element::RepeatingDetail(_)) => "Повторяющийся элемент".to_owned(),
            _ => "Обозначение".to_owned(),
        };
        let prefix = number.map(|n| format!("{n} · ")).unwrap_or_default();
        let label = format!("{prefix}{reason} · {kind}");
        let mut hint = format!("Показать на исходном листе\nОбъект №{} · X {:.1} мм · Y {:.1} мм", hit.id, hit.at.0, hit.at.1);
        use sheet::PaperObstacle::{LeaderNote, Note, OnLeader};
        if let Note(peer) | LeaderNote(peer) | OnLeader(peer) = hit.obstacle
            && let Some(Element::Text(n)) = m.elements.get(peer)
        {
            hint.push_str(&format!("\nДругая надпись №{peer} · {}", short(&n.text)));
        }
        let response = ui.link(&label).on_hover_text(hint);
        if response.hovered() && self.sheet == Sheet::Paper(id) {
            self.mark_pointer(ui, hit.at, &label, true);
        }
        response.clicked()
    }

    pub(super) fn show_paper_conflict(&mut self, id: Id, hit: sheet::PaperConflict) {
        self.set_tool(super::Tool::Modify);
        self.open_sheet(Sheet::Paper(id));
        self.selection = vec![hit.id];
        if matches!(self.session.model.elements.get(hit.id), Some(Element::Viewport(_))) {
            self.fit();
            return;
        }
        // At a leader crossing keep the text grip and the arrowhead reachable together.
        if let Some(Element::Text(n)) = self.session.model.elements.get(hit.id)
            && let Some(tip) = n.leader
        {
            let l = hit.at.0.min(n.at.0).min(tip.0);
            let r = hit.at.0.max(n.at.0).max(tip.0);
            let b = hit.at.1.min(n.at.1).min(tip.1);
            let t = hit.at.1.max(n.at.1).max(tip.1);
            let scale = (self.view_rect.width() as f64 / (r - l + 60.)).min(self.view_rect.height() as f64 / (t - b + 40.));
            self.canvas.set_view(id, (l + r) * 0.5, (b + t) * 0.5, scale.clamp(0.1, 10.));
            return;
        }
        if self.focus_paper_detail() {
            return;
        }
        self.canvas.set_view(id, hit.at.0, hit.at.1, (self.view_rect.width() as f64 / 150.).clamp(2., 10.));
    }

    pub(crate) fn format_key(&mut self, id: Id) -> egui::Id {
        egui::Id::new(("paper-format", id, self.session.revision()))
    }

    pub(crate) fn cancel_paper_format(&mut self, ctx: &egui::Context) -> bool {
        let Sheet::Paper(id) = self.sheet else { return false };
        if !crate::style::dark_focus() || !self.selection.is_empty() || self.tool != super::Tool::Modify {
            return false;
        }
        let key = self.format_key(id);
        ctx.data_mut(|d| d.remove_temp::<String>(key).is_some())
    }

    pub(super) fn paper_format(&mut self, ui: &mut egui::Ui, m: &Model, id: Id) -> bool {
        let Some(paper) = m.sheet(id) else { return false };
        let caption = format!("Лист {} · {}", paper.number, paper.size);
        if !m.title_blocks.get(&paper.title_block).is_some_and(|t| t.spds_form3 && !t.template_border && t.drawing_area.is_none()) {
            ui.strong(caption);
            return false;
        }
        let key = self.format_key(id);
        let mut target = ui.data(|d| d.get_temp::<String>(key));
        ui.horizontal_wrapped(|ui| {
            ui.strong(caption);
            if target.is_some() {
                if ui.link("Закрыть").clicked() {
                    target = None;
                    ui.data_mut(|d| d.remove::<String>(key));
                }
            } else if ui.link("Формат…").clicked() {
                target = Some(paper.size.clone());
            }
        });
        let Some(mut size) = target else { return false };
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            ui.data_mut(|d| d.remove::<String>(key));
            return false;
        }
        ui.add(egui::Label::new(&paper.name).wrap());
        ui.horizontal_wrapped(|ui| {
            for (format, label) in PLAN_FORMATS {
                ui.selectable_value(&mut size, format.to_owned(), label);
            }
        });
        ui.data_mut(|d| d.insert_temp(key, size.clone()));
        if size == paper.size {
            ui.weak("Выберите новый формат листа");
            return true;
        }
        let cache = key.with(&size);
        let preview = ui.data(|d| d.get_temp::<sheet::FormatPreview>(cache)).or_else(|| {
            let result = sheet::preview_form3_format(m, id, &size, Language::Russian)?;
            ui.data_mut(|d| d.insert_temp(cache, result.clone()));
            Some(result)
        });
        let Some(preview) = preview else {
            ui.colored_label(ui.visuals().warn_fg_color, "Основная надпись не помещается на листе");
            return true;
        };
        let mut edits = vec![json!({"id":id,"size":size})];
        let mut apply = false;
        if !preview.details.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, format!("На {} · замечаний {}", size.replace('A', "А"), preview.details.len()));
            for hit in preview.details.iter().copied() {
                if self.paper_conflict_link(ui, m, id, hit, None) {
                    self.show_paper_conflict(id, hit);
                    return true;
                }
            }
        } else if preview.paper_details {
            ui.label("Проверьте ручное оформление листа. Его положение сохранится.");
        }
        if let Some((viewport, reason)) = preview.conflict {
            if let Some(Element::Viewport(vp)) = m.elements.get(viewport) {
                let name = crate::lang::level_label(m.view_name(vp.view).unwrap_or_default());
                ui.add(egui::Label::new(format!("{name} · {}", m.units.scale(vp.scale))).wrap());
            }
            ui.colored_label(ui.visuals().warn_fg_color, format!("На {} {reason}.", size.replace('A', "А")));
        } else if preview.details.is_empty() {
            ui.label("Положение и масштаб видов сохранятся");
            apply = ui.button(format!("Применить {}", size.replace('A', "А"))).clicked();
        }
        if let Some((vp, scale, at)) = preview.centred
            && let Some(Element::Viewport(current)) = m.elements.get(vp)
        {
            let mut edit = json!({"id":vp,"at":at});
            let label = if scale == current.scale {
                format!("Центрировать · {}", m.units.scale(scale))
            } else {
                if current.follow_scale {
                    ui.label("Масштаб размещения станет независимым.");
                }
                edit["scale"] = json!(scale);
                format!("Вписать · {}", m.units.scale(scale))
            };
            if ui
                .button(label)
                .on_hover_text("Центрировать план с подписью в выбранном формате. Масштаб исходного вида сохранится.")
                .clicked()
            {
                edits.push(edit);
                apply = true;
            }
        }
        if apply && !self.run_all("Формат листа", "modify", edits).is_empty() {
            ui.data_mut(|d| d.remove::<String>(key));
            self.fit();
        }
        true
    }
}
