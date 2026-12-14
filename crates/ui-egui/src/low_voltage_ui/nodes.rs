use crate::engineer::PanelFocus;
use bimcraft_core::model::{Element, Id};
use bimcraft_i18n::msg;
use serde_json::json;

use crate::{BimApp, Sheet, Tool, lang::t};

#[derive(Clone, Copy)]
pub(crate) enum Placement {
    Symbol(Id),
    Diagram(Id),
    Cabinet(Id),
}

#[derive(Default)]
pub(crate) struct NodePanel {
    name: String,
}

impl BimApp {
    pub(crate) fn electrical_nodes_window(&mut self, ctx: &egui::Context) {
        use egui::{Button, ScrollArea, TextEdit, Window};

        let Some(mut panel) = self.electrical_nodes.take() else { return };
        let nodes: Vec<_> = self
            .session
            .model
            .elements
            .iter()
            .filter_map(|(&id, e)| match e {
                Element::ElectricalNode(n) => Some((id, n.name.clone(), n.devices.len(), n.placement.is_some(), n.detail.is_some())),
                _ => None,
            })
            .collect();
        let devices: Vec<_> = self
            .selection
            .iter()
            .copied()
            .filter(|id| matches!(self.session.model.elements.get(*id), Some(Element::Component(c)) if c.is_placed()))
            .collect();
        let mut open = true;
        let mut placing = false;
        let narrow = self.interface == crate::Interface::Engineer
            && crate::style::dark_focus()
            && crate::lang::get() == crate::lang::Lang::Russian
            && ctx.content_rect().width() < 840.;
        Window::new(t(msg!("Electrical Equipment Nodes"))).open(&mut open).default_width(500.0).show(ctx, |ui| {
            let create = |ui: &mut egui::Ui| {
                ui.add(TextEdit::singleline(&mut panel.name).hint_text(t(msg!("Name"))).char_limit(80));
                if ui
                    .add_enabled(!devices.is_empty() && !panel.name.trim().is_empty(), Button::new(t(msg!("Create Node from Selection"))))
                    .clicked()
                    && self.run("electrical_node", json!({"name":panel.name,"devices":devices})).is_some()
                {
                    panel.name.clear();
                }
            };
            if narrow {
                ui.horizontal_wrapped(create);
            } else {
                ui.horizontal(create);
            }
            ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                for (id, name, count, placed, detail) in nodes {
                    let row = |ui: &mut egui::Ui| {
                        let link = ui.link(&name);
                        Self::panel_target(&link, PanelFocus::Nodes);
                        if link.clicked() {
                            self.open_electrical_node_diagram(id);
                        }
                        if narrow {
                            ui.horizontal_wrapped(|ui| {
                                ui.weak(format!("{} · {count}", t(msg!("Devices"))));
                            });
                        } else {
                            ui.weak(count.to_string());
                        }
                        let label = if placed { msg!("Move Node Symbol") } else { msg!("Place Node Symbol") };
                        if self.plan_key().is_some() && ui.button(t(label)).clicked() {
                            self.set_tool(Tool::Modify);
                            self.electrical_node_placing = Some(Placement::Symbol(id));
                            self.status = crate::Status { text: t(msg!("Click the plan to place the node symbol.")).into(), error: false };
                            placing = true;
                        }
                        if matches!(self.sheet, Sheet::Paper(_)) {
                            let label = if detail { msg!("Move Node Diagram") } else { msg!("Place Node Diagram") };
                            if ui.button(t(label)).clicked() {
                                self.set_tool(Tool::Modify);
                                self.electrical_node_placing = Some(Placement::Diagram(id));
                                self.status = crate::Status {
                                    text: t(msg!("Click the upper-left corner of the node diagram on the sheet.")).into(),
                                    error: false,
                                };
                                placing = true;
                            }
                            if detail && ui.button(t(msg!("Remove Node Diagram"))).clicked() {
                                self.run("electrical_node", json!({"id":id,"detail_sheet":null}));
                            }
                        }
                    };
                    if narrow {
                        ui.separator();
                        ui.vertical(row);
                    } else {
                        ui.horizontal(row);
                    }
                }
            });
        });
        if open && !placing {
            self.electrical_nodes = Some(panel);
        }
    }
}
