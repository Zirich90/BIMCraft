use super::*;
use crate::{
    family::Mark,
    low_voltage,
    model::{Component, RoomArea},
};
use low_voltage::passages::Passage;
use std::collections::BTreeMap;

pub(super) fn device(m: &Model, c: &Component) -> bool {
    !c.systems.is_empty()
        || low_voltage::systems::component_ugo_color(m, c, None).is_some()
        || low_voltage::systems::System::ALL.into_iter().any(|system| low_voltage::equipment::families(system).contains(&c.family.as_str()))
}

pub(super) fn bounds(d: &Drawing, marks: &[Mark]) -> Option<(P2, P2)> {
    let mut bounds = None::<(P2, P2)>;
    let mut include = |point: P2| {
        let (lo, hi) = bounds.get_or_insert((point, point));
        *lo = P2(lo.0.min(point.0), lo.1.min(point.1));
        *hi = P2(hi.0.max(point.0), hi.1.max(point.1));
    };
    for mark in marks {
        match mark {
            Mark::Line(points) => points.iter().copied().for_each(&mut include),
            Mark::Dot { centre, radius } => {
                include(*centre - P2(*radius, *radius));
                include(*centre + P2(*radius, *radius));
            }
            Mark::Label { at, height, text, align } => {
                if let Some(layout) = d.typed_layout(text, *height as f32) {
                    let left = match align {
                        crate::family::Align::Left => at.0,
                        crate::family::Align::Center => at.0 - layout.width / 2.0,
                        crate::family::Align::Right => at.0 - layout.width,
                    };
                    include(P2(left, at.1 - height / 2.0));
                    include(P2(left + layout.width, at.1 + height / 2.0));
                } else {
                    crate::family::lettering(text, *at, *height, *align).into_iter().flatten().for_each(&mut include);
                }
            }
        }
    }
    bounds
}

#[derive(Clone, Copy)]
struct Area(P2, P2);
impl Area {
    fn corners(self) -> [P2; 4] {
        let Self(a, b) = self;
        [a, P2(b.0, a.1), b, P2(a.0, b.1)]
    }
    fn contains(self, p: P2) -> bool {
        (self.0.0..=self.1.0).contains(&p.0) && (self.0.1..=self.1.1).contains(&p.1)
    }
    fn overlaps(self, other: Self) -> bool {
        self.0.0 < other.1.0 && self.1.0 > other.0.0 && self.0.1 < other.1.1 && self.1.1 > other.0.1
    }
    fn cuts(self, ring: &[P2]) -> bool {
        let Self(lo, hi) = self;
        let corners = self.corners();
        geom::ring_edges(ring).any(|(a, b)| {
            if a.0.max(b.0) < lo.0 || a.0.min(b.0) > hi.0 || a.1.max(b.1) < lo.1 || a.1.min(b.1) > hi.1 {
                return false;
            }
            (lo.0..=hi.0).contains(&a.0) && (lo.1..=hi.1).contains(&a.1)
                || geom::ring_edges(&corners).any(|(p, q)| geom::crossing(p, q, a, b).is_some())
        })
    }
    fn clear(self, walls: &[&[P2]]) -> bool {
        walls.iter().all(|w| !self.cuts(w) && !geom::contains(w, self.0))
    }
    fn fits(self, r: &geom::Region) -> bool {
        self.corners().iter().all(|&p| r.contains(p)) && !self.cuts(&r.outer) && !r.holes.iter().any(|h| self.cuts(h))
    }
}

#[derive(Default)]
pub(super) struct Layout<'a> {
    pub(super) walls: Vec<&'a [P2]>,
    pub(super) crop: Option<[P2; 2]>,
    used: Vec<Area>,
    lines: Vec<(P2, P2)>,
    conflicts: Vec<Area>,
}

impl Layout<'_> {
    fn pin(&mut self, area: Area) {
        if self.used.iter().any(|a| area.overlaps(*a)) {
            self.conflicts.push(area);
        }
        self.used.push(area);
    }

    // Keep warnings above paper masks, even when the crop is smaller than the symbol.
    pub(super) fn draw_conflicts(&self, d: &mut Drawing) {
        for &Area(mut lo, mut hi) in &self.conflicts {
            if let Some([a, b]) = self.crop {
                lo = P2(lo.0.max(a.0), lo.1.max(a.1));
                hi = P2(hi.0.min(b.0), hi.1.min(b.1));
                if lo.0 >= hi.0 || lo.1 >= hi.1 {
                    continue;
                }
            }
            d.line(&Area(lo, hi).corners(), Pen::CUT, Rgb(210, 45, 20), true);
            note_once(d, "No clear space for a plan symbol or label.".into());
        }
    }

    // Measure fixed annotations with the same visibility, lettering and scale as the final pass.
    pub(super) fn reserve<'a>(
        &mut self,
        d: &Drawing,
        labels: &[[f32; 4]],
        passages: &[&Passage],
        elements: impl Iterator<Item = &'a Element>,
        fixed: impl Fn(&mut Drawing, &Element),
    ) {
        let mut scratch = Drawing::new(d.view);
        scratch.k = d.k;
        scratch.text_override = d.text_override.clone();
        scratch.detail = d.detail;
        let area = |[l, t, r, b]: [f32; 4]| {
            let corners = [(l, t), (r, t), (r, b), (l, b)].map(|p| d.view.mm(p));
            super::bounds(&corners).map(|(lo, hi)| Area(lo, hi))
        };
        self.used.extend(labels.iter().copied().filter_map(area));
        for e in elements {
            let start = scratch.prims.len();
            fixed(&mut scratch, e);
            let prims = &scratch.prims[start..];
            if prims.is_empty() {
                continue;
            }
            // A long leader only occupies its stroke, not the whole rectangle to its host.
            for (prim, part) in prims.iter().zip(&scratch.parts[start..]) {
                if *part != Part::Text
                    && let Prim::Line { pts, .. } = prim
                {
                    self.lines.extend(pts.windows(2).map(|p| (d.view.mm(p[0]), d.view.mm(p[1]))));
                }
            }
            if matches!(e, Element::DetailLine(_)) {
                continue;
            }
            let body = match e {
                Element::Tag(t) if t.leader => &prims[1..],
                Element::Text(n) if n.leader.is_some() => &prims[..scratch.parts[start..].partition_point(|p| *p == Part::Text)],
                _ => prims,
            };
            if let Some(bounds) = text_bounds(body).and_then(area) {
                self.pin(bounds);
            }
        }
        let half = P2(2.5, 2.5) * (f64::from(d.k) * sheet::DENSITY / d.view.scale);
        for p in passages {
            let at = P2(p.at[0], p.at[1]);
            self.pin(Area(at - half, at + half));
        }
    }

    fn free(&self, area: Area) -> bool {
        !self.used.iter().any(|b| area.overlaps(*b))
            && self.crop.is_none_or(|[min, max]| area.0.0 >= min.0 && area.0.1 >= min.1 && area.1.0 <= max.0 && area.1.1 <= max.1)
            && area.clear(&self.walls)
    }

    // Work in model millimetres, but size clearances on paper. The mask and its strokes move together.
    fn place(&self, area: Area, room: Option<&geom::Region>, n: f64, origin: P2, device: bool) -> Option<P2> {
        let Area(lo, hi) = area;
        let zero = P2(0., 0.);
        let free = |delta: P2| {
            let a = Area(lo + delta, hi + delta);
            let centre = (a.0 + a.1) * 0.5;
            self.free(a)
                && !self.used.iter().any(|b| !b.contains(origin) && clip(origin, centre, b.0, b.1).is_some())
                && !self.lines.iter().any(|&(p, q)| {
                    // A connection may end under its own mask. A through line must stay clear.
                    clip(p, q, a.0, a.1).is_some() && !(device && delta == zero && [p, q].iter().any(|&v| v.dist(origin) < TOL))
                })
        };
        let inside = |delta| room.is_none_or(|r| Area(lo + delta, hi + delta).fits(r));
        if free(zero) && inside(zero) {
            return Some(zero);
        }
        let mut xs = vec![0.];
        let mut ys = vec![0.];
        let margin = n * 0.1;
        let reach = (hi - lo).length() * 3. + n * 5.;
        for &Area(a, b) in &self.used {
            if Area(lo - P2(reach, reach), hi + P2(reach, reach)).overlaps(Area(a, b)) {
                xs.extend([a.0 - hi.0 - margin, b.0 - lo.0 + margin]);
                ys.extend([a.1 - hi.1 - margin, b.1 - lo.1 + margin]);
            }
        }
        for &p in room.into_iter().flat_map(|r| r.outer.iter()).chain(self.walls.iter().flat_map(|w| w.iter())) {
            if (p.0 - lo.0).abs() < reach {
                xs.extend([p.0 - hi.0 - margin, p.0 - lo.0 + margin]);
            }
            if (p.1 - lo.1).abs() < reach {
                ys.extend([p.1 - hi.1 - margin, p.1 - lo.1 + margin]);
            }
        }
        for axis in [&mut xs, &mut ys] {
            axis.sort_by(|a, b| a.abs().total_cmp(&b.abs()).then(a.total_cmp(b)));
            axis.dedup();
            axis.truncate(32);
        }
        let mut candidates: Vec<_> = xs.iter().flat_map(|&x| ys.iter().map(move |&y| P2(x, y))).collect();
        for i in 1..=32 {
            let radius = if i <= 12 { n * 0.5 * f64::from(i) } else { reach * f64::from(i - 12) / 10. };
            for j in 0..16 {
                let (y, x) = (f64::from(j) * std::f64::consts::PI / 8.).sin_cos();
                candidates.push(P2(x, y) * radius);
            }
        }
        candidates.sort_by(|a, b| a.length().total_cmp(&b.length()));
        let mut fallback = None;
        for delta in candidates {
            if free(delta) {
                if inside(delta) {
                    return Some(delta);
                }
                fallback.get_or_insert(delta);
            }
        }
        fallback
    }

    pub(super) fn label(&mut self, d: &mut Drawing, p: &Passage, half: f32, rooms: &crate::rooms::Rooms<'_>, level: Guid) -> (f32, f32) {
        let at = P2(p.at[0], p.at[1]);
        let (x, y) = d.view.px(at);
        let k = d.k * sheet::DENSITY as f32;
        let n = f64::from(k) / d.view.scale;
        let right = 4. * k + half;
        let centre = d.view.mm((x + right, y));
        let pad = half + 0.6 * k;
        let height = 2. * k;
        let corners = [(-pad, -height), (-pad, height), (pad, -height), (pad, height)].map(|(dx, dy)| d.view.mm((x + right + dx, y + dy)));
        let Some((lo, hi)) = super::bounds(&corners) else { return (x + right, y) };
        // A wall penetration sits in the wall. Prefer the room on the label side.
        let room = rooms
            .region_at_point(level, at, RoomArea::Finish)
            .or_else(|| rooms.region_at_point(level, at + (centre - at).unit() * (3. * n), RoomArea::Finish));
        let shift = self.place(Area(lo, hi), room.as_ref(), n, at, false);
        let delta = shift.unwrap_or_default();
        let area = Area(lo + delta, hi + delta);
        self.used.push(area);
        let head = centre + delta;
        if shift.is_none() {
            let radius = P2(3., 3.) * n;
            self.conflicts.push(Area(at - radius, at + radius));
        } else if delta.length() > 3. * n
            && let Some((end, _)) = clip(at, head, area.0, area.1)
        {
            let start = at + (head - at).unit() * (2.5 * n);
            d.line(&[start, end], Pen::PROJECTION, FAINT, false);
            self.lines.push((start, end));
        }
        d.view.px(head)
    }

    pub(super) fn draw(
        &mut self,
        d: &mut Drawing,
        m: &Model,
        rooms: &crate::rooms::Rooms<'_>,
        symbols: &mut BTreeMap<Id, Vec<Mark>>,
        routes: &[Route],
    ) {
        let n = f64::from(d.k) * sheet::DENSITY / d.view.scale;
        let pad = P2(0.6, 0.6) * n;
        let segments = route_segments(routes, &self.walls, n);
        self.lines.extend_from_slice(&segments);
        let mut leaders = Vec::new();
        for (&id, marks) in symbols {
            let Some(Element::Component(c)) = m.elements.get(id) else { continue };
            if self.crop.is_some_and(|[lo, hi]| !Area(lo, hi).contains(c.at)) {
                continue;
            }
            let Some((lo, hi)) = bounds(d, marks) else { continue };
            let [x, y, _] = m.component_room_point(c);
            let room = rooms.region_at_point(c.level, P2(x, y), RoomArea::Finish).or_else(|| {
                let Element::Room(r) = m.elements.get(rooms.component(c)?)? else {
                    return None;
                };
                rooms.region_at(r, RoomArea::Finish)
            });
            let area = Area(lo - pad, hi + pad);
            let shift = self.place(area, room.as_ref(), n, c.at, true);
            if shift.is_none() {
                self.conflicts.push(area);
            }
            let shift = shift.unwrap_or_default();
            self.used.push(Area(area.0 + shift, area.1 + shift));
            if shift.length() > TOL {
                for mark in marks {
                    *mark = mark.map(|p| p + shift);
                }
                let head = (lo + hi) * 0.5 + shift;
                leaders.push((id, c.at, head));
                self.lines.push((c.at, head));
            }
        }
        draw_routes(d, routes, &segments, self, n);
        for (id, a, b) in leaders {
            d.own(Some(id));
            d.line(&[a, b], Pen::PROJECTION, FAINT, false);
        }
        d.own(None);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Tray,
    Channel,
    Flex,
    Pipe,
}
fn kind(name: &str, round: bool) -> Kind {
    let name = name.to_lowercase();
    if ["гофр", "corrug", "flex"].iter().any(|k| name.contains(k)) {
        Kind::Flex
    } else if ["короб", "канал", "channel", "trunk"].iter().any(|k| name.contains(k)) {
        Kind::Channel
    } else if round {
        Kind::Pipe
    } else {
        Kind::Tray
    }
}

pub(super) struct Route {
    pub(super) id: Id,
    ends: [[f64; 3]; 2],
    symbol: Option<Kind>,
    ink: Rgb,
}
impl Route {
    pub(super) fn new(m: &Model, id: Id, e: &Element, level: Guid, range: Option<&PlanRange>) -> Option<Self> {
        let r = e.run()?;
        if r.level != level
            || !matches!(e, Element::Wire(_) | Element::Cable(_) | Element::CableCarrier(_) | Element::Conduit(_) | Element::CableTray(_))
        {
            return None;
        }
        let g = m.run_geom(e)?;
        let (bottom, top) = g.z_span();
        if g.vertical() || range.is_some_and(|r| bottom > r.top || top <= r.depth - TOL) {
            return None;
        }
        use crate::carrier_limits::Enclosure;
        let symbol = match e {
            Element::Wire(_) | Element::Cable(_) => None,
            Element::CableTray(_) => Some(Kind::Tray),
            Element::Conduit(_) => Some(kind(&r.type_name, true)),
            _ => Some(match m.carrier_section(&r.type_name).and_then(|s| s.enclosure) {
                Some(Enclosure::BlindBox | Enclosure::LiddedBox) => Kind::Channel,
                Some(Enclosure::Tray | Enclosure::Ladder) => Kind::Tray,
                Some(Enclosure::Conduit) if kind(&r.type_name, true) != Kind::Flex => Kind::Pipe,
                _ => kind(&r.type_name, g.round),
            }),
        };
        Some(Self { id, ends: [g.a, g.b], symbol, ink: engineering::system_of(m, e).map_or(INK, rgb_of) })
    }
}

// Measure from the exposed face, including when the model axis is buried in a wall.
fn offset(a: P2, b: P2, walls: &[&[P2]], gap: f64) -> P2 {
    let u = (b - a).unit();
    let len = a.dist(b);
    let mut best = f64::INFINITY;
    let mut shift = P2(0., 0.);
    for &wall in walls {
        for (p, q) in geom::ring_edges(wall) {
            if (q - p).unit().cross(u).abs() > 0.01 {
                continue;
            }
            let (x, y) = ((p - a).dot(u), (q - a).dot(u));
            let (start, end) = (x.min(y).max(0.), x.max(y).min(len));
            if end - start < gap.min(len * 0.5) {
                continue;
            }
            let at = a + u * ((start + end) * 0.5);
            let face = p + (q - p) * ((at - p).dot(u) / (q - p).dot(u));
            let mut normal = u.perp();
            if geom::contains(wall, face + normal) {
                normal = normal * (-1.);
            }
            let distance = (at - face).dot(normal);
            if distance.abs() >= best || distance >= gap || distance < 0. && !geom::contains(wall, at) {
                continue;
            }
            // A run through both faces crosses the wall. Its parallel end cap is not a mounting face.
            if distance < 0. && geom::ring_edges(wall).filter_map(|(p, q)| geom::crossing(a, b, p, q)).nth(1).is_some() {
                continue;
            }
            let delta = normal * (gap - distance);
            if walls.iter().any(|w| geom::contains(w, at + delta)) {
                continue;
            }
            best = distance.abs();
            shift = delta;
        }
    }
    shift
}

fn route_segments(routes: &[Route], walls: &[&[P2]], n: f64) -> Vec<(P2, P2)> {
    let xy = |p: [f64; 3]| P2(p[0], p[1]);
    let key = |p: [f64; 3]| p.map(|x| (x * 1000.).round() as i64);
    // Only coincident endpoints share a graphical corner. Never split a crossing or write a model connection.
    let mut joints = BTreeMap::new();
    for route in routes {
        let [a, b] = route.ends.map(xy);
        let delta = offset(a, b, walls, 2. * n);
        let u = (b - a).unit();
        for end in route.ends {
            let (v, shift) = joints.entry(key(end)).or_insert((u, delta));
            let det = v.cross(u);
            if det.abs() > 0.15 {
                let corner = *shift + *v * ((delta - *shift).cross(u) / det);
                if corner.length() <= 2. * shift.length().max(delta.length()) {
                    *shift = corner;
                }
            } else if delta.length() > shift.length() {
                *shift = delta;
            }
        }
    }
    routes
        .iter()
        .map(|route| {
            let [a, b] = route.ends.map(|p| xy(p) + joints[&key(p)].1);
            (a, b)
        })
        .collect()
}
fn draw_routes(d: &mut Drawing, routes: &[Route], segments: &[(P2, P2)], layout: &mut Layout<'_>, n: f64) {
    let mut glyphs = Vec::new();
    for (route, &(a, b)) in routes.iter().zip(segments) {
        d.own(Some(route.id));
        d.line(&[a, b], Pen::CUT, route.ink, false);
        let Some(symbol) = route.symbol else { continue };
        if a.dist(b) < 6. * n {
            continue;
        }
        let u = (b - a).unit();
        let size = P2(u.0.abs() * 2.5 + u.1.abs() * 1.2, u.1.abs() * 2.5 + u.0.abs() * 1.2) * n;
        for t in [0.5, 0.33, 0.67, 0.2, 0.8] {
            let mid = a + (b - a) * t;
            let area = Area(mid - size, mid + size);
            if a.dist(mid) >= 2.5 * n
                && b.dist(mid) >= 2.5 * n
                && layout.free(area)
                && !layout.lines.iter().any(|&(p, q)| (q - p).unit().cross(u).abs() > 0.01 && clip(p, q, area.0, area.1).is_some())
            {
                layout.used.push(area);
                glyphs.push((route, symbol, mid, u));
                break;
            }
        }
    }
    for (route, symbol, mid, u) in glyphs {
        d.own(Some(route.id));
        let p = |x, y| mid + u * (x * n) + u.perp() * (y * n);
        let frame = [p(-2., -0.9), p(2., -0.9), p(2., 0.9), p(-2., 0.9)];
        d.fill(&[frame.to_vec()], PAPER);
        let mut line = |pts: &[P2], closed| d.line(pts, Pen::PROJECTION, route.ink, closed);
        match symbol {
            Kind::Tray | Kind::Channel => {
                line(&frame, true);
                if symbol == Kind::Tray {
                    for x in [-1., 0., 1.] {
                        line(&[p(x, -0.9), p(x, 0.9)], false);
                    }
                } else {
                    line(&[frame[0], frame[2]], false);
                }
            }
            Kind::Flex => {
                let pts: Vec<_> = (0..=8)
                    .map(|i| {
                        p(
                            f64::from(i) * 0.5 - 2.,
                            if i == 0 || i == 8 {
                                0.
                            } else if i % 2 == 0 {
                                -0.85
                            } else {
                                0.85
                            },
                        )
                    })
                    .collect();
                line(&pts, false);
            }
            Kind::Pipe => {
                line(&[p(-2., 0.), p(2., 0.)], false);
                for x in [-0.6, 0.6] {
                    line(&[p(x, -0.9), p(x, 0.9)], false);
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Session;

    #[test]
    fn paper_separates_panels_and_joins_offset_cable_without_editing_model() {
        let mut s = Session::new();
        s.script(
            r#"wall {"points":[[0,0],[8000,0],[8000,4000],[0,4000]],"closed":true,"type":"Generic - 200mm"}
family {"name":"Fire Alarm Panel","symbols":[{"line":[[-240,-155],[240,-155],[240,155],[-240,155],[-240,-155]]}]}
component {"family":"Fire Alarm Panel","at":[1200,110]}
component {"family":"Fire Alarm Panel","at":[1530,110]}
wire {"points":[[300,120],[7880,120],[7880,3000]],"system":"sps","offset":2700}
cable_carrier {"points":[[300,3880],[5700,3880]],"type":"Tray 100 x 50"}"#,
        )
        .unwrap();
        let m = &s.model;
        let before = serde_json::to_vec(&**m).unwrap();
        let view = View { width: 1200, height: 800, cx: 4000., cy: 2000., scale: sheet::DENSITY / 100., angle: 0. };
        let lines = |d: &Drawing, id| {
            d.owners
                .iter()
                .zip(&d.prims)
                .filter_map(|(o, p)| match p {
                    Prim::Line { pts, .. } if *o == Some(id) => Some(pts.iter().map(|&p| view.mm(p)).collect::<Vec<_>>()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let d = draw_at(m, 100000, view, 1.);
        let a = &lines(&d, 100008)[0];
        let b = &lines(&d, 100009)[0];
        assert!(a[0].1 > 290. && b[1].0 < 7710. && a[1].dist(b[0]) < 0.1);
        assert!(lines(&d, 100010).len() >= 5);
        let masks = |d: &Drawing| {
            d.owners
                .iter()
                .zip(&d.prims)
                .filter_map(|(o, p)| match p {
                    Prim::Fill { rings, color: PAPER } if matches!(o, Some(100006 | 100007)) => {
                        Some(rings[0].iter().map(|&p| view.mm(p)).collect::<Vec<_>>())
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let panels = masks(&d);
        assert_eq!(panels.len(), 2);
        assert!(panels.iter().flatten().all(|p| p.1 > a[0].1));
        assert!(panels[0].iter().all(|p| !geom::contains(&panels[1], *p)));
        assert!(masks(&draw(m, 100000, view)).is_empty());
        assert_eq!(before, serde_json::to_vec(&**m).unwrap());
    }

    #[test]
    fn passage_mark_clears_the_route_and_fixed_note_at_both_scales() {
        let mut s = Session::new();
        s.script(
            r#"@wall = wall {"points":[[0,-4000],[0,4000]],"height":4000}
@tray = cable_carrier {"points":[[-6000,0],[6000,0]],"offset":1800,"type":"Tray 100 x 50"}
passage {"route":"@tray.ids.0","host":"@wall.ids.0","width":500,"height":400}
text {"at":[900,1250],"text":"Fixed"}"#,
        )
        .unwrap();
        let mark = s.model.elements.id(s.model.passages[0].opening.unwrap()).unwrap();
        let before = s.model.to_json().unwrap();
        let check = |m: &Model, n| {
            let view = View { width: 1000, height: 800, cx: 0., cy: 0., scale: sheet::DENSITY / n, angle: 0. };
            let d = draw_at(m, 100000, view, 1.);
            let owned = |id| d.prims.iter().zip(&d.owners).filter_map(|(p, o)| (*o == Some(id)).then_some(p.clone())).collect::<Vec<_>>();
            let ink = d
                .prims
                .iter()
                .zip(&d.owners)
                .zip(&d.parts)
                .filter(|&((_, o), part)| *o == Some(mark) && *part == Part::Text)
                .map(|((p, _), _)| p.clone())
                .collect::<Vec<_>>();
            // The opening's mask and cross stay centred on the route. Only its lettering moves.
            assert!(owned(mark).iter().any(|p| matches!(p,Prim::Fill{color:PAPER,rings} if rings[0][0]==(487.5,387.5))));
            let [l, t, r, b] = text_bounds(&ink).unwrap();
            assert!(t > 400. || b < 400., "{l} {t} {r} {b}");
            let [x, y, u, v] = text_bounds(&owned(100005)).unwrap();
            assert!(r < x || l > u || b < y || t > v);
            [l, t, r, b]
        };
        let original = check(&s.model, 250.);
        check(&s.model, 200.);
        assert_eq!(original, check(&s.model, 250.));
        let (loaded, _) = Model::read(&before).unwrap();
        assert_eq!(original, check(&loaded, 250.));
        assert_eq!(before, s.model.to_json().unwrap());
    }

    #[test]
    fn fixed_tag_keeps_its_centre_and_a_cramped_panel_gets_a_leader() {
        let mut s = Session::new();
        s.script(
            r#"wall {"points":[[0,0],[800,0],[800,600],[0,600]],"closed":true,"type":"Generic - 200mm"}
family {"name":"Fire Alarm Panel","symbols":[{"line":[[-240,-155],[240,-155],[240,155],[-240,155],[-240,-155]]}]}
component {"family":"Fire Alarm Panel","at":[400,300]}
tag {"ids":[100006],"offset":[0,0],"leader":false}"#,
        )
        .unwrap();
        let view = View { width: 800, height: 800, cx: 400., cy: 300., scale: sheet::DENSITY / 100., angle: 0. };
        let d = draw_at(&s.model, 100000, view, 1.);
        let mask = |id| {
            d.prims
                .iter()
                .zip(&d.owners)
                .find_map(|(p, o)| {
                    (*o == Some(id) && matches!(p, Prim::Fill { color: PAPER, .. })).then(|| text_bounds(std::slice::from_ref(p)).unwrap())
                })
                .unwrap()
        };
        let [l, t, r, b] = mask(100007);
        assert_eq!((l + r, t + b), (800., 800.));
        let [x, y, u, v] = mask(100006);
        assert!(r < x || l > u || b < y || t > v);
        assert!(
            d.prims
                .iter()
                .zip(&d.owners)
                .any(|(p, o)| *o == Some(100006) && matches!(p,Prim::Line {pts,..} if pts.len()==2 && pts[0]==(400.,400.)))
        );
    }

    #[test]
    fn no_space_in_crop_shows_a_conflict_instead_of_silently_overlapping() {
        let mut s = Session::new();
        s.script(
            r#"family {"name":"Fire Alarm Panel","symbols":[{"line":[[-240,-155],[240,-155],[240,155],[-240,155],[-240,-155]]}]}
component {"family":"Fire Alarm Panel","at":[0,0]}"#,
        )
        .unwrap();
        s.execute("crop", &serde_json::json!({"view":100000,"region":[[-100,-100],[100,100]]})).unwrap();
        let view = View { width: 800, height: 800, cx: 0., cy: 0., scale: sheet::DENSITY / 100., angle: 0. };
        let d = draw_at(&s.model, 100000, view, 1.);
        assert!(d.notes.iter().any(|n| n.contains("No clear space")));
        assert!(d.prims.iter().any(|p| matches!(p, Prim::Line { pts, closed: true, color: Rgb(210, 45, 20), .. } if pts.iter().all(|(x,y)| (395.0..=405.).contains(x) && (395.0..=405.).contains(y)))));
    }

    #[test]
    fn coincident_manual_notes_are_flagged_without_changing_their_positions() {
        let mut s = Session::new();
        s.script(
            r#"wire {"points":[[0,0],[2000,0]],"system":"sps","offset":1500}
text {"at":[500,800],"text":"First"}
text {"at":[500,800],"text":"Second"}"#,
        )
        .unwrap();
        let view = View { width: 800, height: 800, cx: 0., cy: 0., scale: sheet::DENSITY / 100., angle: 0. };
        let d = draw_at(&s.model, 100000, view, 1.);
        let model = draw(&s.model, 100000, view);
        assert!(d.notes.iter().any(|n| n.contains("No clear space")));
        assert!(model.notes.is_empty());
        let sheet = sheet::draw_view(&s.model, 100000, 100.).unwrap();
        assert!(sheet.prims.iter().any(|p| matches!(p, Prim::Line { closed: true, color: Rgb(210, 45, 20), .. })));
        for id in [100003, 100004] {
            let ink = |d: &Drawing| {
                d.prims.iter().zip(&d.owners).filter(|(_, o)| **o == Some(id)).flat_map(|(p, _)| p.points()).collect::<Vec<_>>()
            };
            assert!(!ink(&d).is_empty());
            assert_eq!(ink(&d), ink(&model));
        }
    }

    #[test]
    fn crossing_route_stays_on_the_opening_when_extended_but_parallel_routes_clear_the_wall() {
        let wall = [P2(0., -100.), P2(6000., -100.), P2(6000., 100.), P2(0., 100.)];
        let walls = &[wall.as_slice()];
        for end in [2400., 3600.] {
            assert_eq!(offset(P2(3000., -2400.), P2(3000., end), walls, 100.), P2(0., 0.));
        }
        assert_eq!(offset(P2(300., 80.), P2(5200., 80.), walls, 100.), P2(0., 120.));
    }

    #[test]
    fn different_carrier_symbols() {
        assert_eq!(kind("Гофра 20", true), Kind::Flex);
        assert_eq!(kind("PVC 25", true), Kind::Pipe);
        assert_eq!(kind("Channel 40 x 25", false), Kind::Channel);
        assert_eq!(kind("Лоток", false), Kind::Tray);
    }
}
