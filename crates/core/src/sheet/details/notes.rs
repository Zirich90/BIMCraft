//! Paper note collisions. Work in each note's own axes, where even a rotated
//! row is a rectangle. The leader is only its stroke and arrow, not a text row.
use super::*;
use crate::model::Note;
use std::collections::BTreeMap;

type Edge = (P2, P2, f64);

pub(super) struct Ink {
    view: View,
    pub(super) frame: render::NoteFrame,
    pub(super) rows: Vec<Bounds>,
    body: Vec<Edge>,
    leader: Vec<Edge>,
    extent: Bounds,
}

fn empty() -> Bounds {
    [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY]
}
fn include(rect: &mut Bounds, P2(x, y): P2, r: f64) {
    *rect = [rect[0].min(x - r), rect[1].min(y - r), rect[2].max(x + r), rect[3].max(y + r)];
}

impl Ink {
    pub(super) fn new(m: &Model, n: &Note, d: &Drawing, range: std::ops::Range<usize>) -> Self {
        let frame = d.note_frame(n);
        let size = m.note_type(&n.type_name).size;
        let mut rows = BTreeMap::new();
        let mut leader = Vec::new();
        let mut body = Vec::new();
        for i in range {
            let prim = &d.prims[i];
            let radius = clearance(prim) - 0.5;
            if d.parts[i] == Part::Text {
                // A glyph or underline belongs to the nearest row. Use its ink,
                // including pen width, so blank lines and trailing spaces stay free.
                let mut bounds = empty();
                for p in prim.points() {
                    let (x, y) = frame.mm(p);
                    include(&mut bounds, P2(x, y), radius);
                }
                if bounds[0] > bounds[2] {
                    continue;
                }
                let row = (((bounds[1] + bounds[3]) / (2. * size) - 0.5) / crate::text::LINE_PITCH).round() as usize;
                let b = rows.entry(row).or_insert_with(empty);
                include(b, P2(bounds[0], bounds[1]), 0.);
                include(b, P2(bounds[2], bounds[3]), 0.);
            } else {
                let edges = if matches!(prim, Prim::Line { closed: true, .. }) { &mut body } else { &mut leader };
                let _ = strokes(prim, d.view, P2(0., 0.), |a, b| {
                    edges.push((a, b, radius));
                    None
                });
            }
        }
        for &[l, t, r, b] in rows.values() {
            let p = [(l, t), (r, t), (r, b), (l, b)].map(|q| d.view.mm(frame.px(q)));
            for i in 0..4 {
                body.push((p[i], p[(i + 1) % 4], 0.));
            }
        }
        let mut extent = empty();
        for &(a, b, r) in body.iter().chain(&leader) {
            include(&mut extent, a, r);
            include(&mut extent, b, r);
        }
        Self { view: d.view, frame, rows: rows.into_values().collect(), body, leader, extent }
    }

    fn crossing(&self, edges: &[Edge]) -> Option<P2> {
        let local = |p| {
            let (x, y) = self.frame.mm(self.view.px(p));
            P2(x, y)
        };
        edges.iter().find_map(|&(a, b, radius)| {
            let (a, b) = (local(a), local(b));
            let gap = 0.5 + radius;
            self.rows.iter().find_map(|&[l, t, r, bottom]| {
                let (p, _) = render::clip(a, b, P2(l - gap, t - gap), P2(r + gap, bottom + gap))?;
                Some(self.view.mm(self.frame.px((p.0, p.1))))
            })
        })
    }

    pub(super) fn against(&self, id: Id, other: &Self) -> Option<(PaperObstacle, P2)> {
        if apart(self.extent, other.extent, 0.5) {
            return None;
        }
        // Both directions matter when one row completely encloses the other.
        if let Some(p) = other.crossing(&self.body).or_else(|| self.crossing(&other.body)) {
            return Some((PaperObstacle::Note(id), p));
        }
        if let Some(p) = other.crossing(&self.leader) {
            return Some((PaperObstacle::LeaderNote(id), p));
        }
        self.crossing(&other.leader).map(|p| (PaperObstacle::OnLeader(id), p))
    }
}

// draw_details emits each note's primitives together.
pub(super) fn collect(m: &Model, d: &Drawing) -> Vec<(Id, Ink)> {
    let mut start = 0;
    let mut notes = Vec::new();
    for group in d.owners.chunk_by(|a, b| a == b) {
        let end = start + group.len();
        if let Some(id) = group[0]
            && let Some(Element::Text(n)) = m.elements.get(id)
        {
            notes.push((id, Ink::new(m, n, d, start..end)));
        }
        start = end;
    }
    notes
}

pub(super) fn check(m: &Model, d: &Drawing, hits: &mut BTreeMap<Id, PaperConflict>) {
    let notes = collect(m, d);
    for (i, (id, note)) in notes.iter().enumerate() {
        for (peer, other) in &notes[..i] {
            let Some((reason, at)) = note.against(*peer, other) else { continue };
            // One link per pair, targeting the leader's owner or the later text.
            let (id, obstacle) =
                if matches!(reason, PaperObstacle::OnLeader(_)) { (*peer, PaperObstacle::LeaderNote(*id)) } else { (*id, reason) };
            hits.entry(id).or_insert(PaperConflict { id, obstacle, at });
        }
    }
}
