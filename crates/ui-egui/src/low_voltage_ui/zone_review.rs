//! Fire-zone review stays open when following a device or editing the plan.
use std::sync::{Arc, Weak};

use bimcraft_core::geom::P2;
use bimcraft_core::low_voltage::zone_geometry::{Assignment, Review, review};
use bimcraft_core::model::{Element, FireZoneKind, Guid, Id, Model};
use bimcraft_i18n::msg;
use egui::{Color32, Context, Painter, Pos2, Shape, Stroke};

use crate::lang::{t, tf};
use crate::{BimApp, Sheet, Tool};

pub(crate) struct Window {
    zone: Guid,
    level: Id,
    kind: FireZoneKind,
    source: Weak<Model>,
    data: Review,
}

const GAP: Color32 = Color32::from_rgb(255, 98, 85);
const WARN: Color32 = Color32::from_rgb(255, 190, 60);
const MEMBER: Color32 = Color32::from_rgb(70, 213, 182);
const NOTIFICATION: Color32 = Color32::from_rgb(128, 175, 255);

pub(crate) fn title(kind: FireZoneKind) -> &'static str {
    t(match kind {
        FireZoneKind::Detection => msg!("Zone coverage"),
        FireZoneKind::Notification => msg!("Zone composition"),
    })
}

fn reason(a: Assignment) -> &'static str {
    t(match a {
        Assignment::Inside => msg!("Inside the outline"),
        Assignment::Included => msg!("Room added manually"),
        Assignment::Excluded => msg!("Room excluded manually"),
        Assignment::Outside => msg!("Outside the outline"),
        Assignment::Boundary => msg!("On the zone boundary"),
        Assignment::WrongSpace => msg!("Different detector space"),
        Assignment::WrongHeight => msg!("Outside the height range"),
        Assignment::Unknown => msg!("Unknown"),
    })
}

impl BimApp {
    pub(crate) fn open_zone_review(&mut self, id: Id) {
        let Some(level) = self.plan_level() else { return };
        let Some(Element::FireZone(zone)) = self.session.model.elements.get(id) else { return };
        self.zone_review =
            Some(Window { zone: self.session.model.guid(id), level, kind: zone.kind, source: Weak::new(), data: Review::default() });
    }

    pub(crate) fn paint_zone_review(&self, level: Id, p: &Painter, at: impl Fn(P2) -> Pos2) {
        let Some(w) = &self.zone_review else { return };
        if level != w.level || self.sketch.is_some() || w.source.strong_count() == 0 {
            return;
        }
        let notification = w.kind == FireZoneKind::Notification;
        let outline = if notification { NOTIFICATION } else { MEMBER };
        for r in &w.data.regions {
            for ring in std::iter::once(&r.outer).chain(&r.holes) {
                p.add(Shape::closed_line(ring.iter().copied().map(&at).collect(), Stroke::new(1.5, outline)));
            }
        }
        for &q in &w.data.gaps {
            let point = at(q);
            if p.clip_rect().contains(point) {
                p.circle_filled(point, 1.7, GAP);
            }
        }
        for (id, row) in &w.data.devices {
            let color = if notification {
                match row.assignment {
                    Assignment::Unknown | Assignment::Boundary => WARN,
                    _ if row.zones.is_empty() => GAP,
                    _ => MEMBER,
                }
            } else if row.zones.len() > 1 || row.assignment == Assignment::Boundary {
                WARN
            } else if matches!(row.assignment, Assignment::Inside | Assignment::Included) {
                MEMBER
            } else if row.zones.is_empty() {
                GAP
            } else {
                continue;
            };
            let selected = self.selection.contains(id);
            p.circle_stroke(at(row.at), if selected { 13. } else { 8. }, Stroke::new(if selected { 3. } else { 1.5 }, color));
        }
    }

    pub(crate) fn zone_review_window(&mut self, ctx: &Context) {
        let Some(mut w) = self.zone_review.take() else { return };
        if self.plan_level() != Some(w.level) || self.interface != crate::settings::Interface::Engineer {
            return;
        }
        let model = self.linked_model();
        let level = model.guid(w.level);
        let Some(Element::FireZone(zone)) = model.elements.get(w.zone) else { return };
        let Some(id) = model.elements.id(w.zone) else { return };
        if !w.source.ptr_eq(&Arc::downgrade(&model)) {
            let Some(data) = review(&model, id, level) else { return };
            w.data = data;
            w.source = Arc::downgrade(&model);
        }
        let r = &w.data;
        let mut open = true;
        let mut jump = None;
        let mut next = None;
        let mut line = None;
        let notification = zone.kind == FireZoneKind::Notification;
        egui::Window::new(title(zone.kind)).open(&mut open).default_pos([32., 130.]).default_width(325.).resizable(false).show(ctx, |ui| {
            ui.set_width(325.);
            egui::ComboBox::from_id_salt("zone-review").selected_text(&zone.name).show_ui(ui, |ui| {
                for key in self.session.model.rare("fire_zone") {
                    if let Some(Element::FireZone(z)) = model.elements.get(key)
                        && z.kind == zone.kind
                        && (z.level == level
                            || z.include_rooms
                                .iter()
                                .any(|g| matches!(model.elements.get(*g),Some(Element::Room(room)) if room.level==level)))
                        && ui.selectable_label(id == key, format!("{} · #{key}", z.name)).clicked()
                    {
                        next = Some(key);
                    }
                }
            });
            if self.sketch.is_some() {
                ui.label(t(msg!("Review resumes after editing")));
                return;
            }
            if notification {
                let count = r.devices.values().filter(|row| row.zones.contains(&id)).count();
                if !r.unresolved.is_empty() {
                    ui.colored_label(WARN, t(msg!("Composition unavailable: check room boundaries.")));
                } else if count == 0 {
                    ui.colored_label(WARN, t(msg!("No notification devices in this zone.")));
                } else {
                    ui.colored_label(MEMBER, tf(msg!("Notification devices in zone: {}"), &[&count.to_string()]));
                }
            } else if r.samples == 0 {
                ui.colored_label(WARN, t(msg!("Coverage unavailable: check room boundaries, field limits and zone size.")));
            } else {
                ui.colored_label(GAP, tf(msg!("Uncovered points: {} of {}"), &[&r.gaps.len().to_string(), &r.samples.to_string()]));
                ui.small(t(msg!("Grid up to 250 mm. Nominal fields clipped by walls. Only unique assignments. Small gaps may be missed.")));
            }
            ui.separator();
            egui::ScrollArea::vertical().max_height(320.).show(ui, |ui| {
                let mut rows: Vec<_> = r.devices.iter().collect();
                if notification {
                    rows.sort_by_key(|(_, row)| row.zones.is_empty());
                }
                for (&key, row) in rows {
                    if notification {
                        let kind = model
                            .elements
                            .get(key)
                            .and_then(|e| match e {
                                Element::Component(c) => {
                                    model.families.get(&c.family).map(|f| crate::lang::category(f.category.graphics_category(), false))
                                }
                                _ => None,
                            })
                            .unwrap_or_default();
                        let color = match row.assignment {
                            Assignment::Unknown | Assignment::Boundary => WARN,
                            _ if row.zones.is_empty() => GAP,
                            _ => MEMBER,
                        };
                        let label = format!("{kind} {} #{key} · {}", row.mark, reason(row.assignment));
                        if ui.selectable_label(self.selection.contains(&key), egui::RichText::new(label).color(color)).clicked() {
                            jump = Some((key, row.at));
                        }
                        ui.push_id(key, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                for &link in &row.links {
                                    if let Some(e) = model.elements.get(link) {
                                        let label = if matches!(e, Element::ElectricalLine(_)) { msg!("Line") } else { msg!("Wire") };
                                        if ui.small_button(format!("{} #{link}", t(label))).clicked() {
                                            if let Some(g) = model.run_geom(e) {
                                                jump = Some((link, P2(g.a[0].midpoint(g.b[0]), g.a[1].midpoint(g.b[1]))));
                                            } else if matches!(e, Element::ElectricalLine(_)) {
                                                line = Some(link);
                                            }
                                        }
                                    }
                                }
                            })
                        });
                        continue;
                    }
                    let mut label = format!("{} #{key} · {}", row.mark, reason(row.assignment));
                    if row.zones.is_empty() && row.assignment != Assignment::Unknown {
                        label.push_str(&format!(" · {}", t(msg!("No zone"))));
                    }
                    if row.zones.len() > 1 {
                        label.push_str(&format!(" · {}", t(msg!("Multiple zones"))));
                    }
                    if r.invalid_fields.contains(&key) {
                        label.push_str(&format!(" · {}", t(msg!("Check height or radius"))));
                    }
                    let color = if row.zones.len() > 1 || row.assignment == Assignment::Boundary || row.assignment == Assignment::Unknown {
                        WARN
                    } else if row.zones.is_empty() {
                        GAP
                    } else if row.zones == [id] {
                        MEMBER
                    } else {
                        ui.visuals().text_color()
                    };
                    if ui.selectable_label(self.selection.contains(&key), egui::RichText::new(label).color(color)).clicked() {
                        jump = Some((key, row.at));
                    }
                    if row.zones.len() > 1 || (!row.zones.is_empty() && row.zones != [id]) {
                        ui.small(
                            row.zones
                                .iter()
                                .filter_map(|k| match model.elements.get(*k) {
                                    Some(Element::FireZone(z)) => Some(format!("{} #{k}", z.name)),
                                    _ => None,
                                })
                                .collect::<Vec<_>>()
                                .join(", "),
                        );
                    }
                }
                for g in zone.include_rooms.iter().chain(&zone.exclude_rooms).chain(&r.unresolved) {
                    if let Some(Element::Room(room)) = model.elements.get(*g)
                        && room.level == level
                        && let Some(key) = model.elements.id(*g)
                    {
                        let flag = if r.unresolved.contains(g) {
                            "?"
                        } else if zone.exclude_rooms.contains(g) {
                            "−"
                        } else {
                            "+"
                        };
                        if ui
                            .selectable_label(self.selection.contains(&key), format!("{flag} {} {} · #{key}", room.number, room.name))
                            .clicked()
                        {
                            jump = Some((key, room.point));
                        }
                    }
                }
            });
        });
        if let Some(key) = line {
            self.go_to_issue(ctx, model.guid(key), None, None);
        }
        if let Some((key, at)) = jump {
            if let Some(level) = model.elements.get(key).and_then(|e| model.level_of(e)).and_then(|g| model.elements.id(g))
                && self.plan_level() != Some(level)
            {
                self.open_sheet(Sheet::Plan(level));
            }
            self.set_tool(Tool::Modify);
            self.reveal_issue_target(key);
            self.selection = vec![key];
            self.focus_show_properties = Some(key);
            let span = P2(3500., 2400.);
            self.canvas.show(self.plan_key().unwrap_or(w.level), at - span, at + span);
        }
        if let Some(key) = next {
            self.open_zone_review(key);
        } else if open {
            self.zone_review = Some(w);
        }
    }
}
