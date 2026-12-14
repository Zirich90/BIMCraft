//! A terminal is an electrical identity. Only its wire end has a physical contact.
use super::{Geom, device_exit};
use crate::{
    geom::{P2, contains, ring_edges},
    model::{Component, DeviceSide, Element, Model, Run, TOL, WireConnection},
    view3d::{P3, add, dot, mul, ray_triangle, sub},
};

fn flip(c: &Component, mut p: P3) -> P3 {
    if c.mirrored {
        p[1] = -p[1];
    }
    p
}

impl Model {
    /// Plan projection of ordinary equipment leads while editing the main axis.
    /// A surface or a separate carrier has its own landing solver.
    pub fn plan_wire_leads(&self, id: crate::model::Id, start: P2, end: P2) -> Vec<[P2; 2]> {
        let Some(e @ Element::Wire(run)) = self.elements.get(id) else { return Vec::new() };
        if run.connections.is_empty() {
            return Vec::new();
        }
        let Some(ty) = self.run_type(e) else { return Vec::new() };
        let mut moved = run.clone();
        moved.start = start;
        moved.end = end;
        let g = Geom::untrimmed(self, &moved, ty);
        let (a, b) = (P2(g.a[0], g.a[1]), P2(g.b[0], g.b[1]));
        moved
            .connections
            .iter()
            .filter_map(|link| {
                if link.surface.is_some() || link.carrier.is_some() {
                    return None;
                }
                let Element::Component(device) = self.elements.get(link.device)? else { return None };
                let mut link = link.clone();
                if link.dynamic {
                    link.point = self.dynamic_contact(device, &link, g).ok()?;
                }
                let q = self.contact_world(device, &link);
                let origin = P2(q[0], q[1]);
                let target = link.landing.map_or_else(|| a + (b - a) * crate::geom::param_on_segment(origin, a, b), |p| P2(p[0], p[1]));
                (origin.dist(target) > TOL).then_some([origin, target])
            })
            .collect()
    }

    pub(crate) fn contact_world(&self, c: &Component, link: &WireConnection) -> P3 {
        if link.dynamic { self.component_placement(c).place(flip(c, link.point)) } else { self.fixed_wire_contact(c, link.point) }
    }

    fn dynamic_contact(&self, c: &Component, link: &WireConnection, g: Geom) -> Result<P3, String> {
        let placement = self.component_placement(c);
        let local = |p| placement.axes.map(|axis| dot(sub(p, placement.origin), axis));
        let [near, far] = if link.end == 0 { [local(g.a), local(g.b)] } else { [local(g.b), local(g.a)] };
        let pieces = self.component_local_pieces(c);
        if pieces.is_empty() {
            return Ok(link.point);
        }
        let mut best = None;
        let mut distance = f64::INFINITY;
        let mut candidate = |p: P3| {
            let delta = sub(near, p);
            let d = dot(delta, delta);
            if d < distance {
                distance = d;
                best = Some(p);
            }
        };
        let direction = sub(near, far);
        // The editable endpoint can be inside one solid while the cable enters through another.
        let q = P2(near[0], near[1]);
        let reaches_body = c.connection_sides.is_empty()
            && pieces.iter().any(|piece| {
                (piece.bottom - TOL..=piece.top + TOL).contains(&near[2])
                    && !piece.holes.iter().any(|h| contains(h, q))
                    && (contains(&piece.outline, q)
                        || ring_edges(&piece.outline).any(|(a, b)| crate::geom::dist_to_segment(q, a, b) <= TOL))
            });
        let mut hit = None;
        for piece in &pieces {
            if piece.outline.is_empty() {
                continue;
            }
            let [z0, z1] = [piece.bottom, piece.top];
            if !c.connection_sides.is_empty() {
                let mut allowed = [false; 4];
                for side in &c.connection_sides {
                    allowed[match side {
                        DeviceSide::Bottom => 0,
                        DeviceSide::Top => 1,
                        DeviceSide::Right => 2,
                        DeviceSide::Left => 3,
                    }] = true;
                }
                let mut lo = [f64::INFINITY; 2];
                let mut hi = [f64::NEG_INFINITY; 2];
                for &P2(x, y) in &piece.outline {
                    lo[0] = lo[0].min(x);
                    hi[0] = hi[0].max(x);
                    lo[1] = lo[1].min(y);
                    hi[1] = hi[1].max(y);
                }
                if let Ok(exit) = device_exit::solve([[lo[0], z0], [hi[0], z1]], [near, far].map(|p| [p[0], p[2]]), allowed) {
                    let [x, z] = exit.contact;
                    candidate([x, if piece.round && exit.side >= 2 { lo[1].midpoint(hi[1]) } else { near[1].clamp(lo[1], hi[1]) }, z]);
                }
                continue;
            }
            if reaches_body {
                for &tri in &piece.tris {
                    if let Some((t, _)) = ray_triangle(tri, far, direction)
                        && (0.0..=1.0 + 1e-9).contains(&t)
                        && hit.is_none_or(|old| t < old)
                    {
                        hit = Some(t);
                    }
                }
            }
            if contains(&piece.outline, q) && !piece.holes.iter().any(|h| contains(h, q)) {
                for z in [z0, z1] {
                    candidate([q.0, q.1, z]);
                }
            }
            for (a, b) in ring_edges(&piece.outline) {
                let v = b - a;
                let t = ((q - a).dot(v) / v.dot(v).max(1e-12)).clamp(0., 1.);
                let p = a + v * t;
                candidate([p.0, p.1, near[2].clamp(z0, z1)]);
            }
        }
        let point =
            hit.map(|t| add(far, mul(direction, t))).or(best).ok_or("Кабель не подходит ни к одной разрешённой стороне прибора.")?;
        Ok(flip(c, point))
    }

    pub(super) fn resolve_dynamic(&mut self, id: crate::model::Id, parent: &mut Run) -> Result<(), String> {
        if !parent.connections.iter().any(|c| c.dynamic) {
            return Ok(());
        }
        let e = Element::Wire(parent.clone());
        let g = Geom::untrimmed(self, parent, self.run_type(&e).ok_or("missing cable type")?);
        for link in parent.connections.iter_mut().filter(|c| c.dynamic) {
            let Some(Element::Component(c)) = self.elements.get(link.device) else { return Err("missing device".into()) };
            link.point = self.dynamic_contact(c, link, g)?;
        }
        if let Some(Element::Wire(run)) = self.elements.get_mut(id) {
            run.connections.clone_from(&parent.connections);
        }
        Ok(())
    }

    // Preserve editable route vertices. Clip the physical segment only at a contact on its axis.
    pub(crate) fn trim_device_ends(&self, r: &Run, mut g: Geom) -> Geom {
        if !r.connections.iter().any(|c| c.dynamic) {
            return g;
        }
        let axis = sub(g.b, g.a);
        let len2 = dot(axis, axis);
        if len2 <= TOL * TOL {
            return g;
        }
        let mut span = [0., 1.];
        for link in r.connections.iter().filter(|c| c.dynamic) {
            let Some(Element::Component(c)) = self.elements.get(link.device) else { continue };
            let p = self.contact_world(c, link);
            let t = dot(sub(p, g.a), axis) / len2;
            let gap = sub(p, add(g.a, mul(axis, t)));
            if t >= span[0] && t <= span[1] && dot(gap, gap) <= TOL * TOL {
                let j = usize::from(link.end);
                if j < 2 && (span[1 - j] - t).abs() * len2.sqrt() > TOL {
                    span[j] = t;
                }
            }
        }
        [g.a, g.b] = span.map(|t| add(g.a, mul(axis, t)));
        g
    }
}
