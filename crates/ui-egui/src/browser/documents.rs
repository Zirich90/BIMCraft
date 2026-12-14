use super::{BimApp, Element, Node, Sheet, Ui, t};
use crate::engineer::PanelFocus;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grouping {
    #[default]
    Set,
    System,
    Kind,
}

impl BimApp {
    pub(super) fn grouping_menu(&mut self, ui: &mut Ui) {
        let ru = crate::lang::get() == crate::lang::Lang::Russian;
        let labels = if ru {
            ["По комплектам", "По системам", "По типам документов"]
        } else {
            ["By print set", "By system", "By document type"]
        };
        let group = crate::ribbon::command_group(ui, labels[self.sheet_grouping as usize], |ui| {
            for (kind, label) in [Grouping::Set, Grouping::System, Grouping::Kind].into_iter().zip(labels) {
                if ui.selectable_value(&mut self.sheet_grouping, kind, label).clicked() {
                    ui.close();
                }
            }
        });
        Self::panel_target(&group.response, PanelFocus::Sheets);
    }

    pub(super) fn document_tree(&self) -> Vec<Node> {
        let m = &self.session.model;
        let sheets = self.sheets();
        let ru = crate::lang::get() == crate::lang::Lang::Russian;
        let leaf = |id, label: &str| self.view_leaf(label, Sheet::Paper(id));
        if self.sheet_grouping == Grouping::Set {
            let by_id: BTreeMap<_, _> = sheets.iter().map(|(id, name)| (*id, name.as_str())).collect();
            let mut listed = BTreeSet::new();
            let mut sets = Vec::new();
            for (name, set) in &m.print_sets {
                let kids: Vec<_> = set
                    .views
                    .iter()
                    .filter_map(|&g| {
                        let id = m.elements.id(g)?;
                        let label = by_id.get(&id)?;
                        listed.insert(id);
                        Some(leaf(id, label))
                    })
                    .collect();
                if !kids.is_empty() {
                    sets.push(Node::group(name, true, kids));
                }
            }
            let rest: Vec<_> = sheets.iter().filter(|(id, _)| !listed.contains(id)).map(|(id, name)| leaf(*id, name)).collect();
            if sets.is_empty() {
                return rest;
            }
            if !rest.is_empty() {
                sets.push(Node::group(if ru { "Вне комплектов" } else { "Unassigned" }, true, rest));
            }
            return sets;
        }
        let mut groups = BTreeMap::<String, Vec<Node>>::new();
        for (id, label) in sheets {
            let views = m.on_sheet(id).into_iter().filter_map(|key| match m.elements.get(key) {
                Some(Element::Viewport(v)) => Some(v.view),
                _ => None,
            });
            let mut names = BTreeSet::new();
            let lower = label.to_lowercase();
            if self.sheet_grouping == Grouping::System {
                use bimcraft_core::low_voltage::systems::System;
                for view in views {
                    if let Some(sys) = bimcraft_core::graphics::graphics_of(m, view).and_then(|g| g.resolved(m).low_voltage_system) {
                        names.insert(t(crate::low_voltage_ui::profile_label(sys)).to_owned());
                    }
                }
                if names.is_empty() {
                    for word in lower.split(|c: char| !c.is_alphanumeric()) {
                        if let Some(sys) = System::named(word) {
                            names.insert(t(crate::low_voltage_ui::profile_label(sys)).to_owned());
                        } else if matches!(word, "соуэ" | "soue") {
                            names.insert(if ru { "СОУЭ" } else { "SOUE" }.to_string());
                        }
                    }
                }
            } else {
                let kind = if lower.contains("схем") || lower.contains("узел") || lower.contains("diagram") {
                    Some(("Схемы и узлы", "Diagrams"))
                } else if lower.contains("план") || lower.contains("plan ") {
                    Some(("Планы", "Plans"))
                } else {
                    views
                        .filter_map(|v| match m.elements.get(v) {
                            Some(Element::Level(_) | Element::PlanView(_)) => Some((0, ("Планы", "Plans"))),
                            Some(Element::Section(_) | Element::Elevation(_)) => Some((1, ("Разрезы и фасады", "Sections and elevations"))),
                            Some(Element::View3D(_)) => Some((2, ("3D-виды", "3D views"))),
                            Some(Element::Schedule(_)) => Some((3, ("Ведомости", "Schedules"))),
                            _ => None,
                        })
                        .min()
                        .map(|(_, n)| n)
                };
                if let Some((r, en)) = kind {
                    names.insert(if ru { r } else { en }.to_owned());
                }
            }
            if names.is_empty() {
                names.insert(if ru { "Прочее" } else { "Other" }.to_owned());
            }
            for name in names {
                groups.entry(name).or_default().push(leaf(id, &label));
            }
        }
        groups.into_iter().map(|(name, kids)| Node::group(&name, true, kids)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grouping_preserves_publication_order_and_unlisted_sheets() {
        let mut s = bimcraft_core::engine::Session::new();
        s.script(
            r#"sheet {"name":"План СПС","number":"A01"}
sheet {"name":"План СОТ","number":"A02"}
sheet {"name":"Узел","number":"A03"}
print_set {"name":"ИОС5","views":["A02","A01"]}"#,
        )
        .unwrap();
        let mut app = BimApp::new(s);
        let list = app.document_tree();
        assert_eq!(list[0].label, "ИОС5");
        assert!(list[0].kids[0].label.starts_with("A02"));
        assert_eq!(list[1].kids.len(), 1);
        app.sheet_grouping = Grouping::System;
        assert_eq!(app.document_tree().len(), 3);
        app.sheet_grouping = Grouping::Kind;
        assert_eq!(app.document_tree().len(), 2);
        assert_eq!(app.session.model.print_sets["ИОС5"].views.len(), 2);
    }
}
