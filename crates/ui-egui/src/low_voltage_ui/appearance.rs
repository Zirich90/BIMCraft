use bimcraft_core::{
    low_voltage::{route_head, route_members, systems::System},
    model::{Element, Guid},
};
use bimcraft_i18n::msg;
use serde_json::{Value, json};
use std::collections::BTreeMap;

use crate::{BimApp, lang::t};

pub(crate) struct Appearance {
    colors: BTreeMap<System, Option<[u8; 3]>>,
    element: Option<(Guid, ElementAppearance)>,
    view: Option<Guid>,
    filter: Option<System>,
    filter_changed: bool,
    error: String,
}

enum ElementAppearance {
    Equipment(Vec<System>),
    Run { name: String, color: Option<[u8; 3]>, whole: bool },
}

pub(crate) fn combo(ui: &mut egui::Ui, id: &str, profile: &mut Option<System>, empty: &str) {
    let label = |profile| t(super::profile_label(profile));
    egui::ComboBox::from_id_salt(id).selected_text(profile.map_or(t(empty), label)).show_ui(ui, |ui| {
        ui.selectable_value(profile, None, t(empty));
        for system in System::GRAPHIC_SYSTEMS {
            ui.selectable_value(profile, Some(system), label(system));
        }
    });
}

impl BimApp {
    pub(crate) fn open_low_voltage_appearance(&mut self) {
        let m = &self.session.model;
        let element = match self.selection.as_slice() {
            [id] => match m.elements.get(*id) {
                Some(Element::Component(c)) => Some((m.guid(*id), ElementAppearance::Equipment(c.systems.clone()))),
                Some(Element::Wire(r) | Element::Cable(r) | Element::CableCarrier(r)) => {
                    Some((m.guid(*id), ElementAppearance::Run { name: r.system.clone(), color: r.plan_color, whole: r.route.is_some() }))
                }
                _ => None,
            },
            _ => None,
        };
        let view = match self.sheet {
            crate::Sheet::Plan(id) | crate::Sheet::Ceiling(id) => Some(m.guid(id)),
            _ => None,
        };
        let filter = view.and_then(|id| bimcraft_core::graphics::graphics_of(m, id)).and_then(|g| g.resolved(m).low_voltage_system);
        self.low_voltage_appearance =
            Some(Appearance { colors: BTreeMap::new(), element, view, filter, filter_changed: false, error: String::new() });
    }

    pub(crate) fn low_voltage_appearance_window(&mut self, ctx: &egui::Context) {
        let Some(mut panel) = self.low_voltage_appearance.take() else { return };
        let m = &self.session.model;
        let mut apply = false;
        let mut cancel = false;
        let response = crate::popup::Modal::new(egui::Id::new("low-voltage-appearance"), t(msg!("Low Voltage Appearance")))
            .width(460.0)
            .show(ctx, |ui| {
                if let Some((_, element)) = &mut panel.element {
                    match element {
                        ElementAppearance::Equipment(systems) => {
                            ui.label(t(msg!("System for Material Takeoff")));
                            let mut primary = systems.first().copied();
                            combo(ui, "primary-equipment-system", &mut primary, msg!("Infer from Model"));
                            if primary != systems.first().copied() {
                                if let Some(primary) = primary {
                                    if !systems.is_empty() {
                                        systems.remove(0);
                                    }
                                    systems.retain(|system| *system != primary);
                                    systems.insert(0, primary);
                                } else {
                                    systems.clear();
                                }
                            }
                            if let Some(primary) = primary {
                                ui.label(t(msg!("Also Show in Systems")));
                                ui.horizontal_wrapped(|ui| {
                                    for system in System::GRAPHIC_SYSTEMS.into_iter().filter(|system| *system != primary) {
                                        let mut selected = systems.contains(&system);
                                        if ui.checkbox(&mut selected, t(super::profile_label(system))).changed() {
                                            if selected {
                                                systems.push(system);
                                            } else {
                                                systems.retain(|value| *value != system);
                                            }
                                        }
                                    }
                                });
                            }
                        }
                        ElementAppearance::Run { name, color, whole } => {
                            ui.label(t(msg!("Cable or Carrier System")));
                            let mut profile = System::named(name);
                            combo(ui, "run-system", &mut profile, msg!("Infer from Model"));
                            if profile != System::named(name) {
                                *name = profile.map_or("", System::code).to_owned();
                            }
                            ui.horizontal(|ui| {
                                ui.label(t(msg!("Custom Cable Color")));
                                let mut shown = color.unwrap_or_else(|| profile.map_or([24, 24, 24], |profile| profile.color(m)));
                                if ui.color_edit_button_srgb(&mut shown).changed() {
                                    *color = Some(shown);
                                }
                                if ui.button(t(msg!("Use System Color"))).clicked() {
                                    *color = None;
                                }
                            });
                            ui.checkbox(whole, t(msg!("Apply to Whole Cable Route")));
                        }
                    }
                    ui.separator();
                }
                if panel.view.is_some() {
                    ui.label(t(msg!("System Shown on This Plan")));
                    let old = panel.filter;
                    combo(ui, "shown-on-plan", &mut panel.filter, msg!("All Systems"));
                    panel.filter_changed |= old != panel.filter;
                    ui.separator();
                }
                ui.label(t(msg!("Project System Colors")));
                let height = if panel.element.is_none()
                    && crate::style::dark_focus()
                    && crate::lang::get() == crate::lang::Lang::Russian
                    && self.interface == crate::Interface::Engineer
                {
                    (ctx.content_rect().height() - 300.).clamp(250., 480.)
                } else {
                    250.
                };
                egui::ScrollArea::vertical().max_height(height).show(ui, |ui| {
                    for system in System::GRAPHIC_SYSTEMS {
                        let mut shown =
                            panel.colors.get(&system).map_or_else(|| system.color(m), |c| c.unwrap_or_else(|| system.default_color()));
                        ui.horizontal(|ui| {
                            let swatch = ui.color_edit_button_srgb(&mut shown);
                            let name = t(super::profile_label(system));
                            let label = if system == System::Ots && crate::lang::get() == crate::lang::Lang::Russian {
                                ui.label(format!("ОТС · {name}"))
                            } else {
                                ui.label(name)
                            };
                            if swatch.has_focus()
                                && crate::style::dark_focus()
                                && crate::lang::get() == crate::lang::Lang::Russian
                                && self.interface == crate::Interface::Engineer
                            {
                                ui.painter().rect_stroke(
                                    swatch.rect.expand(2.),
                                    3.,
                                    (2., ui.visuals().selection.stroke.color),
                                    egui::StrokeKind::Outside,
                                );
                                if swatch.gained_focus() {
                                    swatch.scroll_to_me(None);
                                }
                            }
                            if swatch.labelled_by(label.id).changed() {
                                panel.colors.insert(system, Some(shown));
                            }
                            if shown != system.default_color() && ui.small_button(t(msg!("Reset"))).clicked() {
                                panel.colors.insert(system, None);
                            }
                        });
                    }
                });
                if !panel.error.is_empty() {
                    ui.label(&panel.error);
                }
                ui.horizontal(|ui| {
                    apply = ui.button(t(msg!("Apply"))).clicked();
                    cancel = ui.button(t("Cancel")).clicked();
                });
            });
        if apply {
            let mut commands: Vec<(&str, Value)> = Vec::new();
            if !panel.colors.is_empty() {
                commands.push(("low_voltage_graphics", json!({"colors":panel.colors})));
            }
            if panel.filter_changed
                && let Some(view) = panel.view
            {
                commands.push(("modify", json!({"id":view,"graphics":{"low_voltage_system":panel.filter}})));
            }
            if let Some((guid, element)) = &panel.element {
                match element {
                    ElementAppearance::Equipment(systems) => commands.push(("modify", json!({"id":guid,"systems":systems}))),
                    ElementAppearance::Run { name, color, whole } => {
                        let mut request = json!({"id":guid,"system":name,"plan_color":color});
                        if *whole && matches!(m.elements.get(*guid), Some(Element::Wire(_))) {
                            request = json!({"ids":route_members(m, route_head(m, *guid)),"system":name,"plan_color":color});
                        }
                        commands.push(("modify", request));
                    }
                }
            }
            match self.exec_batch(t(msg!("Low Voltage Appearance")), &commands) {
                Ok(_) => return,
                Err(error) => panel.error = error,
            }
        }
        if !cancel && !response.should_close() {
            self.low_voltage_appearance = Some(panel);
        }
    }
}
