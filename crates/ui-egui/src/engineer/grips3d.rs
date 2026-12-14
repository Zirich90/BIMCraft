//! Focus reuses the orbit handle lifecycle. Try the exact edit on a detached snapshot.
use super::{Element, Model, t};
use bimcraft_core::{
    engine::Session,
    geom::P2,
    handles::Handle,
    low_voltage::{carrier_clashes, passages},
    model::{Id, TOL},
    view3d::{P3, SurfaceHit, add, dot, mul, sub},
};
use bimcraft_i18n::msg;
use egui::{Align2, Color32, Painter, Pos2, Stroke, vec2};
use serde_json::{Value, json};
use std::sync::{Arc, Weak};

type Edit = (&'static str, Value);

pub(crate) fn grips(m: &Model, id: Id) -> Vec<(Handle, P3)> {
    let Some(e @ (Element::Wire(r) | Element::CableCarrier(r))) = m.elements.get(id) else { return vec![] };
    if r.carrier.is_some() || r.feeder.is_some() || m.is_pinned(id) {
        return vec![];
    }
    let Some(g) = m.run_geom(e) else { return vec![] };
    let mid = mul(add(g.a, g.b), 0.5);
    vec![(Handle::Start, g.a), (Handle::End, g.b), (Handle::Place, mid), (Handle::Top, mid)]
}

pub(crate) fn axis(m: &Model, id: Id, point: P3) -> Option<P3> {
    let e @ Element::CableCarrier(_) = m.elements.get(id)? else { return None };
    let g = m.run_geom(e)?;
    let v = sub(g.b, g.a);
    let len = dot(v, v);
    if len <= TOL * TOL {
        return None;
    }
    let t = (dot(sub(point, g.a), v) / len).clamp(0., 1.);
    Some(add(g.a, mul(v, t)))
}

// Snap the outside of the section to a face. The centre line itself lands on another tray's axis.
pub(crate) fn snap(m: &Model, id: Id, h: Handle, q: P3, hit: &SurfaceHit) -> Option<(P2, f64, &'static str)> {
    if id == hit.host {
        return None;
    }
    let g = m.run_geom(m.elements.get(id)?)?;
    let (v, label) = match m.elements.get(hit.host)? {
        Element::CableCarrier(_) => (axis(m, hit.host, hit.point)?, msg!("Carrier axis")),
        Element::Wall(_) | Element::Floor(_) => {
            let (_, x, y) = g.frame();
            let normal = hit.normal;
            let radius = if g.round { g.width / 2. } else { (dot(normal, x).abs() * g.width + dot(normal, y).abs() * g.depth) / 2. };
            let shift = dot(sub(hit.point, q), normal) + radius;
            let mut v = q;
            if h.vertical() {
                if normal[2].abs() < 0.01 {
                    return None;
                }
                v[2] += shift / normal[2];
            } else if normal[2].abs() > 0.99 {
                v[2] += shift / normal[2];
            } else {
                let n = [normal[0], normal[1], 0.];
                v = add(v, mul(n, shift / dot(n, n)));
            }
            (v, if matches!(m.elements.get(hit.host), Some(Element::Wall(_))) { msg!("Wall face") } else { msg!("Slab face") })
        }
        _ => return None,
    };
    Some((if h.vertical() { P2(q[0], q[1]) } else { P2(v[0], v[1]) }, v[2], label))
}

pub(crate) fn edit(m: &Model, id: Id, h: Handle, q: P3, to: P2, z: f64) -> Option<Edit> {
    let (Element::Wire(r) | Element::CableCarrier(r)) = m.elements.get(id)? else { return None };
    if m.is_pinned(id) || r.feeder.is_some() || r.carrier.is_some() {
        return None;
    }
    let by = to - P2(q[0], q[1]);
    let dz = z - q[2];
    if by.length() <= TOL && dz.abs() <= TOL {
        return None;
    }
    if matches!(h, Handle::Place | Handle::Top) {
        return Some(("move", json!({"ids":[id],"by":[by.0,by.1],"dz":dz})));
    }
    let start = h == Handle::Start;
    let at = if start { r.start } else { r.end } + by;
    let mut p = json!({"id":id});
    p[if start { "start" } else { "end" }] = json!([at.0, at.1]);
    if dz.abs() > TOL {
        let end = r.end_offset.unwrap_or(r.offset);
        p["offset"] = json!(if start { r.offset + dz } else { r.offset });
        p["end_offset"] = json!(if start { end } else { end + dz });
    }
    Some(("modify", p))
}

#[derive(Default)]
pub(crate) struct Draft {
    pub(crate) lines: Vec<[P3; 2]>,
    pub(crate) openings: Vec<(P3, Id)>,
    clashes: Vec<carrier_clashes::Hit>,
    carried: usize,
}

pub(crate) fn review(m: &Arc<Model>, id: Id, op: &Edit) -> Result<Draft, String> {
    let mut trial = Session::new();
    trial.model = m.clone();
    trial.execute(op.0, &op.1)?;
    let after = &trial.model;
    let mut draft = Draft::default();
    let mut ids = vec![];
    for (&k, e) in after.elements.iter() {
        let (Element::Wire(r) | Element::CableCarrier(r)) = e else { continue };
        if k != id && m.elements.get(k) == Some(e) {
            continue;
        }
        if let Some(g) = after.run_geom(e) {
            draft.lines.push([g.a, g.b]);
            if r.carrier.is_none() {
                ids.push(k);
            } else {
                draft.carried += 1;
            }
        }
    }
    let mut hits = carrier_clashes::check_runs(after, &ids)?;
    for k in ids {
        for c in passages::crossings(after, k) {
            hits.retain(|hit| hit.carrier != k || hit.obstacle != c.host || !matches!(hit.kind, "wire" | "carrier"));
            draft.openings.push((c.at, c.host));
        }
    }
    draft.clashes = hits;
    Ok(draft)
}

type ReviewJob = (Arc<Model>, Id, Edit);
type Answer = Arc<Result<Draft, String>>;
#[derive(Clone)]
struct Cache {
    model: Weak<Model>,
    id: Id,
    op: Edit,
    worker: Arc<crate::view_worker::Latest<ReviewJob, Answer>>,
    result: Option<Answer>,
}

pub(crate) fn pending(ctx: &egui::Context, m: &Arc<Model>, id: Id, op: &Edit) -> Option<Answer> {
    let key = egui::Id::new("focus-spatial-drag");
    let weak = Arc::downgrade(m);
    let old = ctx.data(|d| d.get_temp::<Cache>(key));
    let mut cache = match old {
        Some(c) if c.id == id && c.op == *op && c.model.ptr_eq(&weak) => c,
        previous => {
            let worker = previous.map(|c| c.worker).unwrap_or_else(|| {
                Arc::new(crate::view_worker::Latest::new(
                    |(model, k, cmd): ReviewJob, cancel| (!cancel.cancelled()).then(|| Arc::new(review(&model, k, &cmd))),
                    || {},
                ))
            });
            worker.request((m.clone(), id, op.clone()));
            Cache { model: weak, id, op: op.clone(), worker, result: None }
        }
    };
    if cache.result.is_none() {
        cache.result = match cache.worker.start() {
            Err(e) => Some(Arc::new(Err(e))),
            Ok(()) => cache.worker.take().or_else(|| cache.worker.take_error().map(|e| Arc::new(Err(e)))),
        };
    }
    let answer = cache.result.clone();
    ctx.data_mut(|d| d.insert_temp(key, cache));
    answer
}

// The pointer gets an immediate axis; only the checked snapshot can supply collision counts.
pub(crate) fn outline(m: &Model, id: Id, op: &Edit) -> Option<[P3; 2]> {
    let g = m.run_geom(m.elements.get(id)?)?;
    let r = m.run_of(id)?;
    let p = &op.1;
    if op.0 == "move" {
        let delta = [p["by"][0].as_f64()?, p["by"][1].as_f64()?, p["dz"].as_f64()?];
        return Some([add(g.a, delta), add(g.b, delta)]);
    }
    let mut line = [g.a, g.b];
    for (i, (field, pt, z)) in [("start", r.start, r.offset), ("end", r.end, r.end_offset.unwrap_or(r.offset))].into_iter().enumerate() {
        if let Some(v) = p.get(field) {
            line[i][0] += v[0].as_f64()? - pt.0;
            line[i][1] += v[1].as_f64()? - pt.1;
            line[i][2] += p[if i == 0 { "offset" } else { "end_offset" }].as_f64().unwrap_or(z) - z;
        }
    }
    Some(line)
}

pub(crate) fn preview(
    p: &Painter,
    m: &Arc<Model>,
    id: Id,
    op: Edit,
    (at, z): (Pos2, f64),
    screen: impl Fn(P3) -> Pos2,
    label: Option<&str>,
) {
    let Some(result) = pending(p.ctx(), m, id, &op) else {
        if let Some(line) = outline(m, id, &op) {
            let pts = line.map(&screen);
            if pts.iter().all(|v| v.is_finite()) {
                p.line_segment(pts, Stroke::new(2., crate::style::pal().accent));
            }
        }
        crate::canvas::tag(
            p,
            at + vec2(14., 14.),
            Align2::LEFT_TOP,
            format!("Z {} · {}", m.units.with_unit(z), t(msg!("Checking intersections…"))),
        );
        p.ctx().request_repaint_after(std::time::Duration::from_millis(16));
        return;
    };
    let text = match result.as_ref() {
        Err(err) => err.clone(),
        Ok(d) => {
            d.paint(p, screen);
            let mut summary = format!(
                "{}Z  {}{}\n{} {}  ·  {} {}",
                label.map(|l| format!("{}  ·  ", t(l))).unwrap_or_default(),
                m.units.with_unit(z),
                if d.carried == 0 { String::new() } else { format!("  ·  {} {}", t(msg!("Cables")), d.carried) },
                t(msg!("Penetrations")),
                d.openings.len(),
                t(msg!("Clashes")),
                d.clashes.len()
            );
            for note in d.notes(m).take(3) {
                summary.push('\n');
                summary.push_str(&note);
            }
            if d.openings.len() + d.clashes.len() > 3 {
                summary.push_str(" …");
            }
            summary
        }
    };
    let anchor = if at.x + 275. > p.clip_rect().right() { Align2::RIGHT_TOP } else { Align2::LEFT_TOP };
    let dx = if anchor == Align2::RIGHT_TOP { -16. } else { 16. };
    crate::canvas::tag(p, at + vec2(dx, 16.), anchor, text);
}

impl Draft {
    fn paint(&self, p: &Painter, screen: impl Fn(P3) -> Pos2) {
        for line in &self.lines {
            let pts = line.map(&screen);
            if pts.iter().all(|q| q.is_finite()) {
                p.line_segment(pts, Stroke::new(3., crate::style::pal().accent));
            }
        }
        for (at, color) in self.openings.iter().map(|o| (o.0, Color32::GOLD)).chain(self.clashes.iter().map(|c| (c.at, Color32::LIGHT_RED)))
        {
            let q = screen(at);
            if q.is_finite() {
                p.circle_stroke(q, 8., Stroke::new(3., color));
            }
        }
    }

    pub(crate) fn notes<'a>(&'a self, m: &'a Model) -> impl Iterator<Item = String> + 'a {
        self.openings
            .iter()
            .map(|&(at, id)| (at, id, msg!("Penetration")))
            .chain(self.clashes.iter().map(|hit| {
                let kind = match hit.kind {
                    "wire" => msg!("Wire"),
                    "support" => msg!("Support"),
                    "anchor" => msg!("Anchor"),
                    "bend" => msg!("Elbow"),
                    "tee" => msg!("Tee"),
                    "reducer" => msg!("Reducer"),
                    _ => msg!("Cable Carrier"),
                };
                (hit.at, hit.obstacle, kind)
            }))
            .map(|(at, id, kind)| {
                let host = m.elements.get(id).map(|e| crate::lang::category(e.category(), false)).unwrap_or_default();
                format!("{} · {host} №{id} · Z {}", t(kind), m.units.with_unit(at[2]))
            })
    }
}

fn movable(m: &Model, selection: &[Id]) -> Option<Vec<Id>> {
    let mut ids = Vec::new();
    for &id in selection {
        let (Element::Wire(r) | Element::CableCarrier(r)) = m.elements.get(id)? else { return None };
        if r.feeder.is_some() || m.is_pinned(id) {
            return None;
        }
        if let Some(host) = r.carrier {
            if !selection.contains(&m.elements.id(host)?) {
                return None;
            }
        } else {
            ids.push(id)
        }
    }
    (!ids.is_empty()).then_some(ids)
}

pub(crate) fn elevation_edit(m: &Model, selection: &[Id], value: &str) -> Option<Edit> {
    let ids = movable(m, selection)?;
    let v = m.units.parse(value)?;
    let dz = if let [id] = selection { v - m.run_geom(m.elements.get(*id)?)?.a[2] } else { v };
    (dz.is_finite() && dz.abs() > TOL).then(|| ("move", json!({"ids":ids,"by":[0,0],"dz":dz})))
}

#[derive(Clone)]
struct Elevation {
    model: Weak<Model>,
    selection: Vec<Id>,
    value: String,
    preview: Option<Arc<Result<Draft, String>>>,
}

fn slot() -> egui::Id {
    egui::Id::new("focus-elevation")
}

fn current(ctx: &egui::Context, m: &Arc<Model>, selection: &[Id]) -> Option<Elevation> {
    ctx.data(|d| d.get_temp::<Elevation>(slot())).filter(|s| s.selection == selection && s.model.ptr_eq(&Arc::downgrade(m)))
}

impl super::BimApp {
    pub(super) fn elevation_panel(&mut self, ui: &mut egui::Ui) {
        let m = &self.session.model;
        let selected = &self.selection;
        let Some(&id) = selected.first() else { return };
        if self.sheet != crate::Sheet::View3D || movable(m, selected).is_none() {
            return;
        }
        let mut state = current(ui.ctx(), m, selected).unwrap_or_else(|| Elevation {
            model: Arc::downgrade(m),
            selection: selected.clone(),
            value: String::new(),
            preview: None,
        });
        let label = if selected.len() == 1 { msg!("Start axis elevation") } else { msg!("Shift selection vertically") };
        ui.horizontal_wrapped(|ui| {
            let caption = ui.label(t(label));
            if ui
                .add(egui::TextEdit::singleline(&mut state.value).desired_width(80.).hint_text(if selected.len() == 1 {
                    "Z"
                } else {
                    "ΔZ"
                }))
                .labelled_by(caption.id)
                .changed()
            {
                state.preview = None;
            }
        });
        let op = elevation_edit(m, selected, &state.value);
        if !state.value.trim().is_empty() && op.is_none() {
            ui.weak(t(msg!("Enter a valid height change.")));
        }
        let mut apply = false;
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(op.is_some(), egui::Button::new(t(msg!("Preview height")))).clicked()
                && let Some(op) = &op
            {
                state.preview = Some(Arc::new(review(m, id, op)));
            }
            if state.preview.as_ref().is_some_and(|r| r.is_ok()) {
                apply = ui.button(t(msg!("Apply height"))).clicked();
            }
            if state.preview.is_some() && ui.button(t(msg!("Cancel"))).clicked() {
                state.preview = None;
                state.value.clear();
            }
        });
        if let Some(result) = &state.preview {
            match result.as_ref() {
                Err(e) => {
                    ui.colored_label(ui.visuals().warn_fg_color, e);
                }
                Ok(d) => {
                    ui.label(format!("{} {} · {} {}", t(msg!("Penetrations")), d.openings.len(), t(msg!("Clashes")), d.clashes.len()));
                    for note in d.notes(m) {
                        ui.label(note);
                    }
                }
            }
        }
        if apply && let Some((cmd, args)) = op {
            self.run(cmd, args);
            ui.data_mut(|d| d.remove::<Elevation>(slot()));
        } else {
            ui.data_mut(|d| d.insert_temp(slot(), state));
        }
        ui.separator();
    }
}

pub(crate) fn elevation_overlay(p: &Painter, m: &Arc<Model>, selection: &[Id], screen: impl Fn(P3) -> Pos2) {
    if let Some(state) = current(p.ctx(), m, selection)
        && let Some(result) = state.preview
        && let Ok(d) = result.as_ref()
    {
        d.paint(p, screen);
    }
}
