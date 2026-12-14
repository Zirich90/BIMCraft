//! Fire-zone drafts in Focus. The model changes only when the sketch is applied.

use bimcraft_core::geom::P2;
use bimcraft_core::model::{DEFAULT_HEIGHT, DetectorSpace, Element, FireZone, FireZoneKind, Guid, Id, MAX_COORD, Model};
use bimcraft_core::sketch::lines_of;
use bimcraft_i18n::msg;
use egui::{ComboBox, Painter, Pos2, Shape, Stroke, TextEdit, Ui};
use serde_json::{Value, json};

use super::Of;
use crate::lang::{t, tf};
use crate::{BimApp, Sheet, Tool};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Draft {
    pub(super) origin: Sheet,
    zone: FireZone,
    base: String,
    height: String,
}

const SPACES: [(Option<DetectorSpace>, &str); 3] = [
    (None, msg!("Main Space")),
    (Some(DetectorSpace::Plenum), msg!("Above Suspended Ceiling")),
    (Some(DetectorSpace::Underfloor), msg!("Below Raised Floor")),
];

fn space_label(space: Option<DetectorSpace>) -> &'static str {
    SPACES.iter().find(|(s, _)| *s == space).map_or("", |(_, label)| t(label))
}

fn room_rules_on_level(model: &Model, zone: &FireZone) -> impl Iterator<Item = (Guid, bool)> {
    zone.include_rooms
        .iter()
        .map(|&g| (g, true))
        .chain(zone.exclude_rooms.iter().map(|&g| (g, false)))
        .filter(|(g, _)| matches!(model.elements.get(*g), Some(Element::Room(room)) if room.level == zone.level))
}

impl Draft {
    fn lengths(&self, model: &Model) -> Option<(f64, f64)> {
        let units = model.units;
        let parse = |input: &str, original| {
            if input == units.length(original) { Some(original) } else { units.parse(input) }.filter(|mm| mm.is_finite())
        };
        let base = parse(&self.base, self.zone.base_offset)?;
        let height = parse(&self.height, self.zone.height)?;
        (height > 0.0 && height <= MAX_COORD && base.abs() <= MAX_COORD && (base + height).abs() <= MAX_COORD).then_some((base, height))
    }

    pub(super) fn params(&self, model: &Model, of: Of, boundary: Vec<P2>) -> Option<Value> {
        let (base_offset, height) = self.lengths(model)?;
        let mut zone = FireZone { boundary, base_offset, height, ..self.zone.clone() };
        if zone.unit.is_none() {
            let (include, exclude): (Vec<_>, Vec<_>) = room_rules_on_level(model, &zone).partition(|(_, include)| *include);
            zone.include_rooms = include.into_iter().map(|(g, _)| g).collect();
            zone.exclude_rooms = exclude.into_iter().map(|(g, _)| g).collect();
        }
        let id = if let Of::Edit(id) = of { Some(id) } else { None };
        Some(json!({"id": id, "zone": zone}))
    }
}

pub(crate) fn kind_label(kind: FireZoneKind) -> &'static str {
    t(match kind {
        FireZoneKind::Detection => msg!("Detection Zone"),
        FireZoneKind::Notification => msg!("Notification Zone"),
    })
}

impl BimApp {
    pub(crate) fn start_focus_zone(&mut self, kind: FireZoneKind, edit: Option<Id>) {
        let Some(level) = self.plan_level() else { return };
        let model = &self.session.model;
        let (of, zone) = if let Some(id) = edit {
            let Some(Element::FireZone(zone)) = model.elements.get(id) else { return };
            (Of::Edit(id), zone.clone())
        } else {
            let height = model.level_above(level).map_or(DEFAULT_HEIGHT, |above| model.elevation(above) - model.elevation(level));
            (
                Of::FireZone(level, kind),
                FireZone {
                    name: format!("{} {}", kind_label(kind), model.rare("fire_zone").len() + 1),
                    kind,
                    level: model.guid(level),
                    boundary: Vec::new(),
                    base_offset: 0.0,
                    height,
                    space: None,
                    unit: None,
                    include_rooms: Vec::new(),
                    exclude_rooms: Vec::new(),
                    notify: Vec::new(),
                },
            )
        };
        let model = model.clone();
        let origin = self.sheet;
        let lines = lines_of(&zone.boundary, &[]);
        self.start_sketch(of, lines);
        self.focus_zone_level(model.elements.id(zone.level).unwrap_or(level));
        if let Some(sketch) = &mut self.sketch {
            sketch.zone = Some(Draft { origin, base: model.units.length(zone.base_offset), height: model.units.length(zone.height), zone });
        }
        if edit.is_some() {
            self.tool = Tool::Modify;
        } else {
            self.set_shape(crate::draw::Target::Sketch, crate::draw::Shape::Line);
        }
    }

    fn focus_zone_level(&mut self, level: Id) {
        if self.plan_level() != Some(level) {
            let plan = Sheet::Plan(level);
            if let Some(sketch) = &mut self.sketch {
                sketch.plan = plan;
                sketch.drag = None;
                sketch.picked.clear();
            }
            if let Tool::SketchLine(points) = &mut self.tool {
                points.clear();
            }
            self.open_sheet(plan);
        }
    }

    pub(crate) fn focus_zone_draft(&self) -> bool {
        self.sketch.as_ref().is_some_and(|sketch| sketch.zone.is_some())
    }

    pub(crate) fn focus_zone_parameters(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui.button(t(msg!("Apply"))).clicked() {
                self.finish_sketch();
            }
            if ui.button(t(msg!("Cancel"))).clicked() {
                self.cancel_sketch();
            }
        });
        let model = self.session.model.clone();
        let Some(draft) = self.sketch.as_mut().and_then(|sk| sk.zone.as_mut()) else { return };
        let zone = &mut draft.zone;
        let mut level = zone.level;
        ui.strong(kind_label(zone.kind));
        ui.label(t(msg!("Fire zone preview")));
        let label = ui.label(t(msg!("Name")));
        ui.add(TextEdit::singleline(&mut zone.name)).labelled_by(label.id);
        let label = ui.label(t(msg!("Level")));
        ComboBox::from_id_salt("zone-level")
            .selected_text(model.level(level).map_or("", |l| l.name.as_str()))
            .show_ui(ui, |ui| {
                for (id, l) in model.levels() {
                    ui.selectable_value(&mut level, model.guid(id), &l.name);
                }
            })
            .response
            .labelled_by(label.id);
        zone.level = level;
        for (label, field) in [(msg!("Base Offset"), &mut draft.base), (msg!("Height"), &mut draft.height)] {
            ui.horizontal(|ui| {
                let label = ui.label(t(label));
                ui.add(TextEdit::singleline(field).desired_width(85.0)).labelled_by(label.id);
            });
        }
        if zone.kind == FireZoneKind::Detection {
            ui.add_enabled_ui(zone.unit.is_none(), |ui| {
                ComboBox::from_id_salt("zone-space").selected_text(space_label(zone.space)).show_ui(ui, |ui| {
                    for (space, label) in SPACES {
                        ui.selectable_value(&mut zone.space, space, t(label));
                    }
                });
            });
            notification_links(ui, &model, zone);
        }
        room_rules(ui, &model, zone);
        if let Some(id) = model.elements.id(level) {
            self.focus_zone_level(id);
        }
    }

    pub(crate) fn paint_zone_rooms(&mut self, model: &std::sync::Arc<Model>, p: &Painter, at: impl Fn(P2) -> Pos2) {
        let Some(draft) = self.sketch.as_ref().and_then(|sk| sk.zone.as_ref()) else { return };
        let rules: Vec<_> =
            room_rules_on_level(model, &draft.zone).filter_map(|(guid, include)| model.elements.id(guid).map(|id| (id, include))).collect();
        let ids: Vec<_> = rules.iter().map(|&(id, _)| id).collect();
        let outlines = self.canvas.drawing.room_outlines(model, &ids);
        for (id, include) in rules {
            let Some(Element::Room(room)) = model.elements.get(id) else { continue };
            let color = if include { egui::Color32::from_rgb(54, 180, 145) } else { egui::Color32::from_rgb(235, 133, 62) };
            let bounded = if let Some((outline, true)) = outlines.get(&id) {
                let mut ring: Vec<_> = outline.iter().copied().map(&at).collect();
                ring.extend(ring.first().copied());
                p.extend(Shape::dashed_line(&ring, Stroke::new(2.0, color), 6.0, 4.0));
                true
            } else {
                false
            };
            let sign = if include { "+" } else { "−" };
            p.text(
                at(room.point) + egui::vec2(10., -10.),
                egui::Align2::LEFT_BOTTOM,
                if bounded { sign.to_owned() } else { format!("{sign} ?") },
                egui::FontId::proportional(17.),
                color,
            );
        }
    }

    pub(crate) fn selected_focus_zone(&mut self, ui: &mut Ui, id: Id, zone: &FireZone) {
        let model = &self.session.model;
        let units = model.units;
        ui.heading(kind_label(zone.kind));
        ui.strong(&zone.name);
        if let Some(level) = model.level(zone.level) {
            ui.label(&level.name);
        }
        if zone.kind == FireZoneKind::Detection {
            ui.label(space_label(zone.space));
        }
        let bottom = model.elevation(zone.level) + zone.base_offset;
        ui.label(tf(msg!("Elevation range: {} … {}"), &[&units.with_unit(bottom), &units.with_unit(bottom + zone.height)]));
        if self.plan_level().is_some() && ui.button(crate::low_voltage_ui::zone_review::title(zone.kind)).clicked() {
            self.open_zone_review(id);
        }
        if ui.add_enabled(self.plan_level().is_some(), egui::Button::new(t(msg!("Edit Boundary")))).clicked() {
            self.start_focus_zone(zone.kind, Some(id));
        }
    }
}

pub(crate) fn room_rules(ui: &mut Ui, model: &Model, zone: &mut FireZone) {
    ui.push_id("zone-rooms", |ui| {
        ui.label(t(msg!("Room Overrides")));
        let lookup = model.lookup();
        let mut any = false;
        for room_id in lookup.referrers(&zone.level) {
            let Some(Element::Room(room)) = model.elements.get(room_id) else { continue };
            if room.level != zone.level {
                continue;
            }
            any = true;
            let guid = model.guid(room_id);
            let was = if zone.include_rooms.contains(&guid) {
                Some(true)
            } else if zone.exclude_rooms.contains(&guid) {
                Some(false)
            } else {
                None
            };
            let mut rule = was;
            let choices = [(None, msg!("By Boundary")), (Some(true), msg!("Include")), (Some(false), msg!("Exclude"))];
            ui.horizontal_wrapped(|ui| {
                ComboBox::from_id_salt(room_id)
                    .selected_text(t(choices.iter().find(|(value, _)| *value == rule).map_or("", |(_, label)| label)))
                    .show_ui(ui, |ui| {
                        for (value, label) in choices {
                            ui.selectable_value(&mut rule, value, t(label));
                        }
                    });
                ui.label(format!("{} {} ({room_id})", room.number, room.name));
            });
            if rule != was {
                zone.include_rooms.retain(|g| *g != guid);
                zone.exclude_rooms.retain(|g| *g != guid);
                zone.include_rooms.extend((rule == Some(true)).then_some(guid));
                zone.exclude_rooms.extend((rule == Some(false)).then_some(guid));
            }
        }
        if !any {
            ui.weak(t(msg!("No rooms on this level")));
        }
    });
}

pub(crate) fn notification_links(ui: &mut Ui, model: &Model, zone: &mut FireZone) {
    let targets: Vec<_> = model
        .rare("fire_zone")
        .into_iter()
        .filter_map(|id| match model.elements.get(id) {
            Some(Element::FireZone(target)) if target.kind == FireZoneKind::Notification => Some((id, target)),
            _ => None,
        })
        .collect();
    if targets.is_empty() {
        return;
    }
    ui.collapsing(t(msg!("Notify on Fire")), |ui| {
        for (id, target) in targets {
            let guid = model.guid(id);
            let mut on = zone.notify.contains(&guid);
            if ui.checkbox(&mut on, format!("{} ({id})", target.name)).changed() {
                set_notification(zone, guid, on);
            }
        }
    });
}

pub(crate) fn set_notification(zone: &mut FireZone, guid: Guid, on: bool) {
    zone.notify.retain(|g| *g != guid);
    zone.notify.extend(on.then_some(guid));
}
