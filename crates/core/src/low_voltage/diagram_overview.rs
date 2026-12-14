//! Structural overview with floor bands, source symbols and quantities grouped by type.

use std::collections::{BTreeMap, BTreeSet};

use crate::ids::{Guid, Id};
use crate::model::{Element, Model};
use crate::render::{Drawing, Rgb, View};
use crate::rooms::Rooms;

use super::diagram_layout::{
    Band, Diagram, Row, check_effort, color_for_line, colored_stroke, natural_label, px, rectangle, stroke, symbol_at_size, text,
};
use super::spds;
use super::systems::DiagramPaper;

const INK: Rgb = Rgb(25, 25, 25);
const TOP: f32 = 12.0;
const BLOCK_X: f32 = 134.0;
const BLOCK_W: f32 = 132.0;

struct Block<'a> {
    row: &'a Row,
    room: Option<Id>,
    groups: Vec<PlottedGroup<'a>>,
}

struct PlottedGroup<'a> {
    id: Id,
    mark: Option<&'a str>,
    devices: Vec<Id>,
}

struct LeftDevice {
    id: Id,
    mark: String,
    room: String,
    lines: Vec<Id>,
    node: Option<(Id, String)>,
}

struct Strip<'a> {
    band: &'a Band,
    rows: Vec<Vec<Block<'a>>>,
    heads: Vec<&'a LeftDevice>,
    height: f32,
}

pub(super) fn draw(m: &Model, diagram: &Diagram, paper: DiagramPaper) -> Result<Vec<Drawing>, String> {
    let crate::geom::P2(width, height) = paper.size();
    let a4 = paper == DiagramPaper::A4;
    let field_bottom = height as f32 - 60.0;
    let right = width as f32 - 5.0;
    let lane_start = if a4 { 75.0 } else { 112.0 };
    let lane_width = if a4 { 7.0 } else { 16.0 };
    let block_x = if a4 { 84.0 } else { BLOCK_X };
    let block_w = if a4 { 83.0 } else { BLOCK_W };
    let label_width = if a4 { 21.0 } else { 37.0 };
    let multiline: BTreeMap<_, _> =
        diagram.bands.iter().flat_map(|band| &band.rows).fold(BTreeMap::<Id, usize>::new(), |mut counts, row| {
            *counts.entry(row.line).or_default() += 1;
            counts
        });
    let rooms = Rooms::new(m);
    let left = left_devices(m, diagram, &rooms);
    let head_pitch = if left.values().flatten().any(|head| !head.room.is_empty()) { 16.0 } else { 13.0 };
    let mut drawn: BTreeSet<_> = left.values().flatten().map(|entry| entry.id).collect();
    let mut layout: Vec<Vec<Strip<'_>>> = Vec::new();
    let mut page = Vec::new();
    let mut bottom = TOP;
    for band in &diagram.bands {
        let mut blocks = Vec::new();
        let mut rows: Vec<_> = band.rows.iter().collect();
        rows.sort_by_key(|row| multiline.get(&row.line).is_none_or(|count| *count <= 1));
        for row in rows {
            let mut by_room = BTreeMap::<Option<Id>, Vec<PlottedGroup<'_>>>::new();
            for group in &row.groups {
                let mut by_type = BTreeMap::<Option<Id>, PlottedGroup<'_>>::new();
                for (&id, mark) in group.ids.iter().zip(&group.marks).filter(|&(&id, _)| drawn.insert(id)) {
                    by_type
                        .entry(device_room(m, &rooms, id))
                        .or_insert_with(|| PlottedGroup { id, mark: mark.as_deref(), devices: Vec::new() })
                        .devices
                        .push(id);
                }
                for (room, group) in by_type {
                    by_room.entry(room).or_default().push(group);
                }
            }
            for (room, groups) in by_room {
                let mut remaining = groups.into_iter().peekable();
                while remaining.peek().is_some() {
                    blocks.push(Block {
                        row,
                        room,
                        groups: remaining.by_ref().take(usize::from(m.low_voltage_graphics.overview.groups_per_block)).collect(),
                    });
                }
            }
        }
        let heads = left.get(&band.level).map_or(&[][..], Vec::as_slice);
        let mut heads = heads.chunks(if a4 { 9 } else { 14.min(((field_bottom - TOP - 10.0) / head_pitch) as usize) }).peekable();
        let mut combinations = blocks.into_iter();
        let mut lines = Vec::new();
        loop {
            let pair: Vec<_> = combinations.by_ref().take(if a4 { 1 } else { 2 }).collect();
            if pair.is_empty() {
                break;
            }
            lines.push(pair);
        }
        let mut lines = lines.into_iter().peekable();
        let mut first = true;
        while first || lines.peek().is_some() || heads.peek().is_some() {
            let source = heads.next().unwrap_or_default();
            let mut strip = Strip { band, rows: Vec::new(), heads: source.iter().collect(), height: 0.0 };
            let head_height = 10.0 + source.len() as f32 * head_pitch;
            // Reserve the source column independently of the device counts.
            strip.height = head_height.max(26.0);
            let mut used = 8.0;
            while let Some(row) = lines.peek() {
                let height = row_height(row);
                if used + height > field_bottom - TOP {
                    break;
                }
                if let Some(row) = lines.next() {
                    strip.rows.push(row);
                }
                used += height;
            }
            strip.height = strip.height.max(used);
            if bottom + strip.height > field_bottom && !page.is_empty() {
                if layout.len() == 64 {
                    return Err("Electrical overview needs more than 64 sheets".into());
                }
                layout.push(std::mem::take(&mut page));
                bottom = TOP;
            }
            bottom += strip.height;
            page.push(strip);
            first = false;
        }
    }
    if !page.is_empty() {
        layout.push(page);
    }
    if layout.len() > 64 {
        return Err("Electrical overview needs more than 64 sheets".into());
    }
    let mut risers: Vec<_> = layout.iter().flatten().flat_map(|strip| strip.rows.iter().flatten()).map(|block| block.row.line).collect();
    risers.sort_unstable();
    risers.dedup();
    risers.sort_by(|&a, &b| natural_label(&line_name(m, a), &line_name(m, b)));
    let lanes = risers
        .iter()
        .enumerate()
        .map(|(i, &line)| (line, lane_start + lane_width * (i as f32) / risers.len() as f32))
        .collect::<BTreeMap<_, _>>();
    let (mut work, mut primitives, mut vertices) = (0, 0, 0);
    let mut drawings = Vec::new();
    for (i, strips) in layout.iter().enumerate() {
        let mut d = Drawing::new(View {
            scale: 5.0,
            cx: width / 2.0,
            cy: height / 2.0,
            width: (width * 5.0) as u32,
            height: (height * 5.0) as u32,
            angle: 0.0,
        });
        spds::frame(&mut d, m, "Структурная схема слаботочных систем", i + 1, layout.len(), paper);
        let mut y = TOP;
        let mut tracks = BTreeMap::<Id, Vec<f32>>::new();
        let mut taps = Vec::new();
        for strip in strips {
            d.own(None);
            stroke(&mut d, &[(20.0, y), (right, y)], false);
            stroke(&mut d, &[(36.0, y), (36.0, y + strip.height)], false);
            let name = &strip.band.name;
            let size = fit(&d, name, strip.height - 5.0, 2.6);
            d.text_turned(name, px(27.0, y + strip.height / 2.0), size * 5.0, -std::f32::consts::FRAC_PI_2, INK);

            let mut moved_heads = BTreeSet::new();
            let mut row_y = y + 7.0;
            for row in &strip.rows {
                for (column, block) in row.iter().enumerate() {
                    let x = block_x + column as f32 * (block_w + 8.0);
                    let center = row_y + 9.0;
                    let line = block.row.line;
                    let color = color_for_line(m, line);
                    if let Some(&x0) = lanes.get(&line) {
                        let takeoff = if column == 0 { center } else { row_y - 2.0 };
                        let end = if column == 0 { x } else { x - 3.0 };
                        taps.push((line, x0, end, takeoff));
                        tracks.entry(line).or_default().push(takeoff);
                        if column != 0 {
                            d.own(Some(line));
                            colored_stroke(&mut d, &[(end, takeoff), (end, center), (x, center)], false, color);
                        }
                    }
                    group(&mut d, m, block, (x, row_y, block_w), color, &mut work)?;
                    if row.len() == 1 && m.low_voltage_graphics.overview.inline_terminal {
                        inline_head(&mut d, m, block, (block_x, row_y, block_w, right), &strip.heads, &mut moved_heads, &mut work)?;
                    }
                }
                row_y += row_height(row);
            }
            let mut head_y = y + 13.0;
            for cluster in strip.heads.chunk_by(|a, b| a.node.is_some() && a.node == b.node) {
                if let Some((id, _)) = &cluster[0].node {
                    let positions: BTreeMap<_, _> =
                        cluster.iter().enumerate().map(|(i, head)| (head.id, head_y + i as f32 * head_pitch)).collect();
                    let links = super::nodes::overview_links(m, *id, &positions)?;
                    let count = links.len() as f32;
                    d.own(None);
                    for (i, (from, to, color)) in links.into_iter().enumerate() {
                        let x = 37.0 + 3.6 * (i as f32 + 0.5) / count;
                        colored_stroke(&mut d, &[(42.0, from), (x, from), (x, to), (42.0, to)], false, color);
                    }
                }
                for head in cluster {
                    if moved_heads.contains(&head.id) {
                        continue;
                    }
                    let main = head
                        .lines
                        .iter()
                        .copied()
                        .find(|id| multiline.get(id).is_some_and(|count| *count > 1))
                        .or_else(|| head.lines.first().copied());
                    let color = main.map_or_else(
                        || {
                            let [r, g, b] = m
                                .elements
                                .get(head.id)
                                .and_then(|element| match element {
                                    Element::Component(c) => c.systems.first().map(|s| s.color(m)),
                                    _ => None,
                                })
                                .unwrap_or([196, 25, 34]);
                            Rgb(r, g, b)
                        },
                        |id| color_for_line(m, id),
                    );
                    d.own(Some(head.id));
                    symbol_at_size(&mut d, m, head.id, (45.0, head_y), color, 7.0, &mut work)?;
                    d.own(None);
                    let size = fit(&d, &head.mark, label_width, 2.4);
                    text(&mut d, &head.mark, 52.0, head_y - 3.0, size, INK);
                    let label = super::nodes::device_name(m, head.id);
                    let size = fit(&d, label, label_width, 2.1);
                    text(&mut d, label, 52.0, head_y + 3.0, size, INK);
                    if !head.room.is_empty() {
                        let size = fit(&d, &head.room, label_width, 2.1);
                        text(&mut d, &head.room, 52.0, head_y + 6.4, size, INK);
                    }
                    let mut outputs = Vec::new();
                    let inputs = head.lines.iter().filter(|id| lanes.contains_key(id)).count();
                    let mut port = 0;
                    for line in &head.lines {
                        if let Some(&x) = lanes.get(line) {
                            let y = head_y + 4.0 * ((port as f32 + 0.5) / inputs as f32 - 0.5);
                            port += 1;
                            taps.push((*line, 48.5, x, y));
                            tracks.entry(*line).or_default().push(y);
                        } else if let Some(Element::ElectricalLine(output)) = m.elements.get(*line)
                            && !output.segments.is_empty()
                            && output.devices.is_empty()
                        {
                            outputs.push((*line, line_name(m, *line)));
                        }
                    }
                    if let Some((id, _)) = outputs.first() {
                        // Cable-only outputs have no field block. Keep their shared label at the port.
                        let color = color_for_line(m, *id);
                        let end = lane_start - 1.0;
                        d.own(Some(*id));
                        colored_stroke(&mut d, &[(45.0, head_y + 1.5), (end, head_y + 1.5)], false, color);
                        d.own(None);
                        outputs.sort_by(|a, b| natural_label(&a.1, &b.1));
                        let name = outputs.into_iter().map(|(_, name)| name).collect::<Vec<_>>().join(", ");
                        let size = fit(&d, &name, end - 54.0, 1.8);
                        text(&mut d, &name, 52.0, head_y - 6.5, size, color);
                    }
                    head_y += head_pitch;
                }
            }
            y += strip.height;
        }
        d.own(None);
        stroke(&mut d, &[(20.0, y), (right, y)], false);
        let spans: Vec<_> = tracks
            .iter()
            .filter_map(|(id, ys)| {
                let x = *lanes.get(id)?;
                let a = ys.iter().copied().reduce(f32::min)?;
                let b = ys.iter().copied().reduce(f32::max)?;
                Some((*id, x, a, b))
            })
            .collect();
        for &(line, x, a, b) in &spans {
            d.own(Some(line));
            colored_stroke(&mut d, &[(x, a), (x, b)], false, color_for_line(m, line));
        }
        for (line, a, b, y) in taps {
            d.own(Some(line));
            let mut crossings: Vec<_> = spans
                .iter()
                .filter_map(|&(other, x, top, bottom)| (other != line && a < x && x < b && top <= y && y <= bottom).then_some(x))
                .collect();
            crossings.sort_by(f32::total_cmp);
            let color = color_for_line(m, line);
            let mut from = a;
            for to in crossings {
                colored_stroke(&mut d, &[(from, y), (to - 0.6, y)], false, color);
                from = to + 0.6;
            }
            colored_stroke(&mut d, &[(from, y), (b, y)], false, color);
        }
        super::diagram_layout::foreground_symbols(&mut d, m);
        check_effort(&d, &mut primitives, &mut vertices)?;
        drawings.push(d);
    }
    Ok(drawings)
}

fn device_room(m: &Model, rooms: &Rooms<'_>, id: Id) -> Option<Id> {
    let Some(Element::Component(component)) = m.elements.get(id) else { return None };
    rooms.component(component)
}

fn room_label(m: &Model, room: Option<Id>) -> String {
    let Some(Element::Room(room)) = room.and_then(|id| m.elements.get(id)) else { return String::new() };
    let name = room.name.split_whitespace().collect::<Vec<_>>().join(" ");
    if room.number.trim().is_empty() { name } else { format!("Пом. {} {name}", room.number.trim()).trim_end().to_owned() }
}

fn left_devices(m: &Model, diagram: &Diagram, rooms: &Rooms<'_>) -> BTreeMap<Guid, Vec<LeftDevice>> {
    let mut all = BTreeMap::<Id, (Guid, LeftDevice)>::new();
    for head in &diagram.heads {
        let room = room_label(m, device_room(m, rooms, head.id));
        all.insert(head.id, (head.level, LeftDevice { id: head.id, mark: head.mark.clone(), room, lines: head.lines.clone(), node: None }));
    }
    let mut candidates = BTreeMap::new();
    for band in &diagram.bands {
        for row in &band.rows {
            for group in &row.groups {
                for (&id, mark) in group.ids.iter().zip(&group.marks) {
                    candidates.entry(id).or_insert((band.level, mark));
                    if let Some((_, head)) = all.get_mut(&id)
                        && !head.lines.contains(&row.line)
                    {
                        head.lines.push(row.line);
                    }
                }
            }
        }
    }
    let mut left = BTreeMap::<Guid, Vec<LeftDevice>>::new();
    for (&node_id, e) in &m.elements {
        let Element::ElectricalNode(node) = e else { continue };
        for member in &node.devices {
            let Some(id) = m.elements.id(*member) else { continue };
            let value = all.remove(&id).or_else(|| {
                let &(level, mark) = candidates.get(&id)?;
                let room = room_label(m, device_room(m, rooms, id));
                Some((level, LeftDevice { id, mark: mark.clone().unwrap_or_else(|| id.to_string()), room, lines: Vec::new(), node: None }))
            });
            if let Some((level, mut device)) = value {
                candidates.remove(&id);
                device.node = Some((node_id, node.name.clone()));
                left.entry(level).or_default().push(device);
            }
        }
    }
    for (level, device) in all.into_values() {
        left.entry(level).or_default().push(device);
    }
    left
}

fn row_height(blocks: &[Block<'_>]) -> f32 {
    20.0 + 4.0 * blocks.iter().map(|block| block.groups.len()).max().unwrap_or(0) as f32
}

fn line_name(m: &Model, id: Id) -> String {
    match m.elements.get(id) {
        Some(Element::ElectricalLine(line)) if !line.mark_prefix.is_empty() => line.mark_prefix.clone(),
        _ => id.to_string(),
    }
}

fn fit(d: &Drawing, value: &str, max: f32, size: f32) -> f32 {
    let width = d.text_width(value, size * 5.0) / 5.0;
    if width > max { size * max / width } else { size }
}

fn inline_head(
    d: &mut Drawing,
    m: &Model,
    block: &Block<'_>,
    (block_x, top, block_w, right): (f32, f32, f32, f32),
    heads: &[&LeftDevice],
    moved: &mut BTreeSet<Id>,
    work: &mut usize,
) -> Result<(), String> {
    let Some(Element::ElectricalLine(line)) = m.elements.get(block.row.line) else { return Ok(()) };
    for branch in &line.branches {
        let Some(parent) = m.elements.id(branch.from) else { continue };
        if !block.groups.iter().any(|group| group.devices.contains(&parent)) {
            continue;
        }
        let [device] = branch.devices.as_slice() else { continue };
        let Some(id) = m.elements.id(*device) else { continue };
        let Some(head) = heads.iter().find(|head| head.id == id && head.node.is_none()) else { continue };
        let mut outputs: Vec<_> = head
            .lines
            .iter()
            .filter_map(|&id| match m.elements.get(id) {
                Some(Element::ElectricalLine(other))
                    if other.source == *device && other.devices.is_empty() && !other.segments.is_empty() =>
                {
                    Some((id, other))
                }
                _ => None,
            })
            .collect();
        if outputs.is_empty() || !moved.insert(id) {
            continue;
        }
        outputs.sort_by(|(a, _), (b, _)| natural_label(&line_name(m, *a), &line_name(m, *b)));
        let y = top + 9.0;
        let x = (block_x + block_w + 24.0).min(right - 28.0);
        // The overview aggregates the field devices into one row. Place its terminal relay inline.
        let last = group_symbol_x(block_x, block_w, block.groups.len() - 1, block.groups.len());
        d.own(Some(block.row.line));
        colored_stroke(d, &[(last, y), (x, y)], false, color_for_line(m, block.row.line));
        d.own(Some(id));
        symbol_at_size(d, m, id, (x, y), Rgb(28, 93, 164), 7.0, work)?;
        d.own(None);
        text(d, &head.mark, x - 4.0, y - 5.0, 2.4, INK);
        text(d, super::nodes::device_name(m, id), x - 4.0, y + 6.0, 2.2, INK);
        if !head.room.is_empty() {
            text(d, &head.room, x - 4.0, y + 9.3, fit(d, &head.room, right - x + 2.0, 2.0), INK);
        }
        let label = outputs.iter().map(|(id, _)| line_name(m, *id)).collect::<Vec<_>>().join(", ");
        let output_color = color_for_line(m, outputs[0].0);
        colored_stroke(d, &[(x, y), (x + 23.0, y)], false, output_color);
        text(d, &label, x + 5.0, y - 2.0, fit(d, &label, right - x - 7.0, 2.2), output_color);
        let purposes: BTreeSet<_> = outputs
            .iter()
            .flat_map(|(_, line)| &line.terminals)
            .filter_map(|guid| match m.elements.get(*guid) {
                Some(Element::ElectricalTerminal(terminal)) if terminal.device == *device && !terminal.purpose.trim().is_empty() => {
                    Some(terminal.purpose.trim())
                }
                _ => None,
            })
            .collect();
        if let Some(purpose) = purposes.first().filter(|_| purposes.len() == 1) {
            let max_width = right - x - 7.0;
            let mut lines = vec![String::new()];
            for word in purpose.split_whitespace() {
                let current = lines.len() - 1;
                let candidate = if lines[current].is_empty() { word.to_owned() } else { format!("{} {word}", lines[current]) };
                if current < 2 && !lines[current].is_empty() && d.text_width(&candidate, 11.0) > max_width * 5.0 {
                    lines.push(word.to_owned());
                } else {
                    lines[current] = candidate;
                }
            }
            for (i, line) in lines.iter().enumerate() {
                text(
                    d,
                    line,
                    x + 5.0,
                    y + if head.room.is_empty() { 10.0 } else { 13.0 } + i as f32 * 3.1,
                    fit(d, line, max_width, 2.2),
                    INK,
                );
            }
        }
        break;
    }
    Ok(())
}

fn group_symbol_x(left: f32, width: f32, index: usize, count: usize) -> f32 {
    left + width * (index as f32 + 0.5) / count as f32
}

fn group(
    d: &mut Drawing,
    m: &Model,
    block: &Block<'_>,
    (x, y, width): (f32, f32, f32),
    color: Rgb,
    work: &mut usize,
) -> Result<(), String> {
    d.own(Some(block.row.line));
    rectangle(d, x, y, width, 17.0 + 4.0 * block.groups.len() as f32);
    let room = room_label(m, block.room);
    let label_w = if room.is_empty() { width - 4.0 } else { (width * 0.3).min(26.0) };
    let size = fit(d, &block.row.label, label_w, 2.3);
    text(d, &block.row.label, x + 2.0, y + 3.3, size, INK);
    if !room.is_empty() {
        text(d, &room, x + label_w + 4.0, y + 3.3, fit(d, &room, width - label_w - 6.0, 2.3), INK);
    }
    let wire_y = y + 9.0;
    let symbol_x = |i| group_symbol_x(x, width, i, block.groups.len());
    colored_stroke(d, &[(x, wire_y), (symbol_x(block.groups.len() - 1), wire_y)], false, color);
    for (i, group) in block.groups.iter().enumerate() {
        let at = symbol_x(i);
        let id = group.id;
        d.own(Some(id));
        symbol_at_size(d, m, id, (at, wire_y), color, 7.0, work)?;
        d.own(Some(block.row.line));
        let mark = group.mark.unwrap_or("");
        let role = mark.trim_start_matches(|c: char| c.is_ascii_digit()).split(|c: char| !c.is_alphabetic()).next().unwrap_or("");
        let label = if group.devices.len() == 1 { mark } else { role };
        d.text(label, px(at, y + 14.5), fit(d, label, width / block.groups.len() as f32 - 1.0, 1.8) * 5.0, INK);
        let table_y = y + 17.0 + i as f32 * 4.0;
        stroke(d, &[(x, table_y), (x + width, table_y)], false);
        let value = format!("{} — {} шт.", super::nodes::device_name(m, group.id), group.devices.len());
        let size = fit(d, &value, width - 4.0, 2.2);
        text(d, &value, x + 2.0, table_y + 2.8, size, INK);
    }
    Ok(())
}
