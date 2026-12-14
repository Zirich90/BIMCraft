//! Direct plan editing. All commits go through the same move, split and connection commands.
use super::{BimApp, Element, Tool, t};
use crate::{
    canvas::{PICK, tag},
    settings::Interface,
    style::pal,
};
use bimcraft_core::{
    geom::P2,
    model::{Id, Model, TOL},
    render::Drawing,
};
use bimcraft_i18n::msg;
use egui::{Align2, Painter, Pos2, Stroke, Ui, vec2};

impl BimApp {
    pub(crate) fn focus_segment(&self) -> Option<Id> {
        if self.interface != Interface::Engineer || self.tool != Tool::Modify || self.plan_level().is_none() || self.sketch.is_some() {
            return None;
        }
        let &[id] = self.selection.as_slice() else { return None };
        let m = &self.session.model;
        let (Element::Wire(w) | Element::CableCarrier(w)) = m.elements.get(id)? else { return None };
        (w.feeder.is_none() && w.start.dist(w.end) > TOL && !m.is_pinned(id)).then_some(id)
    }

    pub(super) fn route_edit_buttons(&mut self, ui: &mut Ui) {
        let Some(id) = self.focus_segment() else { return };
        let m = &self.session.model;
        let Some(w) = m.run_of(id) else { return };
        if w.carrier.is_some() {
            ui.weak(t(msg!("Move the carrier to move this cable.")));
            return;
        }
        let mid = (w.start + w.end) * 0.5;
        let wire = matches!(m.elements.get(id), Some(Element::Wire(_)));
        if wire
            && crate::style::dark_focus()
            && crate::lang::get() == crate::lang::Lang::Russian
            && self.canvas.drawing.shown_drawing().is_some_and(|d| !d.owners.contains(&Some(id)))
        {
            ui.weak("На этом плане кабель не виден");
        } else {
            ui.weak(t(msg!("Drag the centre to move, or a square to adjust an end.")));
            if w.mount.is_none() && wire {
                ui.weak(t(msg!("Drop an end on a device to choose a terminal.")));
            }
        }
        if ui.button(t(msg!("Add bend"))).clicked() {
            self.tool = Tool::SplitRoute(id, mid);
        }
        ui.separator();
    }

    pub(crate) fn route_handle(&self) -> Option<(Id, Pos2)> {
        let id = self.focus_segment()?;
        let r = self.session.model.run_of(id)?;
        let (a, b) = (self.screen(r.start), self.screen(r.end));
        (r.carrier.is_none() && a.distance(b) > 36.).then_some((id, a.lerp(b, 0.5)))
    }

    pub(crate) fn route_device(&self, d: &Drawing, q: (f32, f32)) -> Option<Id> {
        let id = self.focus_segment()?;
        let m = &self.session.model;
        if !matches!(m.elements.get(id),Some(Element::Wire(w)) if w.carrier.is_none() && w.mount.is_none()) {
            return None;
        }
        if self.ortho.is_some() {
            return None;
        }
        let mut hits = d.pick_all(q, PICK);
        super::pick::prefer_devices(m, &mut hits);
        hits.into_iter().find(|&id|matches!(m.elements.get(id),Some(Element::Component(c)) if c.is_placed() && !c.automatic_junction &&
            ( !c.systems.is_empty() || super::symbols::starter(m,&c.family).is_some() || m.elements.values().any(|e|matches!(e,Element::ElectricalTerminal(t) if t.device==m.guid(id))) )))
    }

    pub(crate) fn route_move_preview(&self, p: &Painter, m: &Model, by: P2, cursor: Pos2) {
        let Some(id) = self.focus_segment() else { return };
        let Some(w) = m.run_of(id) else { return };
        let preview = |id, a, b, width| {
            p.line_segment([self.screen(a), self.screen(b)], Stroke::new(width, pal().accent));
            for lead in m.plan_wire_leads(id, a, b) {
                p.line_segment(lead.map(|v| self.screen(v)), Stroke::new(1.5, pal().accent));
            }
        };
        preview(id, w.start + by, w.end + by, 2.5);
        tag(
            p,
            cursor + vec2(12., -14.),
            Align2::LEFT_BOTTOM,
            format!("{} · {}", t(msg!("Shift distance")), m.units.with_unit(by.length())),
        );
        let Some(route) = w.route.filter(|_| w.join) else { return };
        let Some(g) = m.elements.get(id).and_then(|e| m.run_geom(e)) else { return };
        for (other, e) in m.elements.iter() {
            let Element::Wire(r) = e else { continue };
            if *other == id || r.route != Some(route) || !r.join || r.feeder.is_some() {
                continue;
            }
            let Some(adj) = m.run_geom(e) else { continue };
            let joint = |a: [f64; 3]| {
                [g.a, g.b].iter().any(|&b| {
                    let diff = bimcraft_core::view3d::sub(a, b);
                    bimcraft_core::view3d::dot(diff, diff) <= TOL * TOL
                })
            };
            let (a, b) = (joint(adj.a), joint(adj.b));
            if a || b {
                preview(*other, if a { r.start + by } else { r.start }, if b { r.end + by } else { r.end }, 1.5);
            }
        }
    }
}
