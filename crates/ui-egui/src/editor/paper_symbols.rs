//! Mouse tools for the paper plan of an annotation family.
use std::collections::BTreeSet;

use bimcraft_core::family::Expr;
use bimcraft_core::family::annotation::{PaperMark, marks_indexed};
use bimcraft_core::geom::{self, P2};
use bimcraft_core::render::View;
use bimcraft_core::snap::{self, Reach};
use bimcraft_core::walls::{Axis, sweep_through};
use egui::{Key, Painter, PointerButton, Pos2, Rect, Response, Stroke, StrokeKind, Vec2};

use super::{FamilyEditor, Part, SymbolText};
use crate::lang::t;
use crate::style::pal;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Line,
    Arc,
    Fill,
    Text,
    Label,
    Dot,
}

pub(super) struct Drawing {
    tool: Tool,
    points: Vec<P2>,
}

#[derive(Clone, Copy)]
enum Grip {
    Vertex { ring: usize, point: usize },
    Arc(usize),
}

pub(super) struct Drag {
    grip: Option<(Grip, P2)>,
    from: Pos2,
    view: View,
    originals: Vec<(usize, SymbolText)>,
}

fn paper_bounds(mark: &PaperMark) -> Option<[P2; 2]> {
    let extent = |points: &[P2]| {
        let first = *points.first()?;
        Some(points.iter().fold([first, first], |[a, b], p| [P2(a.0.min(p.0), a.1.min(p.1)), P2(b.0.max(p.0), b.1.max(p.1))]))
    };
    match mark {
        PaperMark::Line { pts, .. } => extent(pts),
        PaperMark::Fill { rings, .. } => extent(rings.first()?),
        PaperMark::Dot { centre, radius } => {
            let d = P2(*radius, *radius);
            Some([*centre - d, *centre + d])
        }
        PaperMark::Label { at, .. } => Some([*at, *at]),
    }
}

fn shift(expression: &Expr, delta: f64) -> Expr {
    if delta.abs() <= 1e-9 {
        return expression.clone();
    }
    match expression {
        Expr::Number(value) => Expr::Number(value + delta),
        Expr::Formula(formula) => Expr::Formula(format!("({formula}) + {delta}")),
    }
}

fn shift_point(point: &mut [Expr; 2], delta: P2) {
    point[0] = shift(&point[0], delta.0);
    point[1] = shift(&point[1], delta.1);
}

fn arc_grips(symbol: &SymbolText) -> Option<[P2; 3]> {
    let parse = |s: &str| s.trim().parse::<f64>().ok().filter(|n| n.is_finite());
    let centre = P2(parse(&symbol.centre[0])?, parse(&symbol.centre[1])?);
    let radius = parse(&symbol.radius)?;
    let (from, to) = (parse(&symbol.from)?, parse(&symbol.to)?);
    if radius <= 0.0 || (to - from).abs() >= 360.0 {
        return None;
    }
    Some([from, to, (from + to) / 2.0].map(|deg| centre + bimcraft_core::model::heading(deg) * radius))
}

fn grips(symbol: &SymbolText, mark: &PaperMark) -> Vec<(Grip, P2)> {
    let vertices =
        |ring: usize, points: &[P2]| points.iter().enumerate().map(|(point, p)| (Grip::Vertex { ring, point }, *p)).collect::<Vec<_>>();
    match mark {
        PaperMark::Line { pts, .. } if symbol.part == Part::Line => vertices(0, pts),
        PaperMark::Line { .. } => arc_grips(symbol).into_iter().flatten().enumerate().map(|(i, p)| (Grip::Arc(i), p)).collect(),
        PaperMark::Fill { rings, .. } => rings.iter().enumerate().flat_map(|(ring, pts)| vertices(ring, pts)).collect(),
        _ => Vec::new(),
    }
}

fn moved(original: &SymbolText, grip: Option<Grip>, delta: P2) -> Option<SymbolText> {
    let mut symbol = original.clone();
    match grip {
        Some(Grip::Arc(index)) => {
            let mut points = arc_grips(original)?;
            let point = points.get_mut(index)?;
            *point = *point + delta;
            let changed = place(&Drawing { tool: Tool::Arc, points: points.to_vec() }).ok()?;
            (symbol.centre, symbol.radius, symbol.from, symbol.to) = (changed.centre, changed.radius, changed.from, changed.to);
        }
        _ if matches!(symbol.part, Part::Line | Part::Fill) => {
            let mut rings = symbol.line.split("\n\n").map(super::text_profile).collect::<Result<Vec<_>, _>>().ok()?;
            if let Some(Grip::Vertex { ring, point }) = grip {
                shift_point(rings.get_mut(ring)?.get_mut(point)?, delta);
            } else {
                for point in rings.iter_mut().flatten() {
                    shift_point(point, delta);
                }
            }
            symbol.line = rings.iter().map(|ring| super::profile_text(ring)).collect::<Vec<_>>().join("\n\n");
        }
        _ => {
            let mut centre = symbol.centre.each_ref().map(|s| super::text_expr(s));
            shift_point(&mut centre, delta);
            symbol.centre = centre.each_ref().map(super::expr_text);
        }
    }
    Some(symbol)
}

fn path(points: &[P2]) -> String {
    points.iter().map(|p| format!("{}, {}", p.0, p.1)).collect::<Vec<_>>().join("\n")
}

fn edges(points: &[P2]) -> impl Iterator<Item = (P2, P2)> + '_ {
    points.windows(2).map(|p| (p[0], p[1]))
}

fn mark_edges(mark: &PaperMark) -> Vec<(P2, P2)> {
    match mark {
        PaperMark::Line { pts, .. } => edges(pts).collect(),
        PaperMark::Fill { rings, .. } => {
            rings.iter().flat_map(|r| edges(r).chain(r.first().zip(r.last()).map(|(first, last)| (*last, *first)))).collect()
        }
        _ => Vec::new(),
    }
}

fn crosses(mark: &PaperMark, rect: Rect, screen: &impl Fn(P2) -> Pos2, local: &impl Fn(Pos2) -> P2, scale: f64) -> bool {
    if mark_edges(mark).into_iter().any(|(a, b)| {
        let (a, b) = (screen(a), screen(b));
        let dir = (b - a).normalized();
        rect.contains(a) || rect.contains(b) || (dir != Vec2::ZERO && rect.intersects_ray(a, dir) && rect.intersects_ray(b, -dir))
    }) {
        return true;
    }
    match mark {
        PaperMark::Dot { centre, radius } => {
            let q = screen(*centre);
            let nearest = Pos2::new(q.x.clamp(rect.min.x, rect.max.x), q.y.clamp(rect.min.y, rect.max.y));
            f64::from(q.distance(nearest)) <= *radius * scale
        }
        PaperMark::Label { at, .. } => rect.contains(screen(*at)),
        PaperMark::Fill { .. } => hit(mark, local(rect.center()), 0.0),
        PaperMark::Line { .. } => false,
    }
}

fn hit(mark: &PaperMark, at: P2, reach: f64) -> bool {
    if mark_edges(mark).into_iter().any(|(a, b)| geom::dist_to_segment(at, a, b) <= reach) {
        return true;
    }
    match mark {
        PaperMark::Dot { centre, radius } => centre.dist(at) <= radius + reach,
        PaperMark::Label { at: origin, .. } => origin.dist(at) <= reach,
        PaperMark::Fill { rings, .. } => {
            rings.first().is_some_and(|r| geom::contains(r, at)) && !rings.iter().skip(1).any(|r| geom::contains(r, at))
        }
        PaperMark::Line { .. } => false,
    }
}

fn pick(marks: &[(usize, PaperMark)], at: P2, reach: f64) -> Option<usize> {
    marks
        .iter()
        .rev()
        .filter(|(_, m)| !matches!(m, PaperMark::Fill { .. }))
        .chain(marks.iter().rev().filter(|(_, m)| matches!(m, PaperMark::Fill { .. })))
        .find(|(_, m)| hit(m, at, reach))
        .map(|(index, _)| *index)
}

fn arc(start: P2, end: P2, through: P2) -> Axis {
    Axis::new(start, end, sweep_through(start, through, end))
}

fn place(draw: &Drawing) -> Result<SymbolText, &'static str> {
    let points = &draw.points;
    let symbol = match draw.tool {
        Tool::Line if points.len() >= 2 => SymbolText { line: path(points), ..SymbolText::blank(Part::Line) },
        Tool::Fill if points.len() >= 3 && geom::area(points).abs() > 1e-9 => {
            SymbolText { line: path(points), ..SymbolText::blank(Part::Fill) }
        }
        Tool::Arc => {
            let [start, end, through] = points.as_slice() else {
                return Err("Pick the arc's start, end and a point on it.");
            };
            let Some((centre, radius, from, sweep)) = arc(*start, *end, *through).arc() else {
                return Err("The arc needs three points off a straight line.");
            };
            SymbolText {
                centre: [centre.0.to_string(), centre.1.to_string()],
                radius: radius.to_string(),
                from: from.to_degrees().to_string(),
                to: (from + sweep).to_degrees().to_string(),
                ..SymbolText::blank(Part::Arc)
            }
        }
        Tool::Text | Tool::Label | Tool::Dot => {
            let Some(&at) = points.first() else {
                return Err("Pick where the symbol goes.");
            };
            let (part, size) = if draw.tool == Tool::Dot { (Part::Dot, "0.35") } else { (Part::Text, "2.5") };
            SymbolText {
                centre: [at.0.to_string(), at.1.to_string()],
                radius: size.into(),
                value: if draw.tool == Tool::Label { String::new() } else { t("Text").into() },
                ..SymbolText::blank(part)
            }
        }
        Tool::Line => return Err("A line needs two distinct points."),
        Tool::Fill => return Err("A filled region needs three points and an area."),
    };
    Ok(symbol)
}

impl FamilyEditor {
    pub(super) fn paper_selected(&self) -> BTreeSet<usize> {
        self.selected_symbol().into_iter().chain(self.views.paper_selection.iter().copied()).filter(|i| *i < self.symbols.len()).collect()
    }

    fn select_paper(&mut self, mut ids: BTreeSet<usize>) {
        self.let_everything_go();
        self.symbol = ids.pop_first();
        self.views.paper_selection = ids;
    }

    pub(super) fn copy_paper_selection(&mut self) {
        self.views.paper_drawing = None;
        self.views.paper_copy = Some(None);
    }

    fn copy_paper_by(&mut self, by: P2) {
        let mut new = BTreeSet::new();
        for index in self.paper_selected() {
            if let Some(mut copied) = moved(&self.symbols[index], None, by) {
                copied.ident = Default::default();
                new.insert(self.symbols.len());
                self.symbols.push(copied);
            }
        }
        self.select_paper(new);
    }

    pub(super) fn draw_paper_symbol(&mut self, tool: Tool) {
        self.let_everything_go();
        self.views.paper_copy = None;
        self.views.paper_drawing = Some(Drawing { tool, points: Vec::new() });
    }

    /// The stage already drew the symbols with the project renderer. Overlay the current tool and handle its clicks.
    pub(super) fn paper_symbols(&mut self, response: &Response, painter: &Painter, view: View, origin: Pos2) -> Option<String> {
        let family = self.family().ok()?;
        let marks = marks_indexed(&family, &self.values()).ok()?;
        let screen = |p| {
            let (x, y) = view.px(p);
            origin + Vec2::new(x, y)
        };
        let local = |p: Pos2| view.mm((p.x - origin.x, p.y - origin.y));
        let reach = f64::from(crate::canvas::PICK) / view.scale;
        let stroke = Stroke::new(1.5, pal().accent);
        if let Some(start) = self.views.paper_copy {
            if let (Some(a), Some(b)) = (start, response.hover_pos()) {
                painter.line_segment([screen(a), b], stroke);
            }
            if response.clicked()
                && let Some(q) = response.interact_pointer_pos().map(local)
            {
                let segments = marks.iter().flat_map(|(_, m)| mark_edges(m)).collect::<Vec<_>>();
                let points: Vec<P2> = start.into_iter().collect();
                let q = snap::among(
                    &[],
                    &segments,
                    &[],
                    q,
                    Reach { point: crate::canvas::SNAP / view.scale, line: reach },
                    &points,
                    response.ctx.input(|i| i.modifiers.shift),
                    &self.snaps,
                )
                .at;
                if let Some(a) = start {
                    self.views.paper_copy = None;
                    self.copy_paper_by(q - a);
                } else {
                    self.views.paper_copy = Some(Some(q));
                }
            }
            return None;
        }
        let Some(mut draw) = self.views.paper_drawing.take() else {
            let selected = marks.iter().find(|(i, _)| self.selected_symbol() == Some(*i));
            let mut picked = self.paper_selected();
            let nodes =
                if picked.len() == 1 { selected.map_or_else(Vec::new, |(i, mark)| grips(&self.symbols[*i], mark)) } else { Vec::new() };
            if response.drag_started_by(PointerButton::Primary)
                && let Some(from) = response.ctx.input(|i| i.pointer.press_origin())
            {
                let q = local(from);
                let grip =
                    nodes.iter().copied().filter(|(_, p)| p.dist(q) <= reach).min_by(|(_, a), (_, b)| a.dist(q).total_cmp(&b.dist(q)));
                let index = if grip.is_some() { self.selected_symbol() } else { pick(&marks, q, reach) };
                if let Some(index) = index {
                    if !picked.contains(&index) {
                        self.select_symbol(index);
                        picked = BTreeSet::from([index]);
                    }
                    let originals = picked.iter().map(|&i| (i, self.symbols[i].clone())).collect();
                    self.views.paper_drag = Some(Drag { grip, from, view, originals });
                } else {
                    self.views.paper_box = Some(from);
                }
            }
            if let Some(drag) = &self.views.paper_drag
                && let Some(to) = response.interact_pointer_pos()
            {
                let delta = to - drag.from;
                let d = drag.view.mm((delta.x, delta.y)) - drag.view.mm((0.0, 0.0));
                let d = if let Some((_, from)) = drag.grip {
                    let segments = marks.iter().filter(|(i, _)| !picked.contains(i)).flat_map(|(_, m)| mark_edges(m)).collect::<Vec<_>>();
                    snap::among(
                        &[],
                        &segments,
                        &[],
                        from + d,
                        Reach { point: crate::canvas::SNAP / view.scale, line: reach },
                        &[from],
                        response.ctx.input(|i| i.modifiers.shift),
                        &self.snaps,
                    )
                    .at - from
                } else {
                    d
                };
                for (index, original) in &drag.originals {
                    if let Some(symbol) = moved(original, drag.grip.map(|(grip, _)| grip), d)
                        && let Some(old) = self.symbols.get_mut(*index)
                    {
                        *old = symbol;
                    }
                }
                if drag.grip.is_some() && self.family().and_then(|f| marks_indexed(&f, &self.values())).is_err() {
                    for (index, original) in &drag.originals {
                        if let Some(old) = self.symbols.get_mut(*index) {
                            *old = original.clone();
                        }
                    }
                }
            }
            let stopped = response.drag_stopped_by(PointerButton::Primary);
            let additive = response.ctx.input(|i| i.modifiers.command);
            if let Some((from, to)) = self.views.paper_box.zip(response.interact_pointer_pos()) {
                let area = Rect::from_two_pos(from, to);
                painter.rect_stroke(area, 0.0, stroke, StrokeKind::Inside);
                if stopped {
                    let inside = from.x <= to.x;
                    let mut boxed = if additive { picked.clone() } else { BTreeSet::new() };
                    boxed.extend(marks.iter().filter_map(|(i, mark)| {
                        let [lo, hi] = paper_bounds(mark)?;
                        let b = Rect::from_two_pos(screen(lo), screen(hi));
                        (if inside { area.contains_rect(b) } else { crosses(mark, area, &screen, &local, view.scale) }).then_some(*i)
                    }));
                    self.select_paper(boxed);
                }
            }
            if stopped {
                self.views.paper_drag = None;
                self.views.paper_box = None;
            }
            if response.clicked()
                && let Some(q) = response.interact_pointer_pos().map(local)
            {
                if let Some(i) = pick(&marks, q, reach) {
                    if additive {
                        if !picked.remove(&i) {
                            picked.insert(i);
                        }
                        self.select_paper(picked);
                    } else {
                        self.select_symbol(i);
                    }
                } else {
                    self.let_everything_go();
                }
            }
            let picked = self.paper_selected();
            for (i, mark) in marks.iter().filter(|(i, _)| picked.contains(i)) {
                for (a, b) in mark_edges(mark) {
                    painter.line_segment([screen(a), screen(b)], stroke);
                }
                if picked.len() == 1 {
                    for (_, p) in grips(&self.symbols[*i], mark) {
                        painter.circle_filled(screen(p), 3.0, pal().accent);
                    }
                }
                match mark {
                    PaperMark::Dot { centre, radius } => {
                        painter.circle_stroke(screen(*centre), (*radius * view.scale) as f32 + 2.0, stroke);
                    }
                    PaperMark::Label { at, .. } => {
                        painter.circle_stroke(screen(*at), 4.0, stroke);
                    }
                    _ => {}
                }
            }
            return None;
        };
        let segments = marks.iter().flat_map(|(_, m)| mark_edges(m)).collect::<Vec<_>>();
        let snapped = |q, points: &[P2]| {
            snap::among(
                &[],
                &segments,
                &[],
                q,
                Reach { point: crate::canvas::SNAP / view.scale, line: reach },
                points,
                response.ctx.input(|i| i.modifiers.shift),
                &self.snaps,
            )
            .at
        };
        let q = response.hover_pos().map(|p| snapped(local(p), &draw.points));
        if let Some(q) = q {
            painter.circle_stroke(screen(q), 3.0, stroke);
            let mut preview = draw.points.clone();
            preview.push(q);
            if let (Tool::Arc, [start, end, through]) = (draw.tool, preview.as_slice()) {
                let a = arc(*start, *end, *through);
                let length = a.length();
                preview = (0..=24).map(|i| a.at(length * f64::from(i) / 24.0, 0.0)).collect();
            }
            for (a, b) in edges(&preview) {
                painter.line_segment([screen(a), screen(b)], stroke);
            }
            if draw.tool == Tool::Fill && preview.len() >= 3 {
                painter.line_segment([screen(q), screen(preview[0])], stroke);
            }
        }
        let click = (response.clicked() || response.double_clicked()).then(|| response.interact_pointer_pos()).flatten();
        let mut finish = response.ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
        if let Some(q) = click.map(|p| snapped(local(p), &draw.points)) {
            if draw.tool == Tool::Fill && draw.points.len() >= 3 && draw.points[0].dist(q) <= reach {
                finish = true;
            } else if draw.points.last().is_none_or(|p| p.dist(q) > 1e-9) {
                draw.points.push(q);
            }
            finish |= match draw.tool {
                Tool::Text | Tool::Label | Tool::Dot => true,
                Tool::Arc => draw.points.len() == 3,
                Tool::Line | Tool::Fill => response.double_clicked(),
            };
        }
        if finish {
            match place(&draw) {
                Ok(mut symbol) => {
                    if draw.tool == Tool::Label {
                        let parameter = family.parameters.first().map_or_else(|| t("Label").to_string(), |p| format!("{{{}}}", p.name));
                        symbol.value = parameter;
                    }
                    self.symbols.push(symbol);
                    self.select_symbol(self.symbols.len() - 1);
                    return None;
                }
                Err(e) => {
                    if draw.tool == Tool::Arc && draw.points.len() == 3 {
                        draw.points.pop();
                    }
                    self.views.paper_drawing = Some(draw);
                    return Some(t(e).to_string());
                }
            }
        }
        self.views.paper_drawing = Some(draw);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawing_tools_make_paper_geometry_and_reject_a_straight_arc() {
        let mut d = Drawing { tool: Tool::Arc, points: vec![P2(0.0, 0.0), P2(4.0, 0.0), P2(2.0, 0.0)] };
        assert!(place(&d).is_err());
        d.points[2] = P2(2.0, 2.0);
        let mark = place(&d).unwrap();
        assert_eq!(mark.part, Part::Arc);
        assert!((mark.radius.parse::<f64>().unwrap() - 2.0).abs() < 1e-9);
        d.tool = Tool::Fill;
        assert_eq!(place(&d).unwrap().line, "0, 0\n4, 0\n2, 2");
    }

    #[test]
    fn moving_a_grip_keeps_other_vertices_and_parameter_expressions() {
        let symbol = SymbolText { line: "Width, 0\n4, 0\n2, 2".into(), ..SymbolText::blank(Part::Line) };
        let mark = moved(&symbol, Some(Grip::Vertex { ring: 0, point: 0 }), P2(1.0, 2.0)).unwrap();
        assert_eq!(mark.line, "(Width) + 1, 2\n4, 0\n2, 2");
    }

    #[test]
    fn copying_and_deleting_a_group_preserves_the_original_symbols() {
        let mut ed = FamilyEditor::blank(bimcraft_core::family::Category::Annotation);
        ed.symbols.push(SymbolText::blank(Part::Dot));
        ed.symbols[0].ident = (17, bimcraft_core::ids::Guid::new());
        ed.symbols[1].ident = (18, bimcraft_core::ids::Guid::new());
        let original = ed.symbols.clone();
        ed.select_paper(BTreeSet::from([0, 1]));
        ed.copy_paper_by(P2(5.0, 0.0));
        assert_eq!(ed.paper_selected(), BTreeSet::from([2, 3]));
        assert!(ed.symbols[2..].iter().all(|s| s.ident == Default::default()));
        assert_eq!(ed.symbols[3].centre[0], "5");
        ed.delete_selected().unwrap();
        assert!(ed.symbols == original);
    }
}
