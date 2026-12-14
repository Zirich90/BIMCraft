//! Shared lettering for floor plans, sheet viewports and projected room captions.
use super::{Drawing, INK, View};
use crate::geom::{self, P2, Region};
use crate::{
    low_voltage::systems::RoomLabel,
    model::{Model, Room},
};

impl Region {
    /// Area centroid including islands. If it lands outside, choose an interior point with space around it.
    pub fn caption_center(&self, seed: P2) -> P2 {
        let origin = geom::centroid(&self.outer);
        let mut weight = geom::area(&self.outer).abs();
        let mut correction = P2(0., 0.);
        for hole in &self.holes {
            let area = geom::area(hole).abs();
            correction = correction + (origin - geom::centroid(hole)) * area;
            weight -= area;
        }
        if weight <= 0. {
            return seed;
        }
        let centre = origin + correction * (1. / weight);
        if self.contains(centre) && self.edge_distance(centre) > crate::model::TOL {
            return centre;
        }
        let Some((mut lo, mut hi)) = geom::bounds(&self.outer) else { return seed };
        let mut best = seed;
        let mut clearance = if self.contains(seed) { self.edge_distance(seed) } else { 0. };
        for _ in 0..3 {
            let step = (hi - lo) * (1. / 16.);
            for y in 0..16 {
                for x in 0..16 {
                    let p = lo + P2((f64::from(x) + 0.5) * step.0, (f64::from(y) + 0.5) * step.1);
                    if self.contains(p) {
                        let d = self.edge_distance(p);
                        if d > clearance || (d == clearance && p.dist(centre) < best.dist(centre)) {
                            best = p;
                            clearance = d;
                        }
                    }
                }
            }
            lo = best - step;
            hi = best + step;
        }
        best
    }
}

impl Room {
    /// Sheet and projected labels keep their own layout when a plan caption is dragged.
    pub fn automatic_caption_position(&self, region: Option<&Region>) -> P2 {
        region.map_or(self.point, |g| g.caption_center(self.point))
    }

    pub fn caption_position(&self, region: Option<&Region>) -> P2 {
        self.caption_at.unwrap_or_else(|| self.automatic_caption_position(region))
    }
}

impl Model {
    pub fn room_caption_area(&self, area: Option<f64>, redundant: bool) -> String {
        area.map_or_else(
            || {
                self.language
                    .word(if redundant { bimcraft_i18n::msg!("REDUNDANT") } else { bimcraft_i18n::msg!("NOT ENCLOSED") })
                    .to_string()
            },
            |area| {
                let (value, unit) = self.units.area(area);
                format!("{value:.2} {unit}")
            },
        )
    }
}

impl Drawing {
    pub(crate) fn projected_captions(&mut self, m: &Model, camera: &crate::view3d::Camera, look: &crate::graphics::Look, mode: RoomLabel) {
        if mode == RoomLabel::Hidden {
            return;
        }
        let rooms = crate::rooms::Rooms::new(m);
        for id in m.rare("room") {
            let Some(crate::model::Element::Room(r)) = m.elements.get(id) else { continue };
            let region = rooms.bound(r, m.room_area);
            let center = r.automatic_caption_position(region.as_ref().ok());
            let point = [center.0, center.1, m.room_span(r).0];
            if !look.shows(id) || look.section_box().is_some_and(|(lo, hi)| (0..3).any(|i| !(lo[i]..=hi[i]).contains(&point[i]))) {
                continue;
            }
            let (x, y, _) = camera.project(point);
            if !(0.0..f64::from(camera.width)).contains(&x) || !(0.0..f64::from(camera.height)).contains(&y) {
                continue;
            }
            let area = if matches!(mode, RoomLabel::Full | RoomLabel::NumberArea) {
                m.room_caption_area(region.as_ref().ok().map(|g| g.area()), matches!(region, Err(crate::model::Unbound::Shared(_))))
            } else {
                String::new()
            };
            self.own(Some(id));
            self.room_caption(m, r, &area, mode, (x as f32, y as f32), 160.);
        }
        self.own(None);
    }

    pub(super) fn room_caption(&mut self, m: &Model, room: &Room, area: &str, mode: RoomLabel, (x, y): (f32, f32), width: f32) {
        if mode == RoomLabel::Hidden {
            return;
        }
        let from = self.prims.len();
        self.with_room_lettering(m, |d| {
            if matches!(mode, RoomLabel::NumberName | RoomLabel::Full) {
                let mut lines = Vec::new();
                for paragraph in room.name.lines() {
                    let mut line = String::new();
                    for word in paragraph.split_whitespace() {
                        if !line.is_empty() {
                            if d.text_width(&format!("{line} {word}"), 13.) <= width {
                                line.push(' ');
                            } else {
                                lines.push(std::mem::take(&mut line));
                            }
                        }
                        if d.text_width(word, 13.) > width {
                            for ch in word.chars() {
                                if !line.is_empty() && d.text_width(&format!("{line}{ch}"), 13.) > width {
                                    lines.push(std::mem::take(&mut line));
                                }
                                line.push(ch);
                            }
                        } else {
                            line.push_str(word);
                        }
                    }
                    lines.push(line);
                }
                for (i, line) in lines.iter().rev().enumerate() {
                    d.text(line, (x, y - 17. * (i + 1) as f32), 13., INK);
                }
            }
            d.text(&room.number, (x, y), 10., INK);
            if matches!(mode, RoomLabel::NumberArea | RoomLabel::Full) {
                d.text(area, (x, y + 14.), 10., INK);
            }
        });
        if let Some([left, top, right, bottom]) = super::text_bounds(&self.prims[from..]) {
            let dx = x - (left + right) * 0.5;
            let dy = y - (top + bottom) * 0.5;
            for prim in &mut self.prims[from..] {
                prim.translate(dx, dy);
            }
        }
    }

    /// Vector lettering centred at the projection origin, reused while the 3D camera moves.
    pub fn room_caption_3d(m: &Model, room: &Room, area: &str) -> Self {
        let mut d = Drawing::new(View { scale: 1., cx: 0., cy: 0., width: 0, height: 0, angle: 0. });
        if m.spds_enabled() {
            d.text_override = Some(m.spds_lettering());
        }
        d.room_caption(m, room, area, m.low_voltage_graphics.room_labels.model_3d, (0., 0.), 160.);
        d
    }
}
