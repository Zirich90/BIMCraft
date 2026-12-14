//! Read the printed geometry, including the paper mask behind each tag.
//! A leader occupies its stroke, not the rectangle between the tag and its host.
use super::Id;
use bimcraft_core::render::{Drawing, Part, Prim};
use egui::{Pos2, Rect, pos2};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(super) enum Conflict {
    Text,
    Leader { covered: Id },
}

#[derive(Default)]
pub(super) struct Printed {
    pub owners: std::collections::BTreeSet<Id>,
    tags: BTreeMap<Id, Head>,
}

struct Head {
    mask: Rect,
    text: Rect,
    leader: Option<(Pos2, Pos2, f32)>,
}

impl Head {
    fn crosses(&self, text: Rect) -> bool {
        let Some((a, b, r)) = self.leader else { return false };
        let text = text.expand(r);
        if !Rect::from_two_pos(a, b).intersects(text) {
            return false;
        }
        // Separating axis perpendicular to the segment. The two box axes were checked above.
        let normal = (b - a).rot90();
        (text.center() - a).dot(normal).abs() <= text.size().dot(normal.abs()) * 0.5
    }

    fn extent(&self) -> Rect {
        let body = self.mask.union(self.text);
        match self.leader {
            Some((a, b, r)) => body.union(Rect::from_two_pos(a, b).expand(r)),
            None => body,
        }
    }

    fn conflict(&self, id: Id, other_id: Id, other: &Head) -> Option<Conflict> {
        if self.text.intersects(other.mask) || other.text.intersects(self.mask) {
            Some(Conflict::Text)
        } else if self.crosses(other.text) {
            Some(Conflict::Leader { covered: other_id })
        } else if other.crosses(self.text) {
            Some(Conflict::Leader { covered: id })
        } else {
            None
        }
    }
}

impl Printed {
    pub fn new(d: &Drawing, ids: &[Id]) -> Self {
        let mut tags: BTreeMap<_, _> =
            ids.iter().map(|&id| (id, Head { mask: Rect::NOTHING, text: Rect::NOTHING, leader: None })).collect();
        for ((prim, owner), part) in d.prims.iter().zip(&d.owners).zip(&d.parts) {
            let Some(head) = owner.and_then(|id| tags.get_mut(&id)) else { continue };
            match prim {
                _ if *part == Part::Text => {
                    for (x, y) in prim.points() {
                        head.text.extend_with(pos2(x, y));
                    }
                }
                Prim::Fill { rings, .. } => {
                    for &(x, y) in rings.iter().flatten() {
                        head.mask.extend_with(pos2(x, y));
                    }
                }
                // tag() emits a leader before the mask. A frame around the text comes later.
                Prim::Line { pts, width, .. } if head.mask == Rect::NOTHING && pts.len() == 2 => {
                    head.leader = Some((pts[0].into(), pts[1].into(), *width / 2.));
                }
                _ => {}
            }
        }
        tags.retain(|_, h| h.text.is_positive() && h.mask.is_positive());
        Self { owners: d.owners.iter().flatten().copied().collect(), tags }
    }

    // Sweep by paper x. Skip separated tags, and report one neighbour per new head
    // instead of flooding the panel when many heads share a single location.
    pub fn conflicts(&self) -> Vec<(Id, Id, Conflict)> {
        let mut sorted: Vec<_> = self.tags.iter().map(|(&id, head)| (head.extent(), id, head)).collect();
        sorted.sort_by(|a, b| a.0.left().total_cmp(&b.0.left()));
        let mut active: Vec<(Rect, Id, &Head)> = Vec::new();
        let mut found = Vec::new();
        for (bounds, b, second) in sorted {
            active.retain(|(r, ..)| r.right() >= bounds.left());
            for &(r, a, first) in &active {
                if r.intersects(bounds)
                    && let Some(kind) = first.conflict(a, b, second)
                {
                    found.push((a.min(b), a.max(b), kind));
                    break;
                }
            }
            active.push((bounds, b, second));
        }
        found
    }

    pub fn pair(&self, a: Id, b: Id) -> Option<Option<Conflict>> {
        Some(self.tags.get(&a)?.conflict(a, b, self.tags.get(&b)?))
    }
}
