//! Confirm only the batch reviewed for this particular document revision.
use super::impact::{self, Impact};
use crate::{BimApp, lang::t, popup};
use bimcraft_core::{
    low_voltage::{
        network::group::{Changes, Group, NOTE, Preview},
        systems::System,
    },
    model::{Element, Guid, Id, Model},
};
use bimcraft_i18n::msg;
use egui::{Button, Ui};

pub(crate) struct Editor {
    revision: Guid,
    project: u64,
    selection: Vec<Id>,
    group: Group,
    edit: Changes,
    preview: Option<Result<(Preview, Impact), String>>,
    refreshed: bool,
}

fn label(system: System) -> &'static str {
    t(super::profile_label(system))
}

fn systems(list: &[System]) -> String {
    list.iter().copied().map(label).collect::<Vec<_>>().join(", ")
}

fn field<T: PartialEq>(
    ui: &mut Ui,
    name: &str,
    mut values: impl Iterator<Item = T>,
    target: &mut Option<T>,
    fallback: T,
    display: impl Fn(&T) -> String,
    input: impl FnOnce(&mut Ui, &mut T),
) {
    let Some(first) = values.next() else { return };
    let mixed = values.any(|v| v != first);
    let old = if mixed { t(msg!("Mixed values")).to_owned() } else { display(&first) };
    ui.push_id(name, |ui| {
        ui.horizontal(|ui| {
            let mut enabled = target.is_some();
            if ui
                .allocate_ui_with_layout(egui::vec2(195., 23.), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.set_min_width(195.);
                    ui.checkbox(&mut enabled, t(name)).changed()
                })
                .inner
            {
                *target = enabled.then_some(if mixed { fallback } else { first });
            }
            let old = if old.is_empty() { "—" } else { &old };
            ui.add_sized([155., 23.], egui::Label::new(egui::RichText::new(old).weak()).truncate()).on_hover_text(old);
            if let Some(value) = target {
                ui.label("→");
                input(ui, value);
            }
        });
    });
}

fn choose(ui: &mut Ui, system: &mut System) {
    egui::ComboBox::from_id_salt("system").width(214.).selected_text(label(*system)).show_ui(ui, |ui| {
        for s in System::GRAPHIC_SYSTEMS {
            ui.selectable_value(system, s, label(s));
        }
    });
}

impl Editor {
    pub(crate) fn new(revision: Guid, m: &Model, selection: &[Id]) -> Self {
        Self {
            revision,
            project: m.uid,
            selection: selection.to_vec(),
            group: Group::new(m, selection),
            edit: Changes::default(),
            preview: None,
            refreshed: false,
        }
    }

    fn form(&mut self, ui: &mut Ui, m: &Model) {
        let g = &self.group;
        let edit = &mut self.edit;
        ui.horizontal_wrapped(|ui| {
            for (name, ids) in [(msg!("Devices"), &g.devices), (msg!("Cables"), &g.cables), (msg!("Cable segments"), &g.segments)] {
                ui.strong(format!("{} · {}", t(name), ids.len()));
            }
            if g.skipped > 0 {
                ui.weak(format!("{} · {}", t(msg!("Skipped objects")), g.skipped));
            }
        });
        let devices = || {
            g.devices.iter().filter_map(|id| match m.elements.get(*id) {
                Some(Element::Component(c)) => Some(c),
                _ => None,
            })
        };
        let wires = || g.segments.iter().filter_map(|id| m.run_of(*id));
        if !g.devices.is_empty() || !g.segments.is_empty() {
            ui.separator();
            ui.weak(t(msg!("Check only the fields to change. Current values are on the left.")));
            let notes = g.devices.iter().chain(&g.segments).map(|id| {
                m.elements
                    .get(*id)
                    .and_then(Element::params)
                    .and_then(|p| p.get(NOTE))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_owned()
            });
            let text = |ui: &mut Ui, v: &mut String| {
                ui.add(egui::TextEdit::singleline(v).desired_width(214.));
            };
            field(ui, msg!("Network note"), notes, &mut edit.note, String::new(), String::clone, text);
            if !g.devices.is_empty() {
                ui.separator();
                ui.strong(t(msg!("Devices")));
                let mut primary = edit.primary.map(Some);
                field(
                    ui,
                    msg!("Material takeoff system"),
                    devices().map(|c| c.systems.first().copied()),
                    &mut primary,
                    Some(System::Sps),
                    |v| v.map_or(t(msg!("Infer from Model")), label).into(),
                    |ui, v| choose(ui, v.get_or_insert(System::Sps)),
                );
                edit.primary = primary.flatten();
                field(
                    ui,
                    msg!("Replace display systems"),
                    devices().map(|c| c.systems.iter().skip(1).copied().collect::<Vec<_>>()),
                    &mut edit.additional,
                    vec![],
                    |v| systems(v),
                    |ui, v| {
                        egui::ComboBox::from_id_salt("display")
                            .width(214.)
                            .selected_text(if v.is_empty() { t(msg!("None selected")).into() } else { systems(v) })
                            .show_ui(ui, |ui| {
                                for s in System::GRAPHIC_SYSTEMS {
                                    let mut selected = v.contains(&s);
                                    if ui.checkbox(&mut selected, label(s)).changed() {
                                        if selected {
                                            v.push(s);
                                        } else {
                                            v.retain(|p| *p != s);
                                        }
                                    }
                                }
                            });
                    },
                );
            }
            if !g.segments.is_empty() {
                ui.separator();
                ui.strong(t(msg!("Cables")));
                field(ui, msg!("Cable designation"), wires().map(|w| w.cable.clone()), &mut edit.cable, String::new(), String::clone, text);
                field(
                    ui,
                    msg!("Cable reserve (%)"),
                    wires().map(|w| w.reserve),
                    &mut edit.reserve,
                    0.,
                    |v| format!("{v} %"),
                    |ui, v| {
                        let response = ui.add(egui::DragValue::new(v).range(0.0..=100.).suffix(" %"));
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::DragValue, true, t(msg!("Cable reserve (%)"))));
                    },
                );
                let mut system = edit.system.map(|s| s.code().to_owned());
                field(
                    ui,
                    msg!("Cable system"),
                    wires().map(|w| w.system.clone()),
                    &mut system,
                    String::new(),
                    |v| System::named(v).map_or_else(|| v.clone(), |s| label(s).into()),
                    |ui, v| {
                        let mut s = System::named(v).unwrap_or(System::Sps);
                        choose(ui, &mut s);
                        *v = s.code().to_owned();
                    },
                );
                edit.system = system.as_deref().and_then(System::named);
            }
        }
        ui.separator();
    }

    fn review(&mut self, m: &std::sync::Arc<Model>) {
        self.preview = Some(self.group.preview(m, &self.edit).map(|batch| {
            let mut impact = Impact::default();
            if self.edit.reserve.is_some() && !self.group.segments.is_empty() {
                let members = |model: &Model| {
                    model
                        .elements
                        .with_guids()
                        .filter_map(|(id, _, e)| {
                            let Element::Wire(w) = e else { return None };
                            let original = w.feeder.as_ref().and_then(|f| model.elements.id(f.wire)).unwrap_or(id);
                            self.group.segments.contains(&original).then_some(id)
                        })
                        .collect::<Vec<_>>()
                };
                impact.length(
                    msg!("Length with reserve"),
                    impact::length(m, members(m), true),
                    impact::length(&batch.model, members(&batch.model), true),
                );
            }
            (batch, impact)
        }));
    }

    fn contents(&self, ui: &mut Ui, m: &Model) {
        let g = &self.group;
        let preview = self.preview.as_ref().and_then(|p| p.as_ref().ok());
        let m = preview.map_or(m, |(p, _)| p.model.as_ref());
        ui.strong(if preview.is_some() { t(msg!("After applying")) } else { t(msg!("Group contents")) });
        egui::ScrollArea::vertical().id_salt("members").max_height(220.).show(ui, |ui| {
            for &id in g.devices.iter().chain(&g.segments) {
                let name = match m.elements.get(id) {
                    Some(Element::Component(c)) => format!("{} · {}", t(&c.family), systems(&c.systems)),
                    Some(Element::Wire(w)) => {
                        format!(
                            "{} · {} · {} %",
                            w.cable,
                            System::named(&w.system).map_or_else(|| w.system.clone(), |s| label(s).to_owned()),
                            w.reserve
                        )
                    }
                    _ => continue,
                };
                let note =
                    m.elements.get(id).and_then(Element::params).and_then(|p| p.get(NOTE)).and_then(|v| v.as_str()).unwrap_or_default();
                let row = format!("#{id}  {} · {note}", name.trim_end_matches(" · "));
                let row = row.trim_end_matches(" · ");
                ui.add(egui::Label::new(row).truncate()).on_hover_text(row);
            }
        });
    }
}

impl BimApp {
    pub(crate) fn network_group_window(&mut self, ctx: &egui::Context) {
        let Some(mut panel) = self.network_group.take() else { return };
        if panel.project != self.session.model.uid || panel.selection != self.selection {
            return;
        }
        let revision = self.session.revision();
        let changed = revision != panel.revision;
        if changed {
            panel.revision = revision;
            panel.group = Group::new(&self.session.model, &panel.selection);
            if panel.preview.is_some() {
                panel.review(&self.session.model);
                panel.refreshed = true;
            }
            ctx.request_repaint();
        }
        let mut close = false;
        let mut apply = false;
        let title = t(msg!("Edit group"));
        let modal = popup::Modal::new(egui::Id::new("network-group"), title).width(660.).show(ctx, |ui| {
            popup::body(ui, |ui| {
                let old = panel.edit.clone();
                panel.form(ui, &self.session.model);
                if panel.edit != old {
                    panel.preview = None;
                    panel.refreshed = false;
                }
                if panel.refreshed {
                    ui.weak(t(msg!("The project changed. Review the updated preview.")));
                }
                panel.contents(ui, &self.session.model);
                match &panel.preview {
                    Some(Err(e)) => {
                        impact::heading(ui);
                        impact::blocked(ui, e);
                    }
                    Some(Ok((batch, _))) if batch.commands.is_empty() => {
                        ui.weak(t(msg!("No changes to apply")));
                    }
                    Some(Ok((_, report))) => {
                        report.show(ui);
                        ui.strong(t(msg!("Connections checked. Apply as one undo step.")));
                    }
                    None => {}
                }
            });
            popup::footer(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.add_enabled(panel.edit != Changes::default(), Button::new(t(msg!("Preview")))).clicked() {
                        panel.review(&self.session.model);
                    }
                    let ready = !changed && matches!(&panel.preview,Some(Ok((batch, _))) if !batch.commands.is_empty());
                    apply = ui.add_enabled(ready, Button::new(t(msg!("Apply group")))).clicked();
                    close = ui.button(t(msg!("Cancel"))).clicked();
                });
            });
        });
        if apply && let Some(Ok((batch, _))) = &panel.preview {
            match self.exec_batch(title, &batch.commands) {
                Ok(_) => return,
                Err(e) => panel.preview = Some(Err(e)),
            }
        }
        if !close && !modal.should_close() {
            self.network_group = Some(panel);
        }
    }
}
