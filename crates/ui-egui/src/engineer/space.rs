use bimcraft_core::{
    background_grid::BackgroundGrid,
    graphics::Look,
    low_voltage::systems::engineering_colors,
    model::{Element, Id, Model},
    render::Rgb,
    view3d::{Camera, P3, PlaneMark, Surface},
};
use egui::{Align2, Color32, FontId, Painter, Pos2, Stroke, vec2};
use std::sync::{Arc, Weak};

/// The view model changes on edits, undo and temporary hide/isolate, not on camera motion.
#[derive(Default)]
pub(crate) struct Space {
    source: Weak<Model>,
    colors: Vec<(Id, Rgb)>,
    axes: Vec<Id>,
    pub(crate) devices: std::collections::BTreeSet<Id>,
}

impl Space {
    pub(crate) fn refresh(&mut self, model: &Arc<Model>, tints: &mut Vec<(Id, Rgb)>) {
        if !self.source.ptr_eq(&Arc::downgrade(model)) {
            self.source = Arc::downgrade(model);
            self.colors = engineering_colors(model);
            self.colors.sort_unstable_by_key(|item| item.0);
            self.devices = model
                .elements
                .values()
                .filter_map(|e| match e {
                    Element::ElectricalTerminal(port) => model.elements.id(port.device),
                    _ => None,
                })
                .collect();
            self.axes = model.elements.iter().filter_map(|(&id, e)| matches!(e, Element::Grid(_)).then_some(id)).collect();
        }
        // Selection and hover must remain visible in both renderers.
        let selected: std::collections::BTreeSet<_> = tints.iter().map(|t| t.0).collect();
        tints.extend(self.colors.iter().copied().filter(|(id, _)| !selected.contains(id)));
    }

    pub(crate) fn axes(&self, p: &Painter, model: &Model, look: &Look, cam: &Camera, z: f64, covered: impl Fn(Pos2) -> bool) {
        let rect = p.clip_rect();
        let ppp = p.ctx().pixels_per_point();
        let ink = if crate::style::canvas_dark() { Color32::LIGHT_GRAY } else { Color32::from_gray(94) };
        let paper = if crate::style::canvas_dark() { crate::style::pal().surface } else { Color32::WHITE };
        for &id in &self.axes {
            let Some(Element::Grid(axis)) = model.elements.get(id) else { continue };
            if !look.shows(id) {
                continue;
            }
            let points = [axis.start, axis.end].map(|q| [q.0, q.1, z]);
            let Some(ends) = cam.in_front(points[0], points[1]) else { continue };
            let [a, b] = ends.map(|q| {
                let (x, y, _) = cam.project(q);
                rect.min + vec2(x as f32, y as f32) / ppp
            });
            let length = a.distance(b);
            if !length.is_finite() || length < 26. {
                continue;
            }
            let dir = (b - a) / length;
            // Bound work even if zoom places the endpoints kilometres outside the viewport.
            let mid = (rect.center() - a).dot(dir);
            let reach = rect.size().length() * 0.5;
            let mut d = ((mid - reach) / 16.).floor().max(0.) * 16.;
            let end = length.min(mid + reach);
            if !rect.intersects(egui::Rect::from_two_pos(a, b).expand(26.)) {
                continue;
            }
            for _ in 0..1024 {
                if d >= end {
                    break;
                }
                let from = a + dir * d;
                let to = a + dir * (d + 11.).min(length);
                if rect.contains(from.lerp(to, 0.5)) && !covered(from.lerp(to, 0.5)) {
                    p.line_segment([from, to], Stroke::new(0.85, ink));
                }
                d += 16.;
            }
            let radius = (axis.name.chars().count() as f32 * 3.6 + 4.).max(11.);
            for (q, out) in [(a, -dir), (b, dir)] {
                let c = q + out * radius;
                if rect.shrink(radius).contains(c) && !covered(c) {
                    p.circle(c, radius, paper, Stroke::new(1., ink));
                    p.text(c, Align2::CENTER_CENTER, &axis.name, FontId::proportional(12.), ink);
                }
            }
        }
    }
}

fn visible(cam: &Camera, id: Id, q: P3, hit: Option<Surface>) -> bool {
    let z = cam.project(q).2;
    hit.is_none_or(|h| h.id == id || cam.project(h.at).2 <= z + cam.slack(0.5, z))
}

/// Keep subpixel cables continuous in the axonometric overview. The regular
/// depth-tested solids take over at detail scale and in cropped/camera views.
impl Space {
    pub(crate) fn ink(
        &self,
        p: &Painter,
        model: &Model,
        look: &Look,
        cam: &Camera,
        tints: &[(Id, Rgb)],
        surface: impl Fn(Pos2) -> Option<Surface>,
    ) {
        let rect = p.clip_rect();
        let ppp = p.ctx().pixels_per_point();
        let screen = |q| {
            let (x, y, _) = cam.project(q);
            rect.min + vec2(x as f32, y as f32) / ppp
        };
        let scale = cam.scale / f64::from(ppp);
        // Bound the extra picking cost on large projects. Native tints remain on all geometry.
        let mut budget = 12000usize;
        for &(id, Rgb(r, g, b)) in tints {
            if budget == 0 {
                break;
            }
            if !look.shows(id) || self.colors.binary_search_by_key(&id, |pair| pair.0).is_err() {
                continue;
            }
            let Some(e) = model.elements.get(id) else { continue };
            let color = Color32::from_rgb(r, g, b);
            if !matches!(e, Element::Wire(_) | Element::Cable(_)) {
                continue;
            }
            let Some(run) = model.run_geom(e) else { continue };
            if run.width * scale > 2.5 {
                continue;
            }
            let (a, b) = (screen(run.a), screen(run.b));
            let length = a.distance(b);
            if length < 0.5 || !length.is_finite() || !rect.intersects(egui::Rect::from_two_pos(a, b)) {
                continue;
            }
            let mid = (rect.center() - a).dot((b - a) / length);
            let reach = rect.size().length() * 0.5;
            let start = ((mid - reach) / length).max(0.);
            let end = ((mid + reach) / length).min(1.);
            if start >= end {
                continue;
            }
            let n = (((end - start) * length / 4.).ceil() as usize).max(1);
            if n > budget {
                continue;
            }
            budget -= n;
            let mut from = None;
            for k in 0..n {
                let t = start + (end - start) * k as f32 / n as f32;
                let u = start + (end - start) * (k + 1) as f32 / n as f32;
                let v = (t + u) * 0.5;
                let q = std::array::from_fn(|j| run.a[j] + f64::from(v) * (run.b[j] - run.a[j]));
                let at = a.lerp(b, v);
                let show = rect.contains(at) && visible(cam, id, q, surface(at));
                if show && from.is_none() {
                    from = Some(a.lerp(b, t));
                }
                if (!show || k + 1 == n)
                    && let Some(first) = from.take()
                {
                    p.line_segment([first, a.lerp(b, if show { u } else { t })], Stroke::new(2., color));
                }
            }
        }
    }
}

/// A depth-tested lattice in project coordinates. Scale the two basis vectors to
/// encode unequal X/Y pitches in the renderer's single-step plane primitive.
pub(crate) fn ground(g: BackgroundGrid, cam: &Camera, z: f64) -> Option<PlaneMark> {
    let slope = cam.elevation.to_radians().sin().abs();
    if !g.visible || !g.valid() || slope < 0.04 || cam.scale <= 0. {
        return None;
    }
    let (sin, cos) = g.rotation.to_radians().sin_cos();
    let min_step = 14. / (cam.scale * slope);
    let [x, y] = g.spacing.map(|v| v * (min_step / v).ceil().max(1.));
    let step = x.min(y);
    let radius = cam.target[0].abs()
        + cam.target[1].abs()
        + ((cam.target[2] - z).abs() + f64::from(cam.width.max(cam.height)) * 2. / cam.scale) / slope;
    let [r, g, b] = if g.main.enabled {
        g.main.color
    } else if crate::style::canvas_dark() {
        [60, 66, 72]
    } else {
        [234, 236, 238]
    };
    Some(PlaneMark {
        origin: [0., 0., z],
        axes: ([cos * step / x, sin * step / x, 0.], [-sin * step / y, cos * step / y, 0.]),
        lo: (-radius, -radius),
        hi: (radius, radius),
        step,
        fill: [0; 4],
        grid: [r, g, b, 255],
        edge: [0; 4],
        edge_width: 0.,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_foreground_wall_masks_the_cable_but_its_own_surface_does_not() {
        let cam = Camera { width: 800, height: 600, target: [0.; 3], scale: 0.1, azimuth: 0., elevation: 45., lens: None };
        let mut hit = Surface { id: 10, at: [0., 0., 2000.], normal: [0., 0., 1.] };
        assert!(!visible(&cam, 11, [0.; 3], Some(hit)));
        assert!(visible(&cam, 10, [0.; 3], Some(hit)));
        hit.at[2] = -2000.;
        assert!(visible(&cam, 11, [0.; 3], Some(hit)));
    }

    #[test]
    fn detector_retains_its_system_tint_without_a_marker() {
        let mut session = bimcraft_core::engine::Session::new();
        let r = session.script(r#"component {"family":"Smoke Detector","at":[500,600]}"#).unwrap();
        let id = r[0]["id"].as_u64().unwrap();
        let mut space = Space::default();
        space.refresh(&session.model, &mut Vec::new());
        assert!(space.colors.iter().any(|(owner, _)| *owner == id));
    }

    #[test]
    fn grid_tracks_project_origin_rotation_and_visibility() {
        let cam = Camera { width: 800, height: 600, target: [4000., 2000., 1600.], scale: 0.1, azimuth: 45., elevation: 45., lens: None };
        let mut g = BackgroundGrid { rotation: 90., ..Default::default() };
        let mark = ground(g, &cam, 3000.).unwrap();
        assert_eq!(mark.origin, [0., 0., 3000.]);
        assert!(mark.axes.0[0].abs() < 1e-8 && mark.axes.0[1] > 0.99);
        assert!(ground(g, &Camera { scale: 0.0001, ..cam }, 3000.).unwrap().step > mark.step);
        g.visible = false;
        assert!(ground(g, &cam, 3000.).is_none());
    }
}
