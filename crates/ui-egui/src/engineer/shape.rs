//! Type editor state is private to the open passport until Apply.
use crate::lang::t;
use bimcraft_core::{
    family::Family,
    low_voltage::{
        device_shape::{Body, MAX_BODIES, MAX_STROKES, Stroke, StrokeKind},
        passport::DevicePassport,
    },
};
use bimcraft_i18n::msg;
use egui::{Color32, DragValue, Sense, Ui, vec2};

pub(super) fn editor_row(ui: &mut Ui, wrap: bool, contents: impl FnOnce(&mut Ui)) {
    if wrap {
        ui.horizontal_wrapped(contents);
    } else {
        ui.horizontal(contents);
    }
}

pub(super) struct Editor {
    pub open: bool,
    template: Body,
    part: usize,
    tool: StrokeKind,
    start: Option<[f64; 2]>,
    step: f64,
    inherited: Vec<Vec<egui::Pos2>>,
    cells: i32,
}

impl Editor {
    pub fn new(f: &Family, ty: &str, data: &DevicePassport) -> Self {
        let mut template = Body { center: [0., 0., 0.], size: [200., 100., 200.], round: false };
        if let Ok(parts) = f.values(ty, &Default::default()).and_then(|v| f.pieces(&v))
            && !parts.is_empty()
        {
            let mut lo = [f64::INFINITY; 3];
            let mut hi = [f64::NEG_INFINITY; 3];
            for p in parts.iter().flat_map(|b| b.tris.iter().flatten()) {
                for i in 0..3 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
            }
            if (0..3).all(|i| hi[i] - lo[i] >= 0.1) {
                template.center = std::array::from_fn(|i| lo[i].midpoint(hi[i]));
                template.size = std::array::from_fn(|i| hi[i] - lo[i]);
                template.round = parts.len() == 1 && parts[0].round;
            }
        }
        let radius = data.symbol.iter().flat_map(Stroke::points).flatten().map(f64::abs).fold(0., f64::max);
        let step = (radius / 10.).ceil().max(20.);
        // Fit the family outline without changing the drawing increment or adding draft strokes.
        let inherited = super::library::family_outline(f, ty);
        let extent = inherited.iter().flatten().map(|p| p.x.abs().max(p.y.abs())).fold(0., f32::max);
        let cells = (extent / step as f32 + 1.).ceil().clamp(12., 64.) as i32;
        Self { open: false, template, part: 0, tool: StrokeKind::Line, start: None, step, inherited, cells }
    }

    pub fn show(&mut self, ui: &mut Ui, data: &mut DevicePassport, compact: bool) {
        ui.columns(2, |cols| {
            let left = &mut cols[0];
            left.strong(t(msg!("Device housing · mm")));
            let parts = &mut data.body;
            let inherited = parts.is_empty();
            editor_row(left, compact, |ui| {
                if ui
                    .add_enabled(
                        parts.len() < MAX_BODIES,
                        egui::Button::new(t(if inherited { msg!("Use envelope") } else { msg!("Add solid") })),
                    )
                    .clicked()
                {
                    self.part = parts.len();
                    let mut next = self.template.clone();
                    if let Some(prev) = parts.last() {
                        next = prev.clone();
                        next.size = next.size.map(|x| (x * 0.5).max(0.1));
                        next.center[2] += (prev.size[2] + next.size[2]) / 2.;
                    }
                    parts.push(next);
                }
                if !parts.is_empty() && ui.button(t(msg!("Restore family shape"))).clicked() {
                    parts.clear();
                    self.part = 0;
                }
            });
            if parts.is_empty() {
                left.weak(t(msg!("Family geometry · envelope preview")));
            } else {
                editor_row(left, compact, |ui| {
                    egui::ComboBox::from_id_salt("active-solid").selected_text(format!("{} / {}", self.part + 1, parts.len())).show_ui(
                        ui,
                        |ui| {
                            for i in 0..parts.len() {
                                ui.selectable_value(&mut self.part, i, (i + 1).to_string());
                            }
                        },
                    );
                    if ui.button(t(msg!("Delete"))).clicked() {
                        parts.remove(self.part);
                        self.part = self.part.saturating_sub(1);
                    }
                });
            }
            let visible = if parts.is_empty() { std::slice::from_ref(&self.template) } else { parts.as_slice() };
            preview(left, visible, self.part);
            if let Some(b) = parts.get_mut(self.part) {
                editor_row(left, compact, |ui| {
                    ui.selectable_value(&mut b.round, false, t(msg!("Box body")));
                    ui.selectable_value(&mut b.round, true, t(msg!("Round body")));
                });
                egui::Grid::new("body-size").show(left, |ui| {
                    for (i, label) in [msg!("Width"), msg!("Depth"), msg!("Height")].into_iter().enumerate() {
                        let name = ui.label(t(label));
                        ui.add(DragValue::new(&mut b.size[i]).range(0.1..=1e9).speed(1.)).labelled_by(name.id);
                        ui.label(["X", "Y", "Z"][i]);
                        ui.add(DragValue::new(&mut b.center[i]).range(-1e9..=1e9).speed(1.));
                        ui.end_row();
                    }
                });
                left.weak(t(msg!("X, Y, Z locate the solid centre in family axes.")));
            }
            let right = &mut cols[1];
            right.strong(t(msg!("Plan symbol · mm")));
            editor_row(right, compact, |ui| {
                for (tool, label) in
                    [(StrokeKind::Line, msg!("Line")), (StrokeKind::Rectangle, msg!("Rectangle")), (StrokeKind::Circle, msg!("Circle"))]
                {
                    if ui.selectable_value(&mut self.tool, tool, t(label)).clicked() {
                        self.start = None;
                    }
                }
            });
            editor_row(right, compact, |ui| {
                ui.label(t(msg!("Grid step")));
                ui.add(DragValue::new(&mut self.step).range(0.1..=1e7).speed(1.));
                if ui.button(t(msg!("Undo"))).clicked() && self.start.take().is_none() {
                    data.symbol.pop();
                }
                if ui.button(t(msg!("Reset symbol"))).clicked() {
                    data.symbol.clear();
                    self.start = None;
                }
            });
            self.draw(right, &mut data.symbol);
            right.weak(t(if self.tool == StrokeKind::Circle {
                msg!("Pick centre and radius. Right-click cancels.")
            } else {
                msg!("Pick two points. Right-click cancels.")
            }));
            if data.symbol.is_empty() {
                right.weak(t(msg!("Using family symbol")));
            } else {
                right.label(format!("{} · {} / {}", t(msg!("Custom symbol")), data.symbol.len(), MAX_STROKES));
            }
        });
        ui.separator();
        ui.weak(t(msg!("The cable approach determines the entry point. Moving the route keeps the terminal.")));
    }

    fn draw(&mut self, ui: &mut Ui, strokes: &mut Vec<Stroke>) {
        let size = ui.available_width().min(330.);
        let (rect, r) = ui.allocate_exact_size(vec2(size, size), Sense::click());
        let paint = ui.painter_at(rect);
        paint.rect_filled(rect, 3., Color32::from_rgb(24, 29, 36));
        let scale = size / (2. * self.cells as f32);
        let center = rect.center();
        let at = |[x, y]: [f64; 2]| center + vec2((x / self.step) as f32, (-y / self.step) as f32) * scale;
        for i in -self.cells..=self.cells {
            let col = if i == 0 { Color32::from_gray(105) } else { Color32::from_gray(53) };
            let d = i as f32 * scale;
            paint.vline(center.x + d, rect.y_range(), (1., col));
            paint.hline(rect.x_range(), center.y + d, (1., col));
        }
        if strokes.is_empty() {
            for line in &self.inherited {
                let points = line.iter().map(|p| center + p.to_vec2() * (scale / self.step as f32)).collect();
                paint.add(egui::Shape::line(points, (1.6, Color32::LIGHT_BLUE)));
            }
        }
        let draw = |s: &Stroke, color| {
            paint.add(egui::Shape::line(s.points().into_iter().map(at).collect(), (2., color)));
        };
        for s in strokes.iter() {
            draw(s, Color32::from_rgb(244, 191, 92));
        }
        if r.secondary_clicked() {
            self.start = None;
        }
        if let Some(p) = r.hover_pos() {
            let q = (p - center) / scale;
            let end = [f64::from(q.x.round()) * self.step, -f64::from(q.y.round()) * self.step];
            paint.circle_filled(at(end), 3., Color32::WHITE);
            if let Some(a) = self.start {
                let s = Stroke { kind: self.tool, a, b: end };
                draw(&s, Color32::LIGHT_BLUE);
                if r.clicked() && a != end && (self.tool != StrokeKind::Rectangle || (a[0] != end[0] && a[1] != end[1])) {
                    strokes.push(s);
                    self.start = None;
                }
            } else if r.clicked() && strokes.len() < MAX_STROKES {
                self.start = Some(end);
            }
        }
    }
}

pub(super) fn preview(ui: &mut Ui, parts: &[Body], active: usize) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 224.), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 3., Color32::from_rgb(24, 29, 36));
    let project = |x: f64, y: f64, z: f64| egui::pos2((x - y * 0.6) as f32, (-z - (x * 0.28 + y * 0.45)) as f32);
    let mut bounds = egui::Rect::NOTHING;
    for b in parts {
        let [lo, hi] = b.bounds();
        for x in [lo[0], hi[0]] {
            for y in [lo[1], hi[1]] {
                for z in [lo[2], hi[2]] {
                    bounds.extend_with(project(x, y, z));
                }
            }
        }
    }
    let scale = ((rect.width() - 36.) / bounds.width().max(0.01)).min((rect.height() - 36.) / bounds.height().max(0.01));
    for (i, b) in parts.iter().enumerate() {
        let color = if i == active { Color32::LIGHT_BLUE } else { Color32::GRAY };
        let ring = b.outline();
        let levels = b.bounds().map(|corner| {
            ring.iter().map(|v| rect.center() + (project(v.0, v.1, corner[2]) - bounds.center()) * scale).collect::<Vec<_>>()
        });
        for (j, (&a, &z)) in levels[0].iter().zip(&levels[1]).enumerate() {
            if !b.round || j % 6 == 0 {
                p.line_segment([a, z], (1., color));
            }
        }
        for points in levels {
            p.add(egui::Shape::closed_line(points, (1.5, color)));
        }
    }
}
