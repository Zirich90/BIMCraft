//! Session-only acoustic assumptions. The project supplies placement and zone geometry.
use crate::lang::t;
use bimcraft_core::{
    engine::Session,
    geom::P2,
    low_voltage::zone_geometry::acoustics::{Field, Gap, Prediction},
    model::{Element, FireZoneKind, Guid},
};
use bimcraft_i18n::msg;
use egui::{Color32, Context, Ui, Vec2};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Panel {
    pub(crate) open: bool,
    pub(crate) version: u64,
    zone: Option<Guid>,
    revision: Option<Guid>,
    field: Option<Field>,
    background: BTreeMap<Guid, String>,
    references: BTreeMap<Guid, String>,
    cells: Vec<(P2, Result<Prediction, Gap>)>,
    selected: Option<P2>,
}

fn input(ui: &mut Ui, label: &str, value: &mut String) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(egui::TextEdit::singleline(value).char_limit(9).desired_width(65.).hint_text("0–200")).changed()
    })
    .inner
}

fn parse(value: &str) -> Option<f64> {
    value.trim().replace(',', ".").parse().ok().filter(|x| (0.0..=200.).contains(x))
}

fn reason(gap: Gap) -> String {
    match gap {
        Gap::Outside => t(msg!("Outside the zone")).into(),
        Gap::Empty => t(msg!("No sound sources in this zone.")).into(),
        Gap::Background => t(msg!("Enter background noise in dBA.")).into(),
        Gap::Level(id) => format!("{} №{id}", t(msg!("Enter the level at 1 m for"))),
        Gap::Near(id) => format!("< 1 {} · №{id}", t(msg!("m"))),
        Gap::Wall(id) => format!("{} №{id}", t(msg!("Path intersects wall"))),
    }
}

const COLORS: [Color32; 4] =
    [Color32::from_rgb(215, 92, 81), Color32::from_rgb(233, 170, 63), Color32::from_rgb(42, 169, 157), Color32::from_gray(109)];

fn sample(field: &Field, noise: Option<f64>, levels: &BTreeMap<Guid, f64>) -> Vec<(P2, Result<Prediction, Gap>)> {
    let Some((lo, hi)) = field.bounds() else { return Vec::new() };
    let size = hi - lo;
    let step = size.0.max(size.1) / 40.;
    if step <= 0. {
        return Vec::new();
    }
    let mut cells = Vec::new();
    for row in 0..(size.1 / step).ceil() as usize {
        for col in 0..(size.0 / step).ceil() as usize {
            let at = lo + P2(col as f64 + 0.5, row as f64 + 0.5) * step;
            let result = field.predict(at, noise, levels);
            if !matches!(result, Err(Gap::Outside)) {
                cells.push((at, result))
            }
        }
    }

    cells
}

impl Panel {
    pub(crate) fn open_zone(&mut self, zone: Guid) {
        self.open = true;
        if self.zone != Some(zone) {
            self.zone = Some(zone);
            self.revision = None;
            self.selected = None;
        }
    }

    pub(crate) fn gaps(&self, model: &bimcraft_core::model::Model, id: u64) -> Vec<String> {
        let Some(field) = Field::new(model, id) else {
            return vec![t(msg!("Unchecked. Check the zone outline, rooms and plane height.")).into()];
        };
        if field.sources.is_empty() {
            return vec![reason(Gap::Empty)];
        }
        let noise = self.background.get(&model.guid(id)).and_then(|v| parse(v));
        let mut levels = BTreeMap::new();
        let mut missing = Vec::new();
        if noise.is_none() {
            missing.push(reason(Gap::Background))
        }
        for s in &field.sources {
            if let Some(v) = self.references.get(&s.key).and_then(|v| parse(v)) {
                levels.insert(s.key, v);
            } else {
                missing.push(reason(Gap::Level(s.id)))
            }
        }
        if !missing.is_empty() {
            return missing;
        }
        let cells = sample(&field, noise, &levels);
        if cells.is_empty() {
            return vec![t(msg!("No sample centres inside the zone.")).into()];
        }
        let mut gaps = BTreeMap::new();
        for (_, result) in cells {
            if let Err(gap) = result {
                *gaps.entry(reason(gap)).or_insert(0usize) += 1;
            }
        }
        gaps.into_iter().map(|(why, n)| format!("{why} × {n}")).collect()
    }

    pub(crate) fn show(&mut self, ctx: &Context, session: &mut Session) {
        if !self.open {
            return;
        }
        let revision = session.revision();
        let model = &session.model;
        let mut open = true;
        egui::Window::new(t(msg!("Sound coverage"))).open(&mut open).default_size([510., 670.]).scroll([true, true]).show(ctx, |ui| {
            let zones: Vec<_> = model
                .rare("fire_zone")
                .into_iter()
                .filter_map(|id| {
                    let Element::FireZone(z) = model.elements.get(id)? else { return None };
                    (z.kind == FireZoneKind::Notification).then(|| (model.guid(id), format!("{} (№{id})", z.name)))
                })
                .collect();
            let Some((key, name)) = zones.iter().find(|(key, _)| Some(*key) == self.zone).or(zones.first()) else {
                ui.label(t(msg!("Create a notification zone first.")));
                return;
            };
            let mut zone = *key;
            egui::ComboBox::from_id_salt("acoustic-zone").selected_text(name).show_ui(ui, |ui| {
                for (guid, name) in &zones {
                    ui.selectable_value(&mut zone, *guid, name);
                }
            });
            if self.zone != Some(zone) || self.revision != Some(revision) {
                if self.zone != Some(zone) {
                    self.selected = None
                }
                self.zone = Some(zone);
                self.revision = Some(revision);
                self.field = model.elements.id(zone).and_then(|id| Field::new(model, id));
                self.cells.clear();
            }
            ui.label(t(msg!("Prediction at 1.5 m above level · temporary inputs, dBA (0–200)")));
            ui.weak(t(msg!("Free field, simultaneous independent sources in this zone only. No reflections or directivity.")));
            ui.weak(t(msg!(
                "Walls on this level mask paths, including openings. Other obstacles are unchecked. No compliance assessment."
            )));
            let Some(field) = &self.field else {
                ui.label(t(msg!("Unchecked. Check the zone outline, rooms and plane height.")));
                return;
            };
            if field.sources.is_empty() {
                ui.label(reason(Gap::Empty));
                return;
            }
            let bg = self.background.entry(zone).or_default();
            let mut changed = input(ui, t(msg!("Background noise")), bg);
            let noise = parse(bg);
            let mut levels = BTreeMap::new();
            for s in &field.sources {
                let text = self.references.entry(s.key).or_default();
                let label = format!("№{} · Z {:.2} {} · {}", s.id, s.z / 1000., t(msg!("m")), t(msg!("Signal at 1 m")));
                changed |= ui.push_id(s.key, |ui| input(ui, &label, text)).inner;
                if let Some(value) = parse(text) {
                    levels.insert(s.key, value);
                }
            }
            if changed {
                self.version = self.version.wrapping_add(1);
            }
            let Some((lo, hi)) = field.bounds() else { return };
            let size = hi - lo;
            let step = size.0.max(size.1) / 40.;
            if step <= 0. {
                return;
            }
            if changed || self.cells.is_empty() {
                self.cells = sample(field, noise, &levels);
            }
            if self.cells.is_empty() {
                ui.label(t(msg!("No sample centres inside the zone.")));
                return;
            }
            ui.separator();
            ui.label(t(msg!("Signal minus background, dB · click a cell")));
            ui.horizontal_wrapped(|ui| {
                for (color, label) in COLORS.into_iter().zip(["< 0", "0 … < 10", "≥ 10", t(msg!("Unchecked"))]) {
                    ui.colored_label(color, "■");
                    ui.label(label);
                }
            });
            let scale = (460. / size.0).min(265. / size.1) as f32;
            let (rect, response) = ui.allocate_exact_size(Vec2::new(size.0 as f32, size.1 as f32) * scale, egui::Sense::click());
            let pos = |p: P2| rect.left_bottom() + Vec2::new((p.0 - lo.0) as f32, (lo.1 - p.1) as f32) * scale;
            let painter = ui.painter_at(rect);
            let mut selected = None;
            for (at, result) in &self.cells {
                let cell = egui::Rect::from_center_size(pos(*at), Vec2::splat(step as f32 * scale));
                let band = match result {
                    Ok(p) if p.contrast < 0. => 0,
                    Ok(p) if p.contrast < 10. => 1,
                    Ok(_) => 2,
                    Err(_) => 3,
                };
                painter.rect_filled(cell, 0., COLORS[band]);
                if response.clicked() && response.interact_pointer_pos().is_some_and(|p| cell.contains(p)) {
                    self.selected = Some(*at)
                }
                if self.selected == Some(*at) {
                    selected = Some((*at, result))
                }
            }
            for r in &field.regions {
                for ring in std::iter::once(&r.outer).chain(&r.holes) {
                    painter.add(egui::Shape::closed_line(ring.iter().copied().map(pos).collect(), egui::Stroke::new(1., Color32::WHITE)));
                }
            }
            for source in &field.sources {
                let point = pos(source.at);
                painter.circle_filled(point, 4., Color32::BLACK);
                let right = point.x > rect.center().x;
                let below = point.y < rect.center().y;
                let anchor = egui::Align2([
                    if right { egui::Align::Max } else { egui::Align::Min },
                    if below { egui::Align::Min } else { egui::Align::Max },
                ]);
                painter.text(point, anchor, format!(" №{} ", source.id), egui::FontId::proportional(13.), Color32::WHITE);
            }
            if let Some((at, result)) = selected {
                painter.circle_stroke(pos(at), 5., (2., Color32::WHITE));
                ui.label(format!(
                    "X {:.3} · Y {:.3} {}  |  Δ {:.3} {}",
                    at.0 / 1000.,
                    at.1 / 1000.,
                    t(msg!("m")),
                    step / 1000.,
                    t(msg!("m"))
                ));
                match result {
                    Err(gap) => {
                        ui.label(reason(*gap));
                    }
                    Ok(p) => {
                        ui.strong(format!(
                            "{} {:.1} {}  |  ΔL {:+.1} {}",
                            t(msg!("Predicted signal")),
                            p.signal,
                            t(msg!("dBA")),
                            p.contrast,
                            t(msg!("dB"))
                        ));
                        for s in &field.sources {
                            if let Some(reference) = levels.get(&s.key) {
                                ui.label(format!(
                                    "№{} · {:.3} {} → {:.1} {}",
                                    s.id,
                                    s.distance_m(at),
                                    t(msg!("m")),
                                    s.contribution(at, *reference),
                                    t(msg!("dBA"))
                                ));
                            }
                        }
                    }
                }
            } else if let Some(gap) =
                self.cells.iter().find_map(|(_, r)| r.as_ref().err()).filter(|_| self.cells.iter().all(|(_, r)| r.is_err()))
            {
                ui.label(reason(*gap));
            }
        });
        self.open = open;
    }
}
