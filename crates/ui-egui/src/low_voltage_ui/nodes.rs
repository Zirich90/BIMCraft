use bimcraft_core::model::Element;
use bimcraft_i18n::msg;
use serde_json::json;

use crate::{BimApp, Tool, lang::t};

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
                Element::ElectricalNode(n) => Some((id, n.name.clone(), n.devices.len(), n.placement.is_some())),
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
        Window::new(t(msg!("Electrical Equipment Nodes"))).open(&mut open).default_width(500.0).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut panel.name).hint_text(t(msg!("Name"))).char_limit(80));
                if ui
                    .add_enabled(!devices.is_empty() && !panel.name.trim().is_empty(), Button::new(t(msg!("Create Node from Selection"))))
                    .clicked()
                    && self.run("electrical_node", json!({"name":panel.name,"devices":devices})).is_some()
                {
                    panel.name.clear();
                }
            });
            ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                for (id, name, count, placed) in nodes {
                    ui.horizontal(|ui| {
                        if ui.link(&name).clicked() {
                            self.open_electrical_node_diagram(id);
                        }
                        ui.weak(count.to_string());
                        let label = if placed { msg!("Move Node Symbol") } else { msg!("Place Node Symbol") };
                        if ui.add_enabled(self.plan_key().is_some(), Button::new(t(label))).clicked() {
                            self.set_tool(Tool::Modify);
                            self.electrical_node_placing = Some(id);
                            self.status = crate::Status { text: t(msg!("Click the plan to place the node symbol.")).into(), error: false };
                            placing = true;
                        }
                    });
                }
            });
        });
        if open && !placing {
            self.electrical_nodes = Some(panel);
        }
    }
}
