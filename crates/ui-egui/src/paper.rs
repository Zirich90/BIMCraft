//! Sheets in the desktop app: the core's drawing of a sheet (its title block, its views at their
//! scales, its schedules and notes) made at paper density once per change, and scaled as the view
//! zooms, so lettering and line weights keep to the paper. Click a view to select it, drag it (or
//! a note) to move it, double-click it to open it; the Text tool writes on the paper. Properties
//! shows the sheet's parameters when nothing is selected.

mod node;
use std::sync::Arc;

use bimcraft_core::geom::P2;
use bimcraft_core::model::{Element, Id, Model, paper};
use bimcraft_core::render::{Drawing, Prim, View};
use bimcraft_core::sheet::{self, DENSITY};
use egui::{Color32, ColorImage, PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureId, TextureOptions, Ui, vec2};

use crate::canvas::{PICK, Place, click_modifiers, paint};
use crate::style::pal;
use crate::{BimApp, SCHEDULES, Sheet, Status, Tool};

/// The sheet on screen, between frames: its drawing and the pictures in it, and a view being
/// dragged (from which paper point).
#[derive(Default)]
pub struct Papers {
    drawn: Option<(Arc<Model>, Id, Arc<Drawing>)>,
    pictures: Vec<TextureHandle>,
    drag: Option<P2>,
    pub(crate) hold_note_tip: bool,
}

pub(crate) fn paper_textures(ctx: &egui::Context, d: &Drawing) -> Vec<TextureHandle> {
    d.prims
        .iter()
        .filter_map(|p| match p {
            Prim::Image { width, height, rgba, .. } => {
                let pixels = ColorImage::from_rgba_unmultiplied([*width as usize, *height as usize], rgba);
                Some(ctx.load_texture("sheet picture", pixels, TextureOptions::LINEAR))
            }
            _ => None,
        })
        .collect()
}

impl BimApp {
    pub(crate) fn form3_paper(&self) -> bool {
        let Sheet::Paper(id) = self.sheet else { return false };
        let m = &self.session.model;
        m.sheet(id)
            .and_then(|sh| m.title_blocks.get(&sh.title_block))
            .is_some_and(|tb| tb.spds_form3 && !tb.template_border && tb.drawing_area.is_none())
    }

    /// Sheet `id`, filling `ui`.
    pub(crate) fn paper_view(&mut self, ui: &mut Ui, id: Id) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::CLICK | Sense::DRAG);
        let model = Arc::clone(&self.session.model);
        let Some(size) = model.sheet(id).and_then(|s| paper(&s.size)) else { return };
        // The whole paper, 24 points clear of the edges.
        let fit = |w: u32, h: u32| {
            let room = |px: u32, mm: f64| (f64::from(px) - 48.0).max(1.0) / mm;
            View { angle: 0.0, scale: room(w, size.0).min(room(h, size.1)), cx: size.0 / 2.0, cy: size.1 / 2.0, width: w, height: h }
        };
        let Some((view, local)) = self.canvas.navigate(ui, &response, rect, id, fit) else { return };
        // Where the pointer is on the paper, for the others in a Co-Work session.
        self.cowork_seen.pointer = local.map(|q| (id, view.mm(q)));
        let writing = self.writing();
        let form3 = self.form3_paper();
        let papers = &mut self.paper;
        if !matches!(&papers.drawn, Some((m, s, _)) if Arc::ptr_eq(m, &model) && *s == id) {
            let d = sheet::draw(&model, id).unwrap_or_else(|| Drawing::new(view));
            papers.pictures = paper_textures(ui.ctx(), &d);
            papers.drawn = Some((Arc::clone(&model), id, Arc::new(d)));
        }
        let Some((_, _, d)) = &papers.drawn else { return };
        let d = Arc::clone(d);
        let pictures: Vec<TextureId> = papers.pictures.iter().map(TextureHandle::id).collect();
        // The drawing's pixels on screen: the paper's top left corner, k screen px a drawing px.
        let dark = crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian;
        let moving = match self.electrical_node_placing {
            Some(Placement::Cabinet(id)) if dark && local.is_some() => Some(id),
            _ => None,
        };
        let at = Place {
            origin: rect.min + vec2(view.px(P2(0.0, size.1)).0, view.px(P2(0.0, size.1)).1),
            k: (view.scale / DENSITY) as f32,
            paper: true,
            hide: writing.or(moving),
        };
        let drawn = |q: Pos2| ((q.x - at.origin.x) / at.k, (q.y - at.origin.y) / at.k);
        // A note obscured by a rack can still be grabbed at its insertion point.
        let grip = match self.selection.as_slice() {
            &[key] if form3 && dark && writing.is_none() && self.tool == Tool::Modify && self.electrical_node_placing.is_none() => {
                match model.elements.get(key) {
                    Some(Element::Text(n)) => Some((key, at.pos(d.view.px(n.at)) - vec2(5., 5.))),
                    _ => None,
                }
            }
            _ => None,
        };
        let pick = |q: Pos2| grip.filter(|(_, pos)| pos.distance(q) <= 9.).map(|g| g.0).or_else(|| d.pick(drawn(q), PICK / at.k));
        let modify = self.tool == Tool::Modify;
        let hovered = local.map(|(x, y)| rect.min + vec2(x, y)).filter(|_| modify && papers.drag.is_none()).and_then(pick);
        // A view dragged moves by the paper between where it was pressed and where it's let go.
        if response.drag_started_by(PointerButton::Primary)
            && modify
            && let Some(o) = ui.input(|i| i.pointer.press_origin())
            && let Some(vp) =
                pick(o).filter(|v| matches!(model.elements.get(v), Some(Element::Viewport(_) | Element::Text(_) | Element::Annotation(_))))
        {
            papers.drag = Some(view.mm((o.x - rect.min.x, o.y - rect.min.y)));
            self.grab(vp);
        }
        let now = ui.input(|i| i.pointer.latest_pos()).map(|q| view.mm((q.x - rect.min.x, q.y - rect.min.y)));
        let papers = &mut self.paper;
        let by = papers.drag.zip(now).map(|(from, to)| {
            let d = to - from;
            P2(d.0.round(), d.1.round())
        });
        let note_drag = dark
            && form3
            && by.is_some()
            && self.electrical_node_placing.is_none()
            && matches!(self.selection.as_slice(),[v] if matches!(model.elements.get(*v),Some(Element::Text(_))));
        let at = if note_drag || grip.is_some() { Place { hide: self.selection.first().copied(), ..at } } else { at };
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, pal().desk);
        let sheet_rect = Rect::from_two_pos(at.origin, rect.min + vec2(view.px(P2(size.0, 0.0)).0, view.px(P2(size.0, 0.0)).1));
        p.rect(sheet_rect, 0.0, Color32::WHITE, Stroke::new(1.0, pal().border), StrokeKind::Outside);
        if let Some(node) = self.selected_paper_detail().filter(|id| Some(*id) != moving) {
            // Keep the original lettering and white symbol masks legible inside a selected detail.
            paint(&p, at, &d, &[], hovered.filter(|&v| v != node), self.thin, &pictures);
            let key = egui::Id::new(("paper-node-box", id, node, self.session.revision()));
            let boxes = ui.data_mut(|data| {
                *data.get_temp_mut_or_insert_with(key, || {
                    if matches!(model.elements.get(node), Some(Element::Component(_)))
                        && let Some(sh) = model.sheet(id)
                    {
                        let layout = bimcraft_core::low_voltage::rack::sheet::LayoutPlan::new(&model, sh);
                        if let Some((v, _)) =
                            sheet::rack_placements(&model, id, &sh.size, &layout, None).into_iter().find(|(v, _)| v.id == node)
                        {
                            let area = |[l, b, r, t]: [f64; 4]| Rect::from_two_pos(d.view.px(P2(l, b)).into(), d.view.px(P2(r, t)).into());
                            return [area(v.face), v.table.map_or(Rect::NOTHING, area)];
                        }
                    }
                    let mut bounds = Rect::NOTHING;
                    for (prim, owner) in d.prims.iter().zip(&d.owners) {
                        if *owner == Some(node) {
                            for (x, y) in prim.points() {
                                bounds.extend_with(egui::pos2(x, y));
                            }
                        }
                    }
                    [bounds, Rect::NOTHING]
                })
            });
            for bounds in boxes.into_iter().filter(Rect::is_positive) {
                let bounds = Rect::from_min_max(at.pos((bounds.min.x, bounds.min.y)), at.pos((bounds.max.x, bounds.max.y)));
                p.rect_stroke(bounds.expand(4.), 2., Stroke::new(2., Color32::from_rgb(19, 106, 174)), StrokeKind::Outside);
            }
        } else {
            paint(&p, at, &d, &self.selection, hovered, self.thin, &pictures);
        }
        if let Some((key, pos)) = grip
            && !note_drag
            && let Some(Element::Text(n)) = model.elements.get(key)
            && let Some(sh) = model.sheet(id)
        {
            let cache = egui::Id::new(("selected-note", id, key, self.session.revision()));
            let layer = ui.data_mut(|data| {
                data.get_temp_mut_or_insert_with(cache, || {
                    sheet::PaperNeighbors::default().moved_note(&model, id, &sh.size, n, P2(0., 0.), false).map(Arc::new)
                })
                .clone()
            });
            if let Some(ink) = layer {
                self.paint_note_overlay(&p, at, &ink);
            }
            p.circle(pos, 4.5, Color32::from_rgb(19, 106, 174), Stroke::new(1.5, Color32::WHITE));
        }
        crate::cowork::paint_plan(&p, &self.cowork, &self.cowork_seen, &model, ("sheet", id), rect, &view, (&d, at));
        // While a note is written here, the pointer is its editor's.
        if self.writing_in(id) {
            self.paper.drag = None;
            self.note_canvas(ui, &response, &p, at, &d);
            self.nav_bar(ui, rect, id);
            return;
        }
        let target = if dark && (by.is_some() || self.electrical_node_placing.is_some()) {
            let key = self.format_key(id);
            ui.data(|d| d.get_temp::<String>(key))
        } else {
            None
        };
        // Where a dragged view would go: its frame, moved.
        if let Some(by) = by {
            if dark
                && self.electrical_node_placing.is_none()
                && let &[vp] = self.selection.as_slice()
                && (note_drag || matches!(model.elements.get(vp), Some(Element::Viewport(_))))
                && let Some(at) = now
            {
                self.preview_paper_detail(ui, &p, vp, at, target.as_deref(), Some(by));
            }
            for vp in &self.selection {
                if let Some((frame, (x, y))) = sheet::frame(&model, *vp) {
                    let shift = vec2(by.0 as f32, -by.1 as f32) * (view.scale as f32);
                    let r = Rect::from_min_size(at.pos((x, y)) + shift, vec2(frame.width as f32, frame.height as f32) * at.k);
                    p.rect_stroke(r, 0.0, Stroke::new(1.0, pal().accent), StrokeKind::Middle);
                }
            }
        }
        if response.drag_stopped()
            && let Some(by) = std::mem::take(&mut self.paper.drag).and(by)
            && self.finish_drag()
            && (by.0 != 0.0 || by.1 != 0.0)
        {
            let done = if note_drag
                && self.paper.hold_note_tip
                && let &[key] = self.selection.as_slice()
                && let Some(Element::Text(n)) = model.elements.get(key)
                && n.leader.is_some()
            {
                let P2(x, y) = n.at + by;
                self.run("modify", serde_json::json!({"id":key,"at":[x,y]}))
            } else {
                self.run("move", serde_json::json!({"ids": self.selection, "by": [by.0, by.1]}))
            };
            if done.is_some()
                && let Some(format) = target.as_ref()
                && let &[vp] = self.selection.as_slice()
                && (note_drag || matches!(model.elements.get(vp), Some(Element::Viewport(_))))
            {
                self.selection.clear();
                let key = self.format_key(id);
                ui.data_mut(|d| d.insert_temp(key, format.clone()));
            }
        }
        use crate::low_voltage_ui::nodes::Placement;
        if let Some(Placement::Cabinet(node) | Placement::Diagram(node)) = self.electrical_node_placing {
            let cabinet = matches!(self.electrical_node_placing, Some(Placement::Cabinet(_)));
            if dark && let Some(pt) = local {
                self.preview_paper_detail(ui, &p, node, view.mm(pt), target.as_deref(), None);
            }
            if let Some(q) = self.clicked_at(&response) {
                let P2(x, y) = view.mm((q.x - rect.min.x, q.y - rect.min.y));
                let result = if cabinet {
                    self.run("rack_elevation", serde_json::json!({"cabinet":node,"sheet":id,"at":[x,y]}))
                } else {
                    self.run("electrical_node", serde_json::json!({"id":node,"detail_sheet":id,"detail_at":[x,y]}))
                };
                if result.is_some() {
                    self.electrical_node_placing = None;
                    if dark || cabinet {
                        self.status = Status::default();
                        if let Some(format) = target {
                            self.selection.clear();
                            let key = self.format_key(id);
                            ui.data_mut(|d| d.insert_temp(key, format));
                        }
                    }
                } else if cabinet
                    && crate::lang::get() == crate::lang::Lang::Russian
                    && self.status.text.contains("Cabinet elevation outside sheet")
                {
                    self.status.text = "Фасад выходит за край листа. Выберите другую точку.".into();
                } else if dark && self.status.text.contains("extends beyond the sheet") {
                    self.status.text = "Схема выходит за край листа. Выберите другую точку.".into();
                }
            }
            self.nav_bar(ui, rect, id);
            return;
        }
        if response.double_clicked()
            && let Some(node) = hovered.filter(|id| matches!(model.elements.get(*id), Some(Element::ElectricalNode(_))))
        {
            self.open_electrical_node_diagram(node);
            return;
        }
        // A double click on a view opens it; a click selects.
        let view_of = |id: Id| match model.elements.get(id) {
            Some(Element::Viewport(v)) => match model.elements.get(v.view) {
                Some(Element::Level(_) | Element::PlanView(_)) => model.elements.id(v.view).map(Sheet::Plan),
                Some(Element::Section(_) | Element::Elevation(_)) => model.elements.id(v.view).map(Sheet::Section),
                Some(Element::View3D(_)) => Some(Sheet::View3D),
                Some(Element::PanelSchedule(_)) => model.elements.id(v.view).map(Sheet::Table),
                Some(Element::Schedule(sc)) => match bimcraft_core::schedule::builtin(Some(&sc.name), None) {
                    Some((cat, _)) => SCHEDULES.iter().find(|(c, _)| *c == cat).map(|(c, _)| Sheet::Schedule(c)),
                    None => model.elements.id(v.view).map(Sheet::Table),
                },
                _ => None,
            },
            _ => None,
        };
        if response.double_clicked()
            && let Some(note) = hovered.filter(|h| crate::notes::is_note(&model, *h))
        {
            self.edit_note(note);
            return;
        }
        if response.double_clicked()
            && let Some(open) = hovered.and_then(view_of)
        {
            // A 3D view opens in the 3D tab from its own camera; another view opens as its own tab.
            match hovered.and_then(|id| match model.elements.get(id) {
                Some(Element::Viewport(v)) if matches!(model.elements.get(v.view), Some(Element::View3D(_))) => model.elements.id(v.view),
                _ => None,
            }) {
                Some(view) => self.open_3d(Some(view)),
                None => self.open_sheet(open),
            }
            return;
        }
        if let Tool::ExportRegion(first) = self.tool {
            if let Some(cursor) = ui.input(|i| i.pointer.latest_pos()).filter(|c| rect.contains(*c)) {
                let screen = |a: P2| rect.min + vec2(view.px(a).0, view.px(a).1);
                crate::export::region_band(&p, first.map(screen), cursor);
            }
            if let Some(q) = self.clicked_at(&response) {
                self.export_region_at(view.mm((q.x - rect.min.x, q.y - rect.min.y)));
            }
            return;
        }
        if let Some(q) = self.clicked_at(&response) {
            match pick(q) {
                found if modify => self.pick_up(found.into_iter().collect(), click_modifiers(ui)),
                // Notes in paper mm, to the half millimetre.
                _ if self.tool == Tool::Text => {
                    let p = view.mm((q.x - rect.min.x, q.y - rect.min.y));
                    self.write_note(id, P2((p.0 * 2.0).round() / 2.0, (p.1 * 2.0).round() / 2.0));
                }
                _ if self.placing_annotation().is_some() => {
                    self.place_annotation(id, view.mm((q.x - rect.min.x, q.y - rect.min.y)));
                }
                _ => {
                    self.status = Status {
                        text: crate::lang::t("this tool works in plan views: open one from the Project Browser").into(),
                        error: true,
                    }
                }
            }
        }
        self.context_menu(&response);
        self.nav_bar(ui, rect, id);
    }
}
