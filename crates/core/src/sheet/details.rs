//! Measure the ink of manual annotations on the proposed paper. Plan annotations
//! belong to their viewport, so do not render the model or the title block here.
mod notes;
use super::*;
use crate::low_voltage::rack::sheet::{LayoutPlan, Placed};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaperObstacle {
    Frame,
    Stamp,
    Unavailable,
    Schedule,
    Elevation,
    ScheduleFrame,
    Diagram,
    View,
    TableOnView,
    TableOnDiagram,
    LeaderView,
    LeaderDiagram,
    LeaderSchedule,
    LeaderElevation,
    Note(Id),
    LeaderNote(Id),
    OnLeader(Id),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaperConflict {
    pub id: Id,
    pub obstacle: PaperObstacle,
    /// A point on the offending stroke in paper millimetres.
    pub at: P2,
}

type Bounds = [f64; 4];

/// Reserve the whole diagram, including the space between its symbols and labels.
/// Never use a single enclosing rectangle for a cabinet and its separate table.
fn diagram_bounds(d: &Drawing, at: P2) -> Option<Bounds> {
    let mut points = d.prims.iter().flat_map(Prim::points).map(|pt| d.view.mm(pt) + at);
    let P2(x, y) = points.next()?;
    Some(points.fold([x, y, x, y], |[l, b, r, t], P2(x, y)| [l.min(x), b.min(y), r.max(x), t.max(y)]))
}

fn contact(a: Bounds, b: Bounds) -> Option<P2> {
    (!apart(a, b, 0.5)).then(|| P2(a[0].max(b[0]), a[3].min(b[3])))
}

/// The same line boxes drive the on-screen backing and the collision check.
pub struct NotePreview {
    pub drawing: Drawing,
    pub issue: Option<(PaperObstacle, P2)>,
    pub frame: render::NoteFrame,
    pub rows: Vec<[f64; 4]>,
}

/// Fixed paper areas cached for the duration of a drag. View captions use the same
/// clearance as the PDF layout check. Ignore the object being moved.
#[derive(Default)]
pub struct PaperNeighbors {
    objects: Vec<(Id, PaperObstacle, Bounds)>,
    notes: Vec<(Id, notes::Ink)>,
}

impl PaperNeighbors {
    fn views(m: &Model, items: &[Id]) -> Self {
        Self {
            objects: items
                .iter()
                .filter_map(|&id| {
                    let Element::Viewport(v) = m.elements.get(id)? else { return None };
                    Some((id, PaperObstacle::View, moved(footprint(m, v.view, v.scale)?, v.at)))
                })
                .collect(),
            notes: Vec::new(),
        }
    }

    pub fn for_move(m: &Model, sheet: Id, format: &str, moving: Id) -> Self {
        let Some(sh) = m.sheet(sheet) else { return Self::default() };
        if paper(format).and_then(|p| PaperArea::new(m, sh, p)).is_none() {
            return Self::default();
        }
        let items = m.on_sheet(sheet);
        let mut result = Self::views(m, &items);
        if matches!(m.elements.get(moving), Some(Element::Text(_)))
            && let Some(page) = paper(format)
        {
            let fixed = items
                .iter()
                .filter_map(|&key| {
                    let e = m.elements.get(key)?;
                    (key != moving && matches!(e, Element::Text(_))).then_some((key, e))
                })
                .collect::<Vec<_>>();
            let mut d = paper_drawing(m, sh, page);
            draw_details(&mut d, m, m.guid(sheet), &fixed);
            d.weigh(|_| true);
            result.notes = notes::collect(m, &d);
        }
        for key in items {
            if key != moving
                && let Some(Element::ElectricalNode(node)) = m.elements.get(key)
                && let Some(detail) = node.detail.as_ref().filter(|d| d.sheet == m.guid(sheet))
                && let Ok(d) = crate::low_voltage::nodes::detail_preview(m, key)
                && let Some(bounds) = diagram_bounds(&d, detail.at)
            {
                result.objects.push((key, PaperObstacle::Diagram, bounds));
            }
        }
        if !matches!(m.elements.get(moving), Some(Element::Component(_))) {
            for v in LayoutPlan::new(m, sh).positions(m, sh, format, None) {
                result.add_rack(&v);
            }
        }
        result
    }

    /// The footprint includes the view title, rule and scale below its frame.
    pub fn moved_view(&self, m: &Model, sheet: Id, format: &str, id: Id, by: P2) -> Option<(Bounds, Option<(PaperObstacle, P2)>)> {
        let area = PaperArea::new(m, m.sheet(sheet)?, paper(format)?)?;
        let b = moved(self.objects.iter().find(|v| v.0 == id && v.1 == PaperObstacle::View)?.2, by);
        let [x, y, r, t] = area.frame;
        let issue = if !inside(b, [x + 0.5, y + 0.5, r - 0.5, t - 0.5]) {
            Some((PaperObstacle::Frame, P2(if b[0] < x + 0.5 { b[0] } else { b[2] }, if b[1] < y + 0.5 { b[1] } else { b[3] })))
        } else if let Some(p) = contact(b, [area.stamp.0, y, r, area.stamp.1]) {
            Some((PaperObstacle::Stamp, p))
        } else {
            self.objects.iter().filter(|v| v.0 != id).find_map(|&(_, kind, rect)| contact(b, rect).map(|p| (kind, p)))
        };
        Some((b, issue))
    }

    /// Reuse the printed strokes for the moving note. With the tip held in place,
    /// the renderer can switch sides as the text passes the target.
    pub fn moved_note(&self, m: &Model, sheet: Id, format: &str, n: &crate::model::Note, by: P2, hold: bool) -> Option<NotePreview> {
        let sh = m.sheet(sheet)?;
        let page = paper(format)?;
        let area = PaperArea::new(m, sh, page)?;
        let mut note = n.clone();
        note.at = note.at + by;
        if !hold {
            note.leader = note.leader.map(|p| p + by);
        }
        let mut d = paper_drawing(m, sh, page);
        render::note(&mut d, m, &note);
        d.weigh(|_| true);
        let ink = notes::Ink::new(m, &note, &d, 0..d.prims.len());
        let issue = area
            .node(&d, P2(0., 0.))
            .or_else(|| d.prims.iter().zip(&d.parts).find_map(|(prim, &part)| self.note_hit(prim, part, d.view, note.leader)))
            .or_else(|| self.notes.iter().find_map(|(key, other)| ink.against(*key, other)));
        Some(NotePreview { drawing: d, issue, frame: ink.frame, rows: ink.rows })
    }

    fn note_hit(&self, prim: &Prim, part: Part, view: View, tip: Option<P2>) -> Option<(PaperObstacle, P2)> {
        if self.objects.is_empty() {
            return None;
        }
        // render::note draws lettering, an optional closed border, then the open
        // leader and its filled arrow. Only those last two may enter the target.
        let leader = tip.filter(|_| part != Part::Text && !matches!(prim, Prim::Line { closed: true, .. }));
        let gap = clearance(prim);
        strokes(prim, view, P2(0., 0.), |a, b| {
            self.objects.iter().find_map(|&(_, kind, rect)| {
                if leader.is_some_and(|p| inside([p.0, p.1, p.0, p.1], rect)) {
                    return None;
                }
                let [l, y, r, t] = rect;
                let (at, _) = render::clip(a, b, P2(l - gap, y - gap), P2(r + gap, t + gap))?;
                let reason = if leader.is_some() {
                    match kind {
                        PaperObstacle::View => PaperObstacle::LeaderView,
                        PaperObstacle::Diagram => PaperObstacle::LeaderDiagram,
                        PaperObstacle::Schedule => PaperObstacle::LeaderSchedule,
                        PaperObstacle::Elevation => PaperObstacle::LeaderElevation,
                        _ => kind,
                    }
                } else {
                    kind
                };
                Some((reason, at))
            })
        })
    }

    pub fn tables(&self) -> impl Iterator<Item = Bounds> + '_ {
        self.objects.iter().filter(|v| v.1 == PaperObstacle::Schedule).map(|v| v.2)
    }

    fn add_rack(&mut self, v: &Placed) {
        self.objects.push((v.id, PaperObstacle::Elevation, v.face));
        if let Some(b) = v.table {
            self.objects.push((v.id, PaperObstacle::Schedule, b));
        }
    }

    fn hit(&self, b: Bounds) -> Option<(PaperObstacle, P2)> {
        self.objects.iter().find_map(|&(_, kind, rect)| contact(b, rect).map(|p| (kind, p)))
    }

    pub fn diagram_hit(&self, ink: &Drawing, at: P2) -> Option<(PaperObstacle, P2)> {
        if self.objects.is_empty() {
            return None;
        }
        self.hit(diagram_bounds(ink, at)?)
    }

    pub fn rack_hit(&self, v: &Placed) -> Option<(PaperObstacle, P2)> {
        self.hit(v.face).or_else(|| {
            let (kind, p) = self.hit(v.table?)?;
            Some((if kind == PaperObstacle::View { PaperObstacle::TableOnView } else { PaperObstacle::TableOnDiagram }, p))
        })
    }
}

fn clearance(prim: &Prim) -> f64 {
    0.5 + match prim {
        Prim::Line { width, .. } => f64::from(*width) / (2. * DENSITY),
        _ => 0.,
    }
}
fn strokes(
    prim: &Prim,
    view: View,
    offset: P2,
    mut segment: impl FnMut(P2, P2) -> Option<(PaperObstacle, P2)>,
) -> Option<(PaperObstacle, P2)> {
    let mut check = |points: &[(f32, f32)], closed: bool| {
        let mut prev = closed.then(|| points.last().copied()).flatten().map(|pt| view.mm(pt) + offset);
        for &pt in points {
            let p = view.mm(pt) + offset;
            if let Some(hit) = segment(prev.unwrap_or(p), p) {
                return Some(hit);
            }
            prev = Some(p);
        }
        None
    };
    match prim {
        Prim::Line { pts, closed, .. } => check(pts, *closed),
        Prim::Fill { rings, .. } => rings.iter().find_map(|ring| check(ring, true)),
        Prim::Image { .. } => check(&prim.points(), true),
    }
}

struct PaperArea {
    frame: [f64; 4],
    stamp: P2,
}

impl PaperArea {
    fn new(m: &Model, sh: &Sheet, page: P2) -> Option<Self> {
        let tb = m.title_blocks.get(&sh.title_block).filter(|t| t.spds_form3 && !t.template_border && t.drawing_area.is_none())?;
        let margins = form3_margins(tb);
        let right = page.0 - margins.right;
        let top = page.1 - margins.top;
        Some(Self { frame: [margins.left, margins.bottom, right, top], stamp: P2(right - tb.width, margins.bottom + tb.height) })
    }

    fn hit(&self, prim: &Prim, view: render::View, offset: P2) -> Option<(PaperObstacle, P2)> {
        let [left, bottom, right, top] = self.frame;
        let clearance = clearance(prim);
        let frame = [left + clearance, bottom + clearance, right - clearance, top - clearance];
        let stamp = P2(self.stamp.0 - clearance, bottom - clearance);
        let high = P2(right + clearance, self.stamp.1 + clearance);
        strokes(prim, view, offset, |prev, p| {
            if !inside([p.0, p.1, p.0, p.1], frame) {
                return Some((PaperObstacle::Frame, p));
            }
            if let Some((at, _)) = render::clip(prev, p, stamp, high) {
                return Some((PaperObstacle::Stamp, at));
            }
            None
        })
    }

    fn node(&self, d: &Drawing, at: P2) -> Option<(PaperObstacle, P2)> {
        d.prims.iter().find_map(|prim| self.hit(prim, d.view, at))
    }
}

pub fn node_obstacle(m: &Model, id: Id, format: &str, d: &Drawing, at: P2) -> Option<(PaperObstacle, P2)> {
    PaperArea::new(m, m.sheet(id)?, paper(format)?)?.node(d, at)
}

/// Use the same positions as the printed sheet, including automatic table columns.
pub fn rack_placements(
    m: &Model,
    id: Id,
    format: &str,
    plan: &LayoutPlan,
    moving: Option<(Id, P2)>,
) -> Vec<(Placed, Option<PaperConflict>)> {
    let Some(sh) = m.sheet(id) else { return vec![] };
    let area = paper(format).and_then(|page| PaperArea::new(m, sh, page));
    let views = plan.positions(m, sh, format, moving);
    views
        .iter()
        .map(|v| {
            let hit = area.as_ref().and_then(|area| area.rack(v, &views));
            (*v, hit)
        })
        .collect()
}

impl PaperArea {
    fn rack(&self, v: &Placed, views: &[Placed]) -> Option<PaperConflict> {
        let [x, y, r, t] = self.frame;
        let frame = [x + 0.5, y + 0.5, r - 0.5, t - 0.5];
        let stamp = [self.stamp.0, y, r, self.stamp.1];
        let hit = |obstacle, at| Some(PaperConflict { id: v.id, obstacle, at });
        let outside = |b: [f64; 4]| {
            [P2(b[0], b[3]), P2(b[2], b[3]), P2(b[0], b[1]), P2(b[2], b[1])].into_iter().find(|p| !inside([p.0, p.1, p.0, p.1], frame))
        };
        if let Some(at) = outside(v.face) {
            return hit(PaperObstacle::Frame, at);
        }
        let overlap = |b| contact(v.face, b);
        if let Some(at) = overlap(stamp) {
            return hit(PaperObstacle::Stamp, at);
        }
        if let Some(at) = v.table.and_then(outside) {
            return hit(PaperObstacle::ScheduleFrame, at);
        }
        for other in views {
            if let Some(at) = other.table.and_then(overlap) {
                return hit(PaperObstacle::Schedule, at);
            }
            if other.id != v.id
                && let Some(at) = overlap(other.face)
            {
                return hit(PaperObstacle::Elevation, at);
            }
        }
        None
    }
}

pub fn paper_conflicts(m: &Model, id: Id, format: &str) -> Vec<PaperConflict> {
    let Some(sh) = m.sheet(id) else { return Vec::new() };
    let Some(page) = paper(format) else { return Vec::new() };
    let Some(area) = PaperArea::new(m, sh, page) else { return Vec::new() };
    let mut hits = std::collections::BTreeMap::new();
    let items = m.on_sheet(id);
    let mut neighbors = if !sh.rack_views.is_empty()
        || items.iter().any(|&k| matches!(m.elements.get(k), Some(Element::ElectricalNode(_) | Element::Text(_))))
    {
        PaperNeighbors::views(m, &items)
    } else {
        PaperNeighbors::default()
    };
    if !sh.rack_views.is_empty() {
        let racks = rack_placements(m, id, format, &LayoutPlan::new(m, sh), None);
        for (v, hit) in &racks {
            if let Some(hit) = hit {
                hits.insert(hit.id, *hit);
            } else if let Some((obstacle, at)) = neighbors.hit(v.face) {
                hits.insert(v.id, PaperConflict { id: v.id, obstacle, at });
            }
            // The table follows the paper edge. Moving its cabinet won't free the view.
            if let Some(table) = v.table {
                for &(key, _, rect) in &neighbors.objects {
                    if let Some(at) = contact(table, rect) {
                        hits.insert(key, PaperConflict { id: key, obstacle: PaperObstacle::Schedule, at });
                    }
                }
            }
        }
        for (v, _) in racks {
            neighbors.add_rack(&v);
        }
    }
    let on: Vec<_> = items
        .into_iter()
        .filter_map(|key| {
            let e = m.elements.get(key)?;
            if let Element::ElectricalNode(node) = e
                && let Some(detail) = node.detail.as_ref().filter(|d| d.sheet == m.guid(id))
            {
                let hit = match crate::low_voltage::nodes::detail_preview(m, key) {
                    Ok(ink) => {
                        let mut hit = area.node(&ink, detail.at);
                        if let Some(bounds) = diagram_bounds(&ink, detail.at) {
                            hit = hit.or_else(|| neighbors.hit(bounds));
                            neighbors.objects.push((key, PaperObstacle::Diagram, bounds));
                        }
                        hit
                    }
                    Err(_) => Some((PaperObstacle::Unavailable, detail.at)),
                };
                if let Some((obstacle, at)) = hit {
                    hits.insert(key, PaperConflict { id: key, obstacle, at });
                }
                return None;
            }
            matches!(
                e,
                Element::Text(_)
                    | Element::DetailLine(_)
                    | Element::FilledRegion(_)
                    | Element::DetailGroup(_)
                    | Element::RepeatingDetail(_)
                    | Element::Annotation(_)
            )
            .then_some((key, e))
        })
        .collect();
    if on.is_empty() {
        return hits.into_values().collect();
    }
    let mut drawing = paper_drawing(m, sh, page);
    draw_details(&mut drawing, m, m.guid(id), &on);
    drawing.weigh(|_| true);
    for (prim, &owner) in drawing.prims.iter().zip(&drawing.owners) {
        let Some(owner) = owner else { continue };
        if hits.contains_key(&owner) {
            continue;
        }
        let hit = area.hit(prim, drawing.view, P2(0., 0.));
        if let Some((obstacle, at)) = hit {
            hits.insert(owner, PaperConflict { id: owner, obstacle, at });
        }
    }
    // A frame or stamp violation takes priority over interior collisions.
    for ((prim, &part), &owner) in drawing.prims.iter().zip(&drawing.parts).zip(&drawing.owners) {
        let Some(owner) = owner else { continue };
        if !hits.contains_key(&owner)
            && let Some(Element::Text(n)) = m.elements.get(owner)
            && let Some((obstacle, at)) = neighbors.note_hit(prim, part, drawing.view, n.leader)
        {
            hits.insert(owner, PaperConflict { id: owner, obstacle, at });
        }
    }
    if on.iter().filter(|(_, e)| matches!(e, Element::Text(_))).nth(1).is_some() {
        notes::check(m, &drawing, &mut hits);
    }
    hits.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Session;
    use serde_json::json;
    #[test]
    fn paper_rows_follow_ink_rotation_and_leader_direction() {
        let mut s = Session::new();
        let mut template = json!(crate::titleblock::form3::template());
        template["name"] = json!("СПДС");
        s.execute("title_block", &template).unwrap();
        let rows = s
            .script(
                r#"@page = sheet {"name":"Состав","size":"A3","title_block":"СПДС"}
text {"view":"@page","at":[50,220],"text":"Очень длинная строка\nЯ"}
text {"view":"@page","at":[62,216],"text":"Зазор"}
text {"view":"@page","at":[63,220],"text":"Текст"}
text {"view":"@page","at":[140,220],"text":"Поворот надписи","angle":45}
text {"view":"@page","at":[142,233],"text":"Я"}
text {"view":"@page","at":[148,228],"text":"Я"}
text {"view":"@page","at":[210,180],"text":"К шкафу","leader":[310,180]}
text {"view":"@page","at":[252,181],"text":"На линии"}
text {"view":"@page","at":[242,195],"text":"К точке","leader":[248,165]}
text {"view":"@page","at":[58,100],"text":"Одна\n\nТри"}
text {"view":"@page","at":[58,96],"text":"Две"}"#,
            )
            .unwrap();
        let k = |i: usize| rows[i]["id"].as_u64().unwrap();
        let id = k(0);
        let m = &s.model;
        use PaperObstacle::*;
        let hits = paper_conflicts(m, id, "A3");
        assert_eq!(
            hits.iter().map(|h| (h.id, h.obstacle)).collect::<Vec<_>>(),
            [(k(3), Note(k(1))), (k(6), Note(k(4))), (k(7), LeaderNote(k(8)))]
        );
        assert_eq!(
            preview_form3_format(m, id, "A2", Language::Russian).unwrap().details.iter().map(|h| h.id).collect::<Vec<_>>(),
            [k(3), k(6), k(7)]
        );
        let preview = |i, by| {
            let Some(Element::Text(n)) = m.elements.get(k(i)) else { panic!() };
            PaperNeighbors::for_move(m, id, "A3", k(i)).moved_note(m, id, "A3", n, by, false).unwrap().issue.map(|h| h.0)
        };
        let zero = P2(0., 0.);
        assert_eq!(preview(3, zero), Some(Note(k(1))));
        assert_eq!(preview(1, zero), Some(Note(k(3))));
        assert_eq!(preview(6, P2(-6., 5.)), Some(Note(k(5))));
        assert_eq!(preview(8, zero), Some(OnLeader(k(7))));
        assert_eq!(preview(7, zero), Some(LeaderNote(k(8))));
        assert_eq!(preview(8, P2(0., -10.)), None);
        assert_eq!(preview(9, zero), None);
        assert_eq!(preview(11, zero), None);
    }

    #[test]
    fn paper_note_avoids_printed_objects_but_the_arrow_can_name_one() {
        let mut s = Session::new();
        let mut template = json!(crate::titleblock::form3::template());
        template["name"] = json!("СПДС");
        s.execute("title_block", &template).unwrap();
        let rows = s
            .script(
                r#"@rack = component {"family":"Rack","at":[1000,500]}
rack_insert {"cabinet":"@rack","family":"Rack UPS","slot":5}
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[1500,0]}
electrical_line {"source":"@a","devices":["@b"]}
@page = sheet {"name":"Состав","size":"A2","title_block":"СПДС"}
rack_elevation {"cabinet":"@rack","sheet":"@page","at":[30,280]}
electrical_node {"name":"Узел","devices":["@a","@b"],"view":100000,"at":[1000,700],"detail_sheet":"@page","detail_at":[185,250]}
place {"sheet":"@page","view":100000,"at":[350,155],"scale":200}
text {"view":"@page","at":[340,284],"text":"Тип"}
text {"view":"@page","at":[220,240],"text":"Схема","angle":35}
text {"view":"@page","at":[60,200],"text":"Шкаф","leader":[120,160]}
text {"view":"@page","at":[345,153],"text":"План"}
text {"view":"@page","at":[220,150],"text":"Выноска","leader":[219,270]}
text {"view":"@page","at":[210,175],"text":"Номер","leader":[120,165]}
text {"view":"@page","at":[260,180],"text":"Вид","leader":[350,155]}
text {"view":"@page","at":[180,195],"text":"Узел","leader":[199,240]}
text {"view":"@page","at":[315,265],"text":"Таблица","leader":[345,284]}
text {"view":"@page","at":[371,247],"text":"Позиция","leader":[384,284]}"#,
            )
            .unwrap();
        let key = |i: usize| rows[i]["id"].as_u64().unwrap();
        let id = key(5);
        let m = &s.model;
        let hits = paper_conflicts(m, id, "A3");
        use PaperObstacle::*;
        assert_eq!(
            hits.iter().map(|h| (h.id, h.obstacle)).collect::<Vec<_>>(),
            [
                (key(9), Schedule),
                (key(10), Diagram),
                (key(11), Elevation),
                (key(12), View),
                (key(13), LeaderDiagram),
                (key(17), LeaderNote(key(9)))
            ]
        );
        assert_eq!(paper_conflicts(m, id, "A2").len(), 5);
        let zones = PaperNeighbors::for_move(m, id, "A3", key(11));
        let Some(Element::Text(n)) = m.elements.get(key(11)) else { panic!() };
        let preview = |by, hold| zones.moved_note(m, id, "A3", n, by, hold).unwrap().issue.map(|h| h.0);
        assert_eq!(preview(P2(0., 0.), true), Some(Elevation));
        assert_eq!(preview(P2(155., 0.), true), Some(OnLeader(key(13))));
        assert_eq!(preview(P2(192., 0.), true), None);
        assert_eq!(preview(P2(192., 0.), false), None);
        assert_eq!(preview(P2(160., 40.), true), Some(Diagram));
        assert_eq!(preview(P2(280., 84.), true), Some(Schedule));
        assert_eq!(preview(P2(230., -160.), true), Some(Stamp));
        assert_eq!(preview(P2(360., 0.), true), Some(Frame));
        assert_eq!(n.at, P2(60., 200.));
        assert_eq!(n.leader, Some(P2(120., 160.)));
    }

    #[test]
    fn mixed_paper_keeps_the_gap_free_and_targets_the_movable_object() {
        let mut s = Session::new();
        let mut template = json!(crate::titleblock::form3::template());
        template["name"] = json!("СПДС");
        s.execute("title_block", &template).unwrap();
        let rows = s
            .script(
                r#"@rack = component {"family":"Rack","at":[1000,500]}
rack_insert {"cabinet":"@rack","family":"Rack UPS","slot":5}
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[1500,0]}
electrical_line {"source":"@a","devices":["@b"]}
@page = sheet {"name":"Состав","size":"A2","title_block":"СПДС"}
rack_elevation {"cabinet":"@rack","sheet":"@page","at":[30,280]}
electrical_node {"name":"Узел","devices":["@a","@b"],"view":100000,"at":[1000,700],"detail_sheet":"@page","detail_at":[185,250]}
place {"sheet":"@page","view":100000,"at":[350,265],"scale":200}"#,
            )
            .unwrap();
        let key = |i: usize| rows[i]["id"].as_u64().unwrap();
        let (rack, sheet, node, vp) = (key(0), key(5), key(7), key(8));
        let m = &s.model;
        let details = |format| paper_conflicts(m, sheet, format).into_iter().map(|h| (h.id, h.obstacle)).collect::<Vec<_>>();
        assert_eq!(details("A2"), vec![]);
        assert_eq!(details("A3"), vec![(vp, PaperObstacle::Schedule)]);
        let ink = crate::low_voltage::nodes::detail_preview(m, node).unwrap();
        let drag = PaperNeighbors::for_move(m, sheet, "A3", vp);
        let check = |dx, dy| drag.moved_view(m, sheet, "A3", vp, P2(dx, dy)).unwrap().1.map(|h| h.0);
        assert_eq!(check(0., 0.), Some(PaperObstacle::Schedule));
        assert_eq!(check(-110., -30.), Some(PaperObstacle::Diagram));
        assert_eq!(check(-240., -60.), Some(PaperObstacle::Elevation));
        assert_eq!(check(-20., -115.), None);
        let near = PaperNeighbors::for_move(m, sheet, "A3", node);
        for (at, reason) in
            [(P2(100., 200.), PaperObstacle::Elevation), (P2(210., 289.), PaperObstacle::Schedule), (P2(246., 260.), PaperObstacle::View)]
        {
            assert_eq!(near.diagram_hit(&ink, at).map(|h| h.0), Some(reason), "{at:?}");
        }
        assert!(near.diagram_hit(&ink, P2(185., 250.)).is_none());
        let neighbors = PaperNeighbors::for_move(m, sheet, "A2", rack);
        let plan = LayoutPlan::new(m, m.sheet(sheet).unwrap());
        for (x, kind) in [(175., PaperObstacle::Diagram), (320., PaperObstacle::View)] {
            let (v, _) = rack_placements(m, sheet, "A2", &plan, Some((rack, P2(x, 280.))))[0];
            assert_eq!(neighbors.rack_hit(&v).unwrap().0, kind);
        }
        s.execute("electrical_node", &json!({"id":node,"detail_sheet":sheet,"detail_at":[100,200]})).unwrap();
        let hit = paper_conflicts(&s.model, sheet, "A2");
        assert_eq!((hit[0].id, hit[0].obstacle), (node, PaperObstacle::Elevation));
        s.execute("rack_elevation", &json!({"cabinet":rack,"sheet":sheet,"at":[320,280]})).unwrap();
        let hits = paper_conflicts(&s.model, sheet, "A2");
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].id, hits[0].obstacle), (rack, PaperObstacle::View));
    }

    #[test]
    fn rack_table_follows_paper_and_clearance_is_checked_without_moving_equipment() {
        let mut s = Session::new();
        let mut template = json!(crate::titleblock::form3::template());
        template["name"] = json!("СПДС");
        s.execute("title_block", &template).unwrap();
        let rows = s
            .script(
                r#"@rack = component {"family":"Rack","at":[1000,500]}
rack_insert {"cabinet":"@rack","family":"Rack UPS","slot":5}
@page = sheet {"name":"Фасад","size":"A2","title_block":"СПДС"}
rack_elevation {"cabinet":"@rack","sheet":"@page","at":[210,280]}"#,
            )
            .unwrap();
        let id = rows[0]["id"].as_u64().unwrap();
        let sheet = rows[2]["id"].as_u64().unwrap();
        let before = s.model.clone();
        assert!(paper_conflicts(&before, sheet, "A2").is_empty());
        let preview = preview_form3_format(&before, sheet, "A3", Language::Russian).unwrap();
        assert_eq!(preview.details.len(), 1);
        assert_eq!(preview.details[0].id, id);
        assert_eq!(preview.details[0].obstacle, PaperObstacle::Schedule);
        let layout = crate::low_voltage::rack::sheet::LayoutPlan::new(&before, before.sheet(sheet).unwrap());
        let propose = |at| rack_placements(&before, sheet, "A3", &layout, Some((id, at)))[0];
        assert_eq!(propose(P2(140., 240.)).1.unwrap().obstacle, PaperObstacle::Stamp);
        assert_eq!(propose(P2(15., 270.)).1.unwrap().obstacle, PaperObstacle::Frame);
        let (good, hit) = propose(P2(40., 265.));
        assert!(hit.is_none());
        assert_eq!(good.table.unwrap(), [325., 274.5, 413., 290.]);
        assert_eq!(s.model, before);
        s.execute("rack_elevation", &json!({"cabinet":id,"sheet":sheet,"at":[40,265]})).unwrap();
        s.execute("modify", &json!({"id":sheet,"size":"A3"})).unwrap();
        assert!(paper_conflicts(&s.model, sheet, "A3").is_empty());
        let d = crate::sheet::draw(&s.model, sheet).unwrap();
        for (prim, owner) in d.prims.iter().zip(&d.owners) {
            if *owner == Some(id) {
                for pt in prim.points() {
                    let P2(x, y) = d.view.mm(pt);
                    assert!(
                        [good.face, good.table.unwrap()]
                            .iter()
                            .any(|b| inside([x, y, x, y], [b[0] - 0.01, b[1] - 0.01, b[2] + 0.01, b[3] + 0.01])),
                        "{x}, {y}"
                    );
                }
            }
        }
        assert_eq!(s.model.elements.get(id), before.elements.get(id));
        let ups = rows[1]["device"].as_u64().unwrap();
        assert_eq!(s.model.elements.get(ups), before.elements.get(ups));
    }
    #[test]
    fn compact_node_checks_printed_extents_without_changing_the_plan_or_the_source_sheet() {
        let mut s = Session::new();
        let mut params = json!(crate::titleblock::form3::template());
        params["name"] = json!("СПДС");
        s.execute("title_block", &params).unwrap();
        let rows = s
            .script(
                r#"@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[1500,0]}
electrical_line {"source":"@a","devices":["@b"]}
@sheet = sheet {"name":"Схема","size":"A2","title_block":"СПДС"}
electrical_node {"name":"ШТК1","devices":["@a","@b"],"view":100000,"at":[1000,700],"detail_sheet":"@sheet","detail_at":[190,75]}"#,
            )
            .unwrap();
        let sheet = rows[3]["id"].as_u64().unwrap();
        let node = rows[4]["id"].as_u64().unwrap();
        let before = s.model.clone();
        let old = paper_conflicts(&before, sheet, "A3");
        assert_eq!(old.len(), 1);
        assert_eq!((old[0].id, old[0].obstacle), (node, PaperObstacle::Stamp));
        assert!((49. ..61.).contains(&old[0].at.1));
        assert!(paper_conflicts(&before, sheet, "A2").is_empty());
        let check = preview_form3_format(&before, sheet, "A3", Language::Russian).unwrap();
        assert_eq!(check.details, old);
        assert!(check.centred.is_none());
        let ink = crate::low_voltage::nodes::detail_preview(&before, node).unwrap();
        let placed = super::super::draw(&before, sheet).unwrap();
        let parts: Vec<_> = placed.parts.iter().zip(&placed.owners).filter_map(|(part, id)| (*id == Some(node)).then_some(*part)).collect();
        assert!(ink.parts.contains(&render::Part::Text));
        assert_eq!(parts, ink.parts);
        assert_eq!(node_obstacle(&before, sheet, "A3", &ink, P2(190., 75.)).unwrap().0, PaperObstacle::Stamp);
        assert_eq!(node_obstacle(&before, sheet, "A3", &ink, P2(300., 150.)).unwrap().0, PaperObstacle::Frame);
        assert!(node_obstacle(&before, sheet, "A3", &ink, P2(45., 150.)).is_none());
        assert_eq!(s.model, before);
        s.execute("electrical_node", &json!({"id":node,"detail_sheet":sheet,"detail_at":[300,150]})).unwrap();
        assert_eq!(paper_conflicts(&s.model, sheet, "A3")[0].obstacle, PaperObstacle::Frame);
        assert_eq!(s.model.anchor(node), before.anchor(node));
        s.execute("electrical_node", &json!({"id":node,"detail_sheet":sheet,"detail_at":[45,150]})).unwrap();
        s.execute("modify", &json!({"id":sheet,"size":"A3"})).unwrap();
        assert!(paper_conflicts(&s.model, sheet, "A3").is_empty());
        assert_eq!(s.model.anchor(node), before.anchor(node));
    }

    #[test]
    fn sheet_ink_tracks_text_leaders_and_line_segments_on_the_target_format() {
        let mut s = Session::new();
        let mut params = json!(crate::titleblock::form3::template());
        params["name"] = json!("СПДС");
        s.execute("title_block", &params).unwrap();
        s.script(
            r#"sheet {"name":"План","size":"A2","title_block":"СПДС"}
text {"view":"A101","at":[404,100],"text":"Условные обозначения"}
text {"view":"A101","at":[188,120],"leader":[260,40],"text":"Примечание"}
detail_line {"view":"A101","points":[[180,50],[280,50]]}
detail_line {"view":"A101","points":[[180,30],[280,130]]}
text {"view":"A101","at":[150,170],"text":"В пределах поля"}
text {"view":"Level 1","at":[500,150],"text":"Марка плана"}"#,
        )
        .unwrap();
        let id = s.model.sheets()[0];
        let ids = s.model.on_sheet(id);
        let old = s.model.clone();
        let hits = paper_conflicts(&s.model, id, "A3");
        let kinds: Vec<_> = hits.iter().map(|h| (h.id, h.obstacle)).collect();
        assert_eq!(kinds, [(ids[0], PaperObstacle::Frame), (ids[1], PaperObstacle::Stamp), (ids[2], PaperObstacle::Stamp)]);
        assert!(hits[0].at.0 > 414.);
        assert!(paper_conflicts(&s.model, id, "A2").is_empty());
        assert_eq!(preview_form3_format(&s.model, id, "A3", Language::Russian).unwrap().details, hits);
        assert_eq!(s.model, old);
    }
}
