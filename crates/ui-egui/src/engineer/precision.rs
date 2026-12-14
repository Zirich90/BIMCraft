//! Absolute coordinates and plan polar measurements share the ordinary placement command.
use super::{BimApp, Model, Tool, t};
use crate::Sheet;
use bimcraft_core::{
    geom::P2,
    model::{Guid, Id, TOL},
    view3d::P3,
};
use bimcraft_i18n::msg;
use egui::{Context, Key, Pos2, Ui, vec2};

#[derive(Clone)]
pub(crate) struct Fields {
    pub(crate) values: [String; 5],
    pub(crate) polar: bool,
}
fn mm(v: f64) -> String {
    format!("{v:.6} mm")
}
impl Fields {
    pub(crate) fn new(a: P3, b: P3) -> Self {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let number = |v: f64| (v * 1000.).round() / 1000.;
        let display = |v| format!("{} mm", number(v));
        Self {
            values: [display(dx.hypot(dy)), number(dy.atan2(dx).to_degrees()).to_string(), display(b[0]), display(b[1]), display(b[2])],
            polar: true,
        }
    }
    pub(crate) fn resolve(&self, m: &Model, a: P3) -> Option<P3> {
        let parse = |i: usize| m.units.parse(&self.values[i]);
        let (x, y) = if self.polar {
            let len = parse(0)?;
            if len < 0. {
                return None;
            }
            let angle = self.values[1].trim().trim_end_matches('°').replace(',', ".").parse::<f64>().ok()?.to_radians();
            (a[0] + len * angle.cos(), a[1] + len * angle.sin())
        } else {
            (parse(2)?, parse(3)?)
        };
        let b = [x, y, parse(4)?];
        b.iter().all(|v| v.is_finite()).then_some(b)
    }
}

#[derive(Clone)]
struct Entry {
    start: P3,
    category: &'static str,
    level: Id,
    revision: Guid,
    sheet: Sheet,
    at: Pos2,
    fields: Fields,
    field: usize,
    focus: bool,
}
fn slot() -> egui::Id {
    egui::Id::new("focus-precision")
}
pub(crate) fn active(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<Entry>(slot()).is_some())
}
pub(crate) fn tab(ctx: &Context, back: bool) {
    if let Some(mut entry) = ctx.data(|d| d.get_temp::<Entry>(slot())) {
        entry.field = (entry.field + if back { 4 } else { 1 }) % 5;
        entry.focus = true;
        ctx.data_mut(|d| d.insert_temp(slot(), entry));
    } else {
        request(ctx);
    }
}
pub(crate) fn request(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(slot().with("open"), true));
}
pub(crate) fn cancel(ctx: &Context) -> bool {
    let active = ctx.data(|d| d.get_temp::<Entry>(slot()).is_some());
    if active {
        ctx.data_mut(|d| d.remove::<Entry>(slot()));
    }
    active
}

impl BimApp {
    pub(crate) fn exact_available(&self) -> bool {
        self.interface == crate::settings::Interface::Engineer
            && matches!(self.tool, Tool::Run("wire" | "cablecarrier", Some(_)))
            && (self.plan_level().is_some() || self.sheet == Sheet::View3D && (self.work_axis == 2 || self.free_run_3d))
            && self.port_pick.is_none()
    }
    fn exact_start(&self) -> Option<(Id, P3, &'static str)> {
        let Tool::Run(cat, Some(a)) = self.tool else { return None };
        let level = self.plan_level().or_else(|| self.placement_level())?;
        let m = &self.session.model;
        let start = if self.sheet == Sheet::View3D && self.free_run_3d {
            self.free_run_start.as_ref()?.0
        } else {
            [a.0, a.1, m.elevation(level) + m.units.parse(&self.beam_offset)?]
        };
        Some((level, start, cat))
    }

    pub(crate) fn place_exact(&mut self, level: Id, a: P3, b: P3) {
        let free = self.sheet == Sheet::View3D && self.free_run_3d;
        let m = self.session.model.clone();
        let z = m.elevation(level);
        let saved = (self.beam_offset.clone(), self.run_end_offset.clone(), self.run_vertical);
        self.beam_offset = mm(a[2] - z);
        self.run_end_offset = mm(b[2] - z);
        self.run_vertical = P2(a[0], a[1]).dist(P2(b[0], b[1])) <= TOL;
        self.place_run(level, P2(b[0], b[1]));
        if std::sync::Arc::ptr_eq(&m, &self.session.model) || !self.chain {
            self.beam_offset = saved.0;
        }
        self.run_end_offset = saved.1;
        self.run_vertical = saved.2;
        if free && !std::sync::Arc::ptr_eq(&m, &self.session.model) {
            self.free_run_start = self.chain.then_some((b, None));
        }
    }

    pub(super) fn exact_button(&self, ui: &mut Ui) {
        if self.exact_available() && ui.button(t(msg!("Precise input · Tab"))).clicked() {
            request(ui.ctx());
        }
    }
    pub(super) fn exact_overlay(&mut self, ctx: &Context) {
        let requested = ctx.data_mut(|d| d.remove_temp::<bool>(slot().with("open"))).unwrap_or(false);
        let existing = ctx.data(|d| d.get_temp::<Entry>(slot()));
        if existing.is_none() && !requested {
            return;
        }
        let Some((level, a, category)) = self.exact_start().filter(|_| self.exact_available()) else {
            cancel(ctx);
            return;
        };
        let revision = self.session.revision();
        let mut entry = if requested {
            let at = ctx.pointer_hover_pos().unwrap_or(self.view_rect.center());
            let mut b = a;
            if let Some(cam) = self.orbit.camera.filter(|_| self.sheet == Sheet::View3D) {
                let local = (at - self.orbit.rect.min) * self.orbit.ppp;
                b = cam.on_plane((local.x.into(), local.y.into()), a[2]).unwrap_or(a);
            } else if let Some(q) = self.canvas.cursor {
                b[0] = q.0;
                b[1] = q.1;
            }
            if self.run_vertical {
                b = a;
            }
            if !self.run_end_offset.is_empty()
                && let Some(z) = self.session.model.units.parse(&self.run_end_offset)
            {
                b[2] = self.session.model.elevation(level) + z;
            }
            Entry {
                start: a,
                category,
                level,
                revision,
                sheet: self.sheet,
                at: at + vec2(16., 14.),
                fields: Fields::new(a, b),
                field: 0,
                focus: true,
            }
        } else if let Some(old) = existing
            .filter(|s| s.start == a && s.revision == revision && s.level == level && s.category == category && s.sheet == self.sheet)
        {
            old
        } else {
            cancel(ctx);
            return;
        };
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut apply = false;
        let m = &self.session.model;
        let f = &mut entry.fields;
        egui::Window::new(t(msg!("Precise input"))).id(slot().with("popup")).fixed_pos(entry.at).resizable(false).collapsible(false).show(
            ctx,
            |ui| {
                egui::Grid::new("coords").num_columns(2).show(ui, |ui| {
                    for (i, name) in [msg!("Plan length"), msg!("Angle"), "X", "Y", "Z"].iter().enumerate() {
                        let label = ui.label(t(name));
                        let r = ui
                            .add(egui::TextEdit::singleline(&mut f.values[i]).id(slot().with(i)).desired_width(132.))
                            .labelled_by(label.id);
                        if entry.focus && i == entry.field {
                            r.request_focus();
                            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                                use egui::text::{CCursor, CCursorRange};
                                state
                                    .cursor
                                    .set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(f.values[i].chars().count()))));
                                state.store(ui.ctx(), r.id);
                            }
                        } else if !entry.focus && r.has_focus() {
                            entry.field = i;
                        }
                        if r.changed() && i != 4 {
                            f.polar = i < 2;
                            if let Some(b) = f.resolve(m, a) {
                                let other = Fields::new(a, b);
                                for j in if f.polar { 2..4 } else { 0..2 } {
                                    f.values[j].clone_from(&other.values[j]);
                                }
                            }
                        }
                        ui.end_row();
                    }
                });
                let valid = f.resolve(m, a).is_some_and(|b| super::routing3d::distance(a, b) > TOL);
                ui.horizontal(|ui| {
                    apply = ui.add_enabled(valid, egui::Button::new(t(msg!("Place segment")))).clicked()
                        || valid && ctx.input(|i| i.key_pressed(Key::Enter));
                    close |= ui.button(t("Cancel")).clicked();
                });
            },
        );
        entry.focus = false;
        if let Some(b) = f.resolve(m, a) {
            let screen = |p: P3| if self.sheet == Sheet::View3D { self.screen3(p) } else { self.screen(P2(p[0], p[1])) };
            let pts = [screen(a), screen(b)];
            if pts.iter().all(|q| q.is_finite()) {
                ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, slot()))
                    .with_clip_rect(self.view_rect)
                    .line_segment(pts, egui::Stroke::new(2., crate::style::pal().accent));
            }
            if apply && !close {
                self.place_exact(level, a, b);
                close = !self.status.error;
            }
        }
        if close {
            cancel(ctx);
        } else {
            ctx.data_mut(|d| d.insert_temp(slot(), entry));
        }
    }
}

pub(crate) fn guide(
    axes: &[(P2, P2)],
    from: Option<P2>,
    point: P2,
    reach: f64,
    s: &bimcraft_core::snap::Snaps,
) -> Option<(P2, &'static str)> {
    use bimcraft_core::snap::{Kind, Reach, among};
    let found = among(&[], axes, &[], point, Reach { point: reach, line: reach * 0.6 }, from.as_slice(), false, s);
    if !matches!(found.kind, Kind::Free | Kind::Angle | Kind::Nearest) {
        return Some((found.at, found.kind.name()));
    }
    if let Some(a) = from.filter(|a| a.dist(point) > reach * 3. && s.alignment_guides) {
        let v = point - a;
        let mut best = reach;
        let mut result = None;
        for &(p, q) in axes {
            if p.dist(q) < TOL || bimcraft_core::geom::dist_to_segment(a, p, q) > 1500. {
                continue;
            }
            let axis = (q - p).unit();
            for (u, label) in [(axis, msg!("Parallel")), (axis.perp(), msg!("Perpendicular"))] {
                if !s.perpendicular && label == "Perpendicular" {
                    continue;
                }
                let projected = a + u * v.dot(u);
                let error = projected.dist(point);
                if error < best {
                    best = error;
                    result = Some((projected, label));
                }
            }
        }
        if result.is_some() {
            return result;
        }
    }
    (found.kind == Kind::Nearest).then_some((found.at, found.kind.name()))
}

pub(crate) fn axes(m: &Model, level: Id) -> Vec<(P2, P2)> {
    let look = bimcraft_core::graphics::Look::of_3d(m);
    let g = m.guid(level);
    m.elements
        .iter()
        .filter_map(|(&id, e)| {
            use super::Element;
            if !look.shows(id) {
                return None;
            }
            match e {
                Element::Wall(w) if w.level == g && w.arc.abs() < 1e-6 => Some((w.start, w.end)),
                Element::Wire(w) | Element::CableCarrier(w) if w.level == g && w.feeder.is_none() => {
                    let axis = m.run_geom(e)?;
                    let a = P2(axis.a[0], axis.a[1]);
                    let b = P2(axis.b[0], axis.b[1]);
                    (a.dist(b) > TOL).then_some((a, b))
                }
                _ => None,
            }
        })
        .collect()
}

#[derive(Clone)]
struct Axes {
    model: std::sync::Weak<Model>,
    level: Id,
    lines: std::sync::Arc<Vec<(P2, P2)>>,
}
pub(crate) fn projected(ctx: &Context, m: &std::sync::Arc<Model>, level: Id) -> std::sync::Arc<Vec<(P2, P2)>> {
    let key = egui::Id::new("focus-axis-cache");
    let model = std::sync::Arc::downgrade(m);
    if let Some(c) = ctx.data(|d| d.get_temp::<Axes>(key))
        && c.level == level
        && model.ptr_eq(&c.model)
    {
        return c.lines;
    }
    let lines = std::sync::Arc::new(axes(m, level));
    ctx.data_mut(|d| d.insert_temp(key, Axes { model, level, lines: lines.clone() }));
    lines
}
