//! The printed diagram, refreshed from each committed model revision.

use bimcraft_core::low_voltage::electrical_diagram_preview;
use bimcraft_core::render::Drawing;
use bimcraft_core::{geom::P2, ids::Guid, low_voltage::nodes};
use bimcraft_i18n::msg;
use egui::{Color32, Context, Id, Sense, Ui, vec2};
use serde_json::json;

use crate::BimApp;
use crate::canvas::{Place, paint};
use crate::lang::t;

#[derive(Clone, Copy, PartialEq)]
enum Framing {
    Page,
    Stamp,
    Zoom,
}

pub(crate) struct DiagramWindow {
    framing: Framing,
    revision: Option<Guid>,
    node: Option<Guid>,
    drawings: Result<Vec<Drawing>, String>,
    page: usize,
    zoom: f32,
    handles: Vec<(Guid, P2)>,
    drag: Option<(Guid, P2)>,
    error: String,
}

impl DiagramWindow {
    fn new() -> Self {
        Self {
            framing: Framing::Page,
            revision: None,
            node: None,
            drawings: Ok(Vec::new()),
            page: 0,
            zoom: 1.0,
            handles: Vec::new(),
            drag: None,
            error: String::new(),
        }
    }

    fn refresh(&mut self, session: &mut bimcraft_core::engine::Session) {
        let revision = session.revision();
        if self.revision != Some(revision) {
            self.drag = None;
            self.handles = self
                .node
                .and_then(|node| session.model.elements.id(node))
                .and_then(|id| nodes::diagram_positions(&session.model, id).ok())
                .unwrap_or_default();
            self.drawings = if let Some(node) = self.node {
                session
                    .model
                    .elements
                    .id(node)
                    .ok_or_else(|| "Electrical node no longer exists".to_owned())
                    .and_then(|id| bimcraft_core::low_voltage::nodes::preview(&session.model, id))
            } else {
                electrical_diagram_preview(&session.model)
            };
            self.revision = Some(revision);
        }
    }

    fn show(&mut self, ui: &mut Ui, app: &mut BimApp) {
        let pages = match &self.drawings {
            Ok(pages) if pages.is_empty() => {
                ui.label(t(msg!("None yet")));
                return;
            }
            Ok(pages) => pages,
            Err(reason) => {
                ui.label(reason);
                return;
            }
        };
        self.page = self.page.min(pages.len() - 1);
        let dark = crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian;
        let controls = |ui: &mut Ui| {
            if !dark || pages.len() > 1 {
                if ui.add_enabled(self.page > 0, egui::Button::new("‹")).clicked() {
                    self.page -= 1;
                }
                ui.label(format!("{} {} / {}", t(msg!("Page")), self.page + 1, pages.len()));
                if ui.add_enabled(self.page + 1 < pages.len(), egui::Button::new("›")).clicked() {
                    self.page += 1;
                }
            }
            if dark {
                ui.selectable_value(&mut self.framing, Framing::Page, "Весь лист");
                ui.selectable_value(&mut self.framing, Framing::Stamp, "Штамп");
                ui.selectable_value(&mut self.framing, Framing::Zoom, "Увеличение");
            }
            if !dark || self.framing == Framing::Zoom {
                ui.add(egui::Slider::new(&mut self.zoom, 0.8..=3.0).text(if dark { "" } else { t(msg!("Zoom")) }));
            }
            if dark && ui.link("Данные проекта…").clicked() {
                app.open_project_info();
            }
        };
        if dark {
            ui.horizontal_wrapped(controls);
        } else {
            ui.horizontal(controls);
        }
        let page = &pages[self.page];
        let width = page.view.width as f32;
        let height = page.view.height as f32;
        if dark && self.framing == Framing::Stamp {
            // Show the actual bottom right of this drawing, including its format label.
            let crop = vec2(195., 65.) * page.view.scale as f32;
            let available = ui.available_size().max(vec2(1., 1.));
            let scale = (available.x / crop.x).min(available.y / crop.y);
            let (area, painter) = ui.allocate_painter(available, Sense::hover());
            let paper = egui::Rect::from_center_size(area.rect.center(), crop * scale);
            let painter = painter.with_clip_rect(paper);
            painter.rect_filled(paper, 0., Color32::WHITE);
            let origin = paper.max - vec2(width, height) * scale;
            paint(&painter, Place { origin, k: scale, paper: true, hide: None }, page, &[], None, false, &[]);
            return;
        }
        let mut change = None;
        let edit = self.node.filter(|_| !self.handles.is_empty());
        if let Some(node) = edit {
            ui.horizontal_wrapped(|ui| {
                ui.label("Перетащите УГО прибора на схеме");
                if ui.button("Авторасстановка").clicked() {
                    change = Some(json!({"id":node,"diagram_at":null}));
                }
            });
            if !self.error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &self.error);
            }
        }
        let fit = dark && self.framing == Framing::Page;
        let scale = if fit {
            (ui.available_width() / width).min(ui.available_height() / height).max(0.01)
        } else {
            ui.available_width().max(320.0) / width * self.zoom
        };
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            let size = vec2(width, height) * scale;
            let (area, painter) = ui.allocate_painter(if fit { ui.available_size() } else { size }, Sense::hover());
            let rect = egui::Rect::from_center_size(area.rect.center(), size);
            painter.rect_filled(rect, 0.0, Color32::WHITE);
            let mut preview = Vec::new();
            if let Some(node) = edit
                && let Some(id) = app.session.model.elements.id(node)
            {
                for &(device, at) in &self.handles {
                    let (x, y) = nodes::diagram_pixel(at);
                    let center = rect.min + vec2(x, y) * scale;
                    let hit = egui::Rect::from_center_size(center, vec2(46., 46.) * scale);
                    let handle = ui.interact(hit, ui.id().with(device), Sense::drag()).on_hover_cursor(egui::CursorIcon::Grab);
                    if handle.hovered() {
                        painter.rect_stroke(hit, 2., ui.visuals().selection.stroke, egui::StrokeKind::Outside);
                    }
                    if handle.drag_started() {
                        self.drag = Some((device, at));
                        self.error.clear();
                    }
                    if (handle.dragged() || handle.drag_stopped()) && self.drag.is_some_and(|(g, _)| g == device) {
                        if let Some(delta) = ui.input(|i| Some(i.pointer.interact_pos()? - i.pointer.press_origin()?)) {
                            let shift = delta / (5. * scale);
                            let target = P2((at.0 + f64::from(shift.x)).round(), (at.1 + f64::from(shift.y)).round());
                            self.drag = Some((device, target));
                        }
                        if let Some((_, target)) = self.drag {
                            match nodes::preview_move(&app.session.model, id, device, target) {
                                Ok(pages) => {
                                    self.error.clear();
                                    preview = pages;
                                    if handle.drag_stopped() && target != at {
                                        change = Some(json!({"id":node,"diagram_device":device,"diagram_at":target}));
                                    }
                                }
                                Err(e) => self.error = e,
                            }
                        }
                        if handle.drag_stopped() {
                            self.drag = None;
                        }
                    }
                }
            }
            let page = preview.first().unwrap_or(page);
            let placement = Place { origin: rect.min, k: scale, paper: true, hide: None };
            paint(&painter, placement, page, &[], None, false, &[]);
        });
        if let Some(params) = change {
            if app.run("electrical_node", params).is_none() {
                self.error = app.status.text.clone();
            } else {
                self.error.clear();
            }
        }
    }
}

impl BimApp {
    pub(super) fn open_electrical_diagram(&mut self) {
        if self.electrical_diagram.as_ref().is_none_or(|diagram| diagram.node.is_some()) {
            self.electrical_diagram = Some(DiagramWindow::new());
        }
    }

    pub(crate) fn open_electrical_node_diagram(&mut self, id: bimcraft_core::ids::Id) {
        let mut diagram = DiagramWindow::new();
        diagram.node = self.session.model.elements.guid(id);
        diagram.zoom = 1.75;
        self.electrical_diagram = Some(diagram);
    }

    pub(crate) fn electrical_diagram_window(&mut self, ctx: &Context) {
        let Some(mut diagram) = self.electrical_diagram.take() else { return };
        let mut open = true;
        let title = diagram
            .node
            .and_then(|id| self.session.model.elements.get(id))
            .and_then(|e| match e {
                bimcraft_core::model::Element::ElectricalNode(n) => Some(n.name.clone()),
                _ => None,
            })
            .unwrap_or_else(|| t(msg!("Electrical Line Diagram")).to_string());
        let mut export = false;
        egui::Window::new(title).id(Id::new("electrical-line-diagram")).open(&mut open).default_size([960.0, 620.0]).show(ctx, |ui| {
            if diagram.node.is_none() {
                use bimcraft_core::low_voltage::systems::DiagramPaper;
                let existing = self.session.model.low_voltage_graphics.paper;
                let mut paper = existing;
                ui.horizontal(|ui| {
                    egui::ComboBox::from_label(t(msg!("Diagram Paper"))).selected_text(paper.label()).show_ui(ui, |ui| {
                        for size in [DiagramPaper::A4, DiagramPaper::A3] {
                            ui.selectable_value(&mut paper, size, size.label());
                        }
                    });
                    export = ui.button(t(msg!("Export Diagram PDF"))).clicked();
                });
                if paper != existing {
                    self.run("low_voltage_graphics", serde_json::json!({"paper":paper}));
                    diagram.page = 0;
                }
            }
            diagram.refresh(&mut self.session);
            diagram.show(ui, self);
        });
        if export {
            let dialog = rfd::AsyncFileDialog::new().add_filter("PDF", &["pdf"]).set_file_name("structure.pdf");
            self.ask_file(ctx, dialog, true, |app, path| {
                app.run("electrical_line_diagram", serde_json::json!({"path":path.to_string_lossy()}));
            });
        }
        if open {
            self.electrical_diagram = Some(diagram);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bimcraft_core::engine::Session;
    use serde_json::json;

    #[test]
    fn live_diagram_remains_open_and_tracks_creation_and_undo() {
        let mut session = Session::new();
        let mut window = DiagramWindow::new();
        window.refresh(&mut session);
        assert!(window.drawings.as_ref().unwrap().is_empty());
        session
            .script_atomic(
                r#"
                @source = component {"family":"Fire Alarm Panel","at":[0,0]}
                @device = component {"family":"Smoke Detector","at":[900,0]}
                electrical_line {"source":"@source","devices":["@device"]}
                "#,
            )
            .unwrap();
        window.refresh(&mut session);
        assert!(!window.drawings.as_ref().unwrap().is_empty());
        session.execute("undo", &json!({})).unwrap();
        window.refresh(&mut session);
        assert!(window.drawings.as_ref().unwrap().is_empty());
    }
}
