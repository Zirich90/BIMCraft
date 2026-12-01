//! The printed diagram, refreshed from each committed model revision.

use bimcraft_core::ids::Guid;
use bimcraft_core::low_voltage::electrical_diagram_preview;
use bimcraft_core::render::Drawing;
use bimcraft_i18n::msg;
use egui::{Color32, Context, Id, Sense, Ui, vec2};

use crate::BimApp;
use crate::canvas::{Place, paint};
use crate::lang::t;

pub(crate) struct DiagramWindow {
    revision: Option<Guid>,
    node: Option<Guid>,
    drawings: Result<Vec<Drawing>, String>,
    page: usize,
    zoom: f32,
}

impl DiagramWindow {
    fn new() -> Self {
        Self { revision: None, node: None, drawings: Ok(Vec::new()), page: 0, zoom: 1.0 }
    }

    fn refresh(&mut self, session: &mut bimcraft_core::engine::Session) {
        let revision = session.revision();
        if self.revision != Some(revision) {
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

    fn show(&mut self, ui: &mut Ui) {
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
        ui.horizontal(|ui| {
            if ui.add_enabled(self.page > 0, egui::Button::new("‹")).clicked() {
                self.page -= 1;
            }
            ui.label(format!("{} {} / {}", t(msg!("Page")), self.page + 1, pages.len()));
            if ui.add_enabled(self.page + 1 < pages.len(), egui::Button::new("›")).clicked() {
                self.page += 1;
            }
            ui.add(egui::Slider::new(&mut self.zoom, 0.8..=3.0).text(t(msg!("Zoom"))));
        });
        let page = &pages[self.page];
        let width = page.view.width as f32;
        let height = page.view.height as f32;
        let scale = ui.available_width().max(320.0) / width * self.zoom;
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            let (rect, painter) = ui.allocate_painter(vec2(width, height) * scale, Sense::hover());
            let rect = rect.rect;
            painter.rect_filled(rect, 0.0, Color32::WHITE);
            let placement = Place { origin: rect.min, k: scale, paper: true, hide: None };
            paint(&painter, placement, page, &[], None, false, &[]);
        });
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
            diagram.show(ui);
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
