//! Move diagrams and cabinet elevations on paper independently of their plan placement.
use super::*;
use crate::low_voltage_ui::nodes::Placement;
use bimcraft_core::low_voltage::{nodes, rack::sheet::LayoutPlan};

impl BimApp {
    pub(super) fn selected_paper_detail(&self) -> Option<Id> {
        if !crate::style::dark_focus() || crate::lang::get() != crate::lang::Lang::Russian {
            return None;
        }
        let Sheet::Paper(sheet) = self.sheet else { return None };
        let &[id] = self.selection.as_slice() else { return None };
        let m = &self.session.model;
        if m.sheet(sheet)?.rack_views.iter().any(|v| v.cabinet == m.guid(id)) {
            return Some(id);
        }
        let Element::ElectricalNode(n) = m.elements.get(id)? else { return None };
        (n.detail.as_ref()?.sheet == m.guid(sheet)).then_some(id)
    }

    pub(crate) fn move_paper_detail(&mut self) -> bool {
        let Some(id) = self.selected_paper_detail() else { return false };
        self.set_tool(Tool::Modify);
        self.electrical_node_placing = Some(if matches!(self.session.model.elements.get(id), Some(Element::Component(_))) {
            Placement::Cabinet(id)
        } else {
            Placement::Diagram(id)
        });
        self.fit();
        true
    }

    pub(crate) fn placing_paper_detail(&mut self, ui: &mut Ui) -> bool {
        if let Some(Placement::Cabinet(id)) = self.electrical_node_placing {
            ui.strong(format!("Фасад · {}", Self::rack_mark(&self.session.model, id)));
            ui.label("Укажите верхний левый угол фасада.");
            ui.label("Таблица размещается автоматически.");
            if ui.button("Отменить размещение").clicked() {
                self.escape();
            }
            return true;
        }
        if let Some(Placement::Diagram(id)) = self.electrical_node_placing {
            if let Some(Element::ElectricalNode(n)) = self.session.model.elements.get(id) {
                ui.strong(format!("Схема · {}", n.name));
                ui.label("Укажите верхний левый угол схемы на листе.");
                if ui.button("Отменить размещение").clicked() {
                    self.escape();
                }
                return true;
            }
        }
        false
    }

    pub(crate) fn paper_detail_properties(&mut self, ui: &mut Ui) -> bool {
        if self.tool != Tool::Modify {
            return false;
        }
        let Some(id) = self.selected_paper_detail() else { return false };
        let m = &self.session.model;
        if let Sheet::Paper(sheet) = self.sheet
            && let Some(sh) = m.sheet(sheet)
            && let Some(v) = sh.rack_views.iter().find(|v| v.cabinet == m.guid(id))
        {
            ui.strong(format!("Фасад · {}", Self::rack_mark(m, id)));
            ui.label(format!("Лист {} · {}", sh.number, sh.size.replace('A', "А")));
            ui.label(format!("X {:.1} мм · Y {:.1} мм", v.at.0, v.at.1));
            if ui.button("Переместить фасад").on_hover_text("Шкаф и оборудование останутся на месте").clicked()
            {
                return self.move_paper_detail();
            }
            ui.separator();
            // Keep the cabinet's existing device properties available below the paper controls.
            return false;
        }
        let Some(Element::ElectricalNode(n)) = m.elements.get(id) else { return false };
        let Some(detail) = &n.detail else { return false };
        let Some(sh) = m.sheet(detail.sheet) else { return false };
        ui.strong(&n.name);
        ui.label(format!("Лист {} · {}", sh.number, sh.size.replace('A', "А")));
        ui.label(format!("Устройств · {}", n.devices.len()));
        ui.label(format!("X {:.1} мм · Y {:.1} мм", detail.at.0, detail.at.1))
            .on_hover_text("Верхний левый угол схемы от левого нижнего угла листа");
        ui.separator();
        if ui.button("Переместить схему").on_hover_text("Положение узла на плане сохранится").clicked()
        {
            return self.move_paper_detail();
        }
        if ui.link("Открыть схему узла").clicked() {
            self.open_electrical_node_diagram(id);
        }
        true
    }

    pub(crate) fn focus_paper_detail(&mut self) -> bool {
        let Some(id) = self.selected_paper_detail() else { return false };
        self.focus_show_properties = Some(id);
        let m = &self.session.model;
        if let Sheet::Paper(sheet) = self.sheet
            && let Some(sh) = m.sheet(sheet)
            && matches!(m.elements.get(id), Some(Element::Component(_)))
        {
            let layout = LayoutPlan::new(m, sh);
            if let Some((v, _)) = sheet::rack_placements(m, sheet, &sh.size, &layout, None).into_iter().find(|(v, _)| v.id == id) {
                let [mut x, mut y, mut r, mut t] = v.face;
                if let Some([a, b, c, d]) = v.table {
                    x = x.min(a);
                    y = y.min(b);
                    r = r.max(c);
                    t = t.max(d);
                }
                let scale = (self.view_rect.width() as f64 / (r - x)).min(self.view_rect.height() as f64 / (t - y));
                self.canvas.set_view(sheet, (x + r) * 0.5, (y + t) * 0.5, (scale * 0.82).clamp(0.1, 10.));
                return true;
            }
        }
        let Some(Element::ElectricalNode(n)) = m.elements.get(id) else { return false };
        let Some(detail) = &n.detail else { return false };
        let Ok(ink) = nodes::detail_preview(m, id) else { return false };
        let mut bounds = Rect::NOTHING;
        for (x, y) in ink.prims.iter().flat_map(Prim::points) {
            bounds.extend_with(egui::pos2(x, y));
        }
        if !bounds.is_positive() {
            return false;
        }
        let center = detail.at + ink.view.mm((bounds.center().x, bounds.center().y));
        let scale = (self.view_rect.width() / bounds.width()).min(self.view_rect.height() / bounds.height());
        if let Sheet::Paper(sheet) = self.sheet {
            self.canvas.set_view(sheet, center.0, center.1, (f64::from(scale) * DENSITY * 0.82).clamp(0.1, 10.));
        }
        true
    }

    pub(crate) fn paper_reason(issue: sheet::PaperObstacle) -> &'static str {
        match issue {
            sheet::PaperObstacle::Note(_) => "На надписи",
            sheet::PaperObstacle::LeaderNote(_) => "Выноска через текст",
            sheet::PaperObstacle::OnLeader(_) => "На чужой выноске",
            sheet::PaperObstacle::LeaderDiagram => "Выноска через схему",
            sheet::PaperObstacle::LeaderView => "Выноска через вид",
            sheet::PaperObstacle::LeaderElevation => "Выноска через фасад",
            sheet::PaperObstacle::LeaderSchedule => "Выноска через таблицу",
            sheet::PaperObstacle::Frame => "За рамкой",
            sheet::PaperObstacle::Stamp => "На штампе",
            sheet::PaperObstacle::Unavailable => "Схема недоступна",
            sheet::PaperObstacle::Schedule => "На таблице",
            sheet::PaperObstacle::Elevation => "На фасаде",
            sheet::PaperObstacle::View => "На виде",
            sheet::PaperObstacle::Diagram => "На схеме узла",
            sheet::PaperObstacle::TableOnView => "Таблица на виде",
            sheet::PaperObstacle::TableOnDiagram => "Таблица на схеме",
            sheet::PaperObstacle::ScheduleFrame => "Таблица за рамкой",
        }
    }

    // The printed ink can be dark on a dark cabinet. Keep this backing on the
    // interaction layer, rotated with the text, excluding the leader's span.
    pub(super) fn paint_note_overlay(&self, p: &egui::Painter, at: Place, preview: &sheet::NotePreview) {
        let ink = &preview.drawing;
        let frame = preview.frame;
        for (prim, part) in ink.prims.iter().zip(&ink.parts) {
            if *part != bimcraft_core::render::Part::Text
                && let Prim::Line { pts, closed: false, .. } = prim
            {
                p.line(pts.iter().map(|&pt| at.pos(pt)).collect(), Stroke::new(3., Color32::WHITE));
            }
        }
        // Preserve the space beside short rows and between separated paragraphs.
        let gap = (3. / (at.k * frame.k) as f64).min(0.6);
        for &[l, t, r, b] in &preview.rows {
            let corners = [(l - gap, t - gap), (r + gap, t - gap), (r + gap, b + gap), (l - gap, b + gap)];
            let points = corners.into_iter().map(|q| at.pos(frame.px(q))).collect();
            p.add(egui::Shape::convex_polygon(points, Color32::WHITE, Stroke::new(1., Color32::from_rgb(19, 106, 174))));
        }
        paint(p, Place { hide: None, ..at }, ink, &[], None, self.thin, &[]);
    }

    pub(super) fn preview_paper_detail(&mut self, ui: &Ui, p: &egui::Painter, node: Id, at: P2, target: Option<&str>, drag: Option<P2>) {
        let Sheet::Paper(id) = self.sheet else { return };
        let key = egui::Id::new(("detail-preview", id, node, self.session.revision()));
        let m = &self.session.model;
        let Some(sh) = m.sheet(id) else { return };
        let format = target.unwrap_or(&sh.size);
        let origin = self.screen(at);
        let Some(view) = self.canvas.view(id) else { return };
        let k = (view.scale / DENSITY) as f32;
        let accent = Color32::from_rgb(19, 106, 174);
        if format != sh.size
            && let Some(P2(w, h)) = paper(format)
            && let Some(tb) = m.title_blocks.get(&sh.title_block)
        {
            let frame = Rect::from_two_pos(self.screen(P2(20., h - 5.)), self.screen(P2(w - 5., 5.)));
            let stamp = Rect::from_two_pos(self.screen(P2(w - 5. - tb.width, 5. + tb.height)), frame.right_bottom());
            p.rect_stroke(frame, 0., Stroke::new(1.5, accent), StrokeKind::Inside);
            p.rect_filled(stamp, 0., accent.gamma_multiply(0.12));
            p.rect_stroke(stamp, 0., Stroke::new(1.5, accent), StrokeKind::Inside);
        }
        let cabinet = matches!(self.electrical_node_placing, Some(Placement::Cabinet(_)));
        let neighbors = ui.data_mut(|data| {
            data.get_temp_mut_or_insert_with(key.with(("neighbors", format)), || {
                Arc::new(sheet::PaperNeighbors::for_move(m, id, format, node))
            })
            .clone()
        });
        let outline = |[x, y, r, t]: [f64; 4], name: &str| {
            let rect = Rect::from_two_pos(self.screen(P2(x, y)), self.screen(P2(r, t)));
            p.rect_filled(rect, 0., accent.gamma_multiply(0.12));
            p.rect_stroke(rect, 0., Stroke::new(1.5, accent), StrokeKind::Inside);
            if rect.width() > 65. && rect.height() > 17. {
                p.text(rect.center(), egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(12.), accent);
            }
        };
        if !cabinet && format != sh.size {
            for table in neighbors.tables() {
                outline(table, "Таблица");
            }
        }
        let mut label_pos = origin - vec2(0., 30.);
        let mut note_label = None;
        let hit = if let Some(by) = drag
            && let Some(Element::Text(n)) = m.elements.get(node)
        {
            let hold = self.paper.hold_note_tip && n.leader.is_some();
            let Some(preview) = neighbors.moved_note(m, id, format, n, by, hold) else { return };
            let origin = self.screen(preview.drawing.view.mm((0., 0.)));
            self.paint_note_overlay(p, Place { origin, k, paper: true, hide: None }, &preview);
            // Leave the preceding row readable when the user tucks a short label
            // beside the second row of a multiline note.
            let mut block = Rect::from_min_max(self.screen(n.at + by), self.screen(n.at + by));
            for &[l, t, r, b] in &preview.rows {
                for corner in [(l, t), (r, t), (r, b), (l, b)] {
                    block.extend_with(origin + egui::Vec2::from(preview.frame.px(corner)) * k);
                }
            }
            let pitch = (m.text_types.get(&n.type_name).map_or(bimcraft_core::text::DEFAULT_SIZE, |ty| ty.size)
                * bimcraft_core::text::LINE_PITCH
                * view.scale) as f32;
            let offset = (pitch + 32.).max(38.);
            label_pos = block.left_top() - vec2(0., offset);
            if label_pos.y < self.view_rect.top() {
                label_pos = block.left_bottom() + vec2(0., offset - 24.);
            }
            if let Some(tip) = n.leader.filter(|_| hold) {
                p.circle_stroke(self.screen(tip), 5., Stroke::new(1.5, accent));
            }
            note_label = Some(if hold {
                "Стрелка закреплена"
            } else if n.leader.is_some() {
                "Вместе со стрелкой"
            } else {
                "Надпись"
            });
            preview.issue
        } else if let Some(by) = drag {
            let Some(([l, b, r, t], issue)) = neighbors.moved_view(m, id, format, node, by) else { return };
            let rect = Rect::from_two_pos(self.screen(P2(l, b)), self.screen(P2(r, t)));
            label_pos = rect.left_top() - vec2(0., 34.);
            if label_pos.y < self.view_rect.top() {
                label_pos = rect.left_bottom() + vec2(0., 6.);
            }
            p.rect_stroke(
                rect,
                0.,
                Stroke::new(1.5, if issue.is_some() { Color32::from_rgb(185, 60, 15) } else { accent }),
                StrokeKind::Inside,
            );
            issue
        } else if cabinet {
            let plan =
                ui.data_mut(|d| d.get_temp_mut_or_insert_with(key, || Arc::new(LayoutPlan::new(m, sh).with_cabinet(m, node))).clone());
            let views = sheet::rack_placements(m, id, format, &plan, Some((node, at)));
            let mut hit = None;
            for (v, issue) in views {
                if let Some(table) = v.table {
                    outline(table, "Таблица");
                }
                if v.id == node {
                    outline(v.face, "Фасад");
                    hit = issue.map(|h| (h.obstacle, h.at)).or_else(|| neighbors.rack_hit(&v));
                }
            }
            hit
        } else {
            let preview = ui.data_mut(|d| d.get_temp_mut_or_insert_with(key, || nodes::detail_preview(m, node).ok().map(Arc::new)).clone());
            let Some(ink) = preview else { return };
            paint(p, Place { origin, k, paper: true, hide: None }, &ink, &[], None, false, &[]);
            sheet::node_obstacle(m, id, format, &ink, at).or_else(|| neighbors.diagram_hit(&ink, at))
        };
        let (color, caption) = if let Some((issue, point)) = hit {
            let color = Color32::from_rgb(185, 60, 15);
            p.circle_stroke(self.screen(point), 10., Stroke::new(2., color));
            (color, Self::paper_reason(issue))
        } else {
            (
                accent,
                if let Some(label) = note_label {
                    label
                } else if drag.is_some() {
                    "Вид с подписью"
                } else if cabinet {
                    "Угол фасада"
                } else {
                    "Угол схемы"
                },
            )
        };
        if note_label.is_none() {
            p.circle_filled(origin, 3.5, color);
        }
        egui::Area::new(key.with("label")).order(egui::Order::Tooltip).interactable(false).fixed_pos(label_pos).show(ui.ctx(), |ui| {
            egui::Frame::new().inner_margin(4).corner_radius(3).fill(color).show(ui, |ui| {
                ui.add(
                    egui::Label::new(egui::RichText::new(format!("{} · {caption}", format.replace('A', "А"))).color(Color32::WHITE))
                        .extend(),
                );
            });
        });
    }
}
