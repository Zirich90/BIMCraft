//! Named plan symbols for assemblies of independently placed equipment.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::commands::{R, bad, edit, element_id, guids_param, only, point_req, string};
use crate::engine::{Command, Session};
use crate::geom::P2;
use crate::ids::{Guid, Id};
use crate::model::{Element, MAX_COORD, Model};
use crate::pen::Pen;
use crate::render::{Drawing, Rgb, View};

use super::diagram_layout::{color_for_line, colored_stroke, rectangle, symbol_at_size, text};

const MAX_DEVICES: usize = 128;
const ROWS: usize = 7;
const MAX_ROWS: usize = 64 * ROWS;
const INK: Rgb = Rgb(25, 25, 25);
const NODE_COLOR: Rgb = Rgb(196, 25, 34);
const COMPACT_LEFT: f32 = 28.0;
const COMPACT_TOP: f32 = 20.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ElectricalNode {
    pub name: String,
    pub devices: Vec<Guid>,
    /// Paper coordinates in member order, relative to the detail's top left. Empty follows automatic layout.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagram_positions: Vec<P2>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<NodePlacement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<NodeDetail>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodePlacement {
    pub view: Guid,
    pub at: P2,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeDetail {
    pub sheet: Guid,
    /// Upper-left corner of the diagram in paper millimetres, measured from the sheet's lower-left.
    pub at: P2,
}

pub(crate) const ELECTRICAL_NODE: Command = edit(
    "electrical_node",
    "Electrical Equipment Node",
    &[],
    "{id?:node id|GUID, name?:string, devices?:[component id|GUID,…], view?:plan id|GUID|null, at?:[x,y], detail_sheet?:sheet id|GUID|null, detail_at?:[x,y],diagram_device?:id|GUID,diagram_at?:[x,y]|null} move a symbol in local paper mm (right/down); null restores automatic layout. create or edit a named equipment node. Supply view and at together for the plan symbol, or detail_sheet and detail_at for the live wiring diagram on a sheet (top-left corner in paper mm, Y up). Use null to clear either placement. Members and wiring remain separate",
    node_command,
);

pub(crate) const ELECTRICAL_NODE_DIAGRAM: Command = crate::commands::other(
    "electrical_node_diagram",
    "Electrical Equipment Node Diagram",
    "{id:node id|GUID} list the node's devices and their current logical or explicit cable-end connections, including connections crossing the node boundary",
    diagram_command,
);

fn node_command(s: &mut Session, p: &Value) -> R {
    let c = "electrical_node";
    only(c, p, &["id", "name", "devices", "view", "at", "detail_sheet", "detail_at", "diagram_device", "diagram_at"])?;
    let m = &s.model;
    let mut id = None;
    let mut node = if let Some(value) = p.get("id") {
        let key = element_id(c, m, value)?;
        let Some(Element::ElectricalNode(node)) = m.elements.get(key) else { return Err(bad(c, "select an electrical node")) };
        id = Some(key);
        node.clone()
    } else {
        ElectricalNode { name: String::new(), devices: Vec::new(), diagram_positions: Vec::new(), placement: None, detail: None }
    };
    if let Some(name) = string(c, p, "name")? {
        node.name = name.trim().to_owned();
    }
    if let Some(value) = p.get("devices") {
        let devices = guids_param(c, m, value, "devices")?;
        if devices != node.devices {
            node.diagram_positions.clear();
        }
        node.devices = devices;
    }
    if let Some(view) = p.get("view") {
        node.placement = if view.is_null() {
            if p.get("at").is_some() {
                return Err(bad(c, "at needs a plan view"));
            }
            None
        } else {
            Some(NodePlacement { view: m.guid(element_id(c, m, view)?), at: point_req(c, p, "at")? })
        };
    } else if p.get("at").is_some() {
        return Err(bad(c, "at needs a plan view"));
    }
    if let Some(sheet) = p.get("detail_sheet") {
        node.detail = if sheet.is_null() {
            if p.get("detail_at").is_some() {
                return Err(bad(c, "detail_at needs a sheet"));
            }
            None
        } else {
            Some(NodeDetail { sheet: m.guid(element_id(c, m, sheet)?), at: point_req(c, p, "detail_at")? })
        };
    } else if p.get("detail_at").is_some() {
        return Err(bad(c, "detail_at needs a sheet"));
    }
    if let Some(at) = p.get("diagram_at") {
        if at.is_null() && p.get("diagram_device").is_none() {
            node.diagram_positions.clear();
        } else {
            let device = element_id(c, m, &p["diagram_device"])?;
            let point = point_req(c, p, "diagram_at")?;
            check(m, c, &node)?;
            let (devices, edges) = connections(m, &node)?;
            if !fits_compact(&devices, &edges) {
                return Err(bad(c, "Only compact diagrams support manual layout"));
            }
            node.move_symbol(m.guid(device), point)?;
        }
    } else if p.get("diagram_device").is_some() {
        return Err(bad(c, "diagram_device needs diagram_at"));
    }
    check(m, c, &node)?;
    if (p.get("detail_sheet").is_some() || p.get("diagram_at").is_some())
        && let Some(detail) = &node.detail
    {
        detail_drawing(m, &node, detail).map_err(|error| bad(c, error))?;
    }
    let m = s.model_mut();
    let element = Element::ElectricalNode(node);
    let id = if let Some(id) = id {
        m.elements.insert(id, element);
        id
    } else {
        m.insert(element)
    };
    Ok(json!({"id":id}))
}

pub(crate) fn check(m: &Model, who: &str, node: &ElectricalNode) -> Result<(), String> {
    if node.name.trim().is_empty() || node.name.chars().count() > 80 || node.name.chars().any(char::is_control) {
        return Err(format!("{who}: supply a one-line name of up to 80 characters"));
    }
    let mut seen = BTreeSet::new();
    if node.devices.is_empty()
        || node.devices.len() > MAX_DEVICES
        || node.devices.iter().any(|id| !seen.insert(*id) || !matches!(m.elements.get(*id), Some(Element::Component(c)) if c.is_placed()))
    {
        return Err(format!("{who}: supply 1 to {MAX_DEVICES} distinct placed components"));
    }
    node.check_layout()?;
    if let Some(p) = &node.placement
        && (m.plan_level(p.view).is_none() || !p.at.is_finite() || p.at.0.abs() > MAX_COORD || p.at.1.abs() > MAX_COORD)
    {
        return Err(format!("{who}: the node symbol needs a valid plan and coordinate"));
    }
    if let Some(detail) = &node.detail
        && m.sheet(detail.sheet).and_then(|sheet| crate::model::paper(&sheet.size)).is_none_or(|P2(w, h)| {
            let P2(x, y) = detail.at;
            !detail.at.is_finite() || x < 0.0 || y < 0.0 || x >= w || y > h
        })
    {
        return Err(format!("{who}: the node diagram needs a point on an existing sheet"));
    }
    Ok(())
}

impl ElectricalNode {
    pub(crate) fn without(&self, gone: &BTreeSet<Guid>) -> Self {
        let mut node = self.clone();
        node.devices.retain(|g| !gone.contains(g));
        if node.devices.len() != self.devices.len() {
            node.diagram_positions.clear();
        }
        if node.placement.as_ref().is_some_and(|p| gone.contains(&p.view)) {
            node.placement = None;
        }
        if node.detail.as_ref().is_some_and(|p| gone.contains(&p.sheet)) {
            node.detail = None;
        }
        node
    }
}

pub(crate) fn plan_members(m: &Model, key: Guid, visible: impl Fn(Id) -> bool) -> BTreeSet<Id> {
    let lookup = m.lookup();
    let source = m.plan_source(key);
    let nodes: BTreeSet<_> = lookup.referrers(&key).chain(lookup.referrers(&source)).collect();
    nodes
        .into_iter()
        .filter(|id| visible(*id))
        .filter_map(|id| match m.elements.get(id) {
            Some(e @ Element::ElectricalNode(n)) if m.annotation_in(e, key) => Some(&n.devices),
            _ => None,
        })
        .flatten()
        .filter_map(|g| m.elements.id(*g))
        .collect()
}

pub(crate) fn plan_symbol(d: &mut Drawing, m: &Model, node: &ElectricalNode, at: P2, scale: f32) {
    let (x, y) = d.view.px(at);
    cabinet_symbol(d, (x, y), scale);
    let right = x + 4.5 * scale;
    let height = 2.5 * scale;
    let previous = d.text_override.replace(super::spds::text_type(m));
    let half = d.text_width(&node.name, height) / 2.0;
    d.text(&node.name, (right + 2.0 * scale + half, y), height, NODE_COLOR);
    d.text_override = previous;
}

pub(super) fn cabinet_symbol(d: &mut Drawing, (x, y): (f32, f32), scale: f32) {
    let (xh, yh) = (4.5 * scale, 2.5 * scale);
    let (left, right, top, bottom) = (x - xh, x + xh, y - yh, y + yh);
    let ring = vec![(left, top), (right, top), (right, bottom), (left, bottom)];
    d.push(crate::render::Prim::Fill { rings: vec![ring.clone()], color: crate::render::PAPER });
    d.stroke(ring, Pen::PROJECTION, NODE_COLOR, None, true);
    d.stroke(vec![(left, top), (right, bottom)], Pen::PROJECTION, NODE_COLOR, None, false);
    d.stroke(vec![(left, bottom), (right, top)], Pen::PROJECTION, NODE_COLOR, None, false);
}

pub(super) fn device_name(m: &Model, id: Id) -> &str {
    let Some(Element::Component(c)) = m.elements.get(id) else { return "" };
    let key = format!("{}: {}", c.family, c.type_name);
    let product = m
        .library
        .guid(&crate::library::Kind::FamilyType, &key)
        .and_then(|guid| m.library.by_guid(guid))
        .and_then(|(_, entry)| entry.product.as_ref());
    product
        .and_then(|p| [&p.brand, &p.description].into_iter().find(|value| !value.trim().is_empty() && *value != &p.article))
        .map_or(c.family.as_str(), String::as_str)
}

#[derive(Serialize)]
struct End {
    id: Id,
    mark: String,
    family: String,
    terminal: Option<String>,
    outside: bool,
}

#[derive(Serialize)]
struct Connection {
    from: End,
    to: End,
    label: String,
    line: Option<Id>,
    wire: Option<Id>,
    ring: bool,
}

fn connections(m: &Model, node: &ElectricalNode) -> Result<(Vec<End>, Vec<Connection>), String> {
    let members: BTreeSet<_> = node.devices.iter().copied().collect();
    let lookup = m.lookup();
    let related: BTreeSet<_> = members.iter().flat_map(|g| lookup.referrers(g)).collect();
    let lines: Vec<_> = related
        .iter()
        .filter_map(|&id| match m.elements.get(id) {
            Some(Element::ElectricalLine(line)) => Some((id, line)),
            _ => None,
        })
        .collect();
    let mut marks = BTreeMap::new();
    let mut owners = BTreeMap::new();
    for &(id, line) in &lines {
        for entry in &line.locked_marks {
            marks.entry(entry.device).or_insert(&entry.mark);
        }
        for wire in &line.segments {
            owners.entry(*wire).or_insert(id);
        }
    }
    let endpoint = |g: Guid, terminal: Option<Guid>| -> Result<End, String> {
        let Some(Element::Component(c)) = m.elements.get(g) else { return Err("Missing equipment connection".into()) };
        let id = m.elements.id(g).ok_or("Missing equipment ID")?;
        let terminal = terminal.and_then(|t| match m.elements.get(t) {
            Some(Element::ElectricalTerminal(t)) => Some(t.name.clone()),
            _ => None,
        });
        Ok(End {
            id,
            mark: marks.get(&g).copied().cloned().or_else(|| super::marking::document_mark(m, c)).unwrap_or_else(|| id.to_string()),
            family: device_name(m, id).to_owned(),
            terminal,
            outside: !members.contains(&g),
        })
    };
    let line_label = |id| match m.elements.get(id) {
        Some(Element::ElectricalLine(l)) if !l.mark_prefix.is_empty() => l.mark_prefix.clone(),
        _ => format!("ID {id}"),
    };
    let mut output = Vec::new();
    let route_heads: BTreeSet<_> = related
        .iter()
        .filter_map(|&id| match m.elements.get(id) {
            Some(Element::Wire(w)) if w.feeder.is_none() => Some(w.route.unwrap_or_else(|| m.guid(id))),
            _ => None,
        })
        .collect();
    let mut routes = BTreeMap::<Guid, Vec<_>>::new();
    if !route_heads.is_empty() {
        for (_, guid, e) in m.elements.with_guids() {
            if let Element::Wire(w) = e
                && w.feeder.is_none()
            {
                let head = w.route.unwrap_or(guid);
                if route_heads.contains(&head) {
                    routes.entry(head).or_default().extend(&w.connections);
                }
            }
        }
    }
    let mut wired = BTreeSet::new();
    let pair = |a: Guid, b: Guid| (a.min(b), a.max(b));
    for (head, ends) in routes {
        let Some((id, Element::Wire(w))) = m.elements.id(head).zip(m.elements.get(head)) else { continue };
        let [a, b] = ends.as_slice() else { continue };
        let line = owners.get(&head).copied();
        if let Some(line) = line {
            wired.insert((line, pair(a.device, b.device)));
        }
        if output.len() == MAX_ROWS {
            return Err("Electrical node diagram exceeds 64 pages".into());
        }
        let label = line.map_or_else(|| w.type_name.clone(), |id| format!("{} · {}", line_label(id), w.type_name));
        output.push(Connection {
            from: endpoint(a.device, a.terminal)?,
            to: endpoint(b.device, b.terminal)?,
            label,
            line,
            wire: Some(id),
            ring: false,
        });
    }
    for (id, line) in lines {
        let edges = std::iter::once((line.source, &line.devices))
            .chain(line.branches.iter().map(|b| (b.from, &b.devices)))
            .flat_map(|(start, path)| std::iter::once(start).chain(path.iter().copied()).zip(path.iter().copied()))
            .map(|(a, b)| (a, b, false))
            .chain(line.ring().map(|(a, b)| (a, b, true)));
        for (a, b, ring) in edges.filter(|(a, b, _)| members.contains(a) || members.contains(b)) {
            if !ring && wired.contains(&(id, pair(a, b))) {
                continue;
            }
            if output.len() == MAX_ROWS {
                return Err("Electrical node diagram exceeds 64 pages".into());
            }
            let label = if ring { format!("{} · возврат", line_label(id)) } else { line_label(id) };
            output.push(Connection { from: endpoint(a, None)?, to: endpoint(b, None)?, label, line: Some(id), wire: None, ring });
        }
    }
    Ok((node.devices.iter().map(|&g| endpoint(g, None)).collect::<Result<_, _>>()?, output))
}

fn get(m: &Model, id: Id) -> Result<&ElectricalNode, String> {
    match m.elements.get(id) {
        Some(Element::ElectricalNode(node)) => Ok(node),
        _ => Err("Select an electrical node".into()),
    }
}

fn diagram_command(s: &mut Session, p: &Value) -> R {
    let c = "electrical_node_diagram";
    only(c, p, &["id"])?;
    let m = &s.model;
    let id = element_id(c, m, &p["id"])?;
    let node = get(m, id).map_err(|e| bad(c, e))?;
    let (devices, connections) = connections(m, node).map_err(|e| bad(c, e))?;
    Ok(json!({"id":id,"name":node.name,"devices":devices,"connections":connections}))
}

/// The live wiring diagram draws each member once and assigns its connections individual ports.
pub fn preview(m: &Model, id: Id) -> Result<Vec<Drawing>, String> {
    let node = get(m, id)?;
    let (devices, connections) = connections(m, node)?;
    if fits_compact(&devices, &connections) {
        return compact_preview(m, node, &devices, &connections);
    }
    const PER_PAGE: usize = 8;
    const CONNECTION_ROWS: usize = 22;
    const CARD_RIGHT: f32 = 153.0;
    let place: BTreeMap<_, _> =
        devices.iter().enumerate().map(|(i, d)| (d.id, (i / PER_PAGE, 36.0 + 24.0 * (i % PER_PAGE) as f32))).collect();
    let mut ports = BTreeMap::<Id, Vec<(usize, u8)>>::new();
    for (index, edge) in connections.iter().enumerate() {
        for (side, end) in [(0, &edge.from), (1, &edge.to)] {
            if !end.outside {
                ports.entry(end.id).or_default().push((index, side));
            }
        }
    }
    let port_ys: BTreeMap<_, _> = ports
        .iter()
        .flat_map(|(id, ports)| {
            let y = place[id].1;
            ports.iter().enumerate().map(move |(i, &p)| (p, y + 11.0 * ((i as f32 + 0.5) / ports.len() as f32 - 0.5)))
        })
        .collect();
    let mut pages = Vec::new();
    for page in 0..devices.len().div_ceil(PER_PAGE) {
        let related: Vec<_> = connections
            .iter()
            .enumerate()
            .filter(|(_, edge)| [edge.from.id, edge.to.id].iter().any(|id| place.get(id).is_some_and(|&(i, _)| i == page)))
            .map(|(i, _)| i)
            .collect();
        let first = related.len().min(CONNECTION_ROWS);
        pages.push((Some(page), related[..first].to_vec()));
        pages.extend(related[first..].chunks(CONNECTION_ROWS).map(|row| (None, row.to_vec())));
    }
    if pages.len() > 64 {
        return Err("Electrical node diagram exceeds 64 pages".into());
    }
    let mut drawings = Vec::new();
    let (mut work, mut prims, mut points) = (0, 0, 0);
    for (page, (source, rows)) in pages.iter().enumerate() {
        let mut d = Drawing::new(View { scale: 5.0, cx: 210.0, cy: 148.5, width: 2100, height: 1485, angle: 0.0 });
        super::spds::a3(&mut d, m, &format!("Схема узла · {}", node.name), page + 1, pages.len());
        caption(&mut d, &node.name, 26.0, 18.0, 370.0, 4.0, INK);
        if let Some(source) = *source {
            for dev in devices.iter().skip(source * PER_PAGE).take(PER_PAGE) {
                let y = place[&dev.id].1;
                rectangle(&mut d, 26.0, y - 9.5, CARD_RIGHT - 26.0, 19.0);
                d.own(Some(dev.id));
                symbol_at_size(&mut d, m, dev.id, (38.0, y), NODE_COLOR, 10.0, &mut work)?;
                d.own(None);
                caption(&mut d, &dev.mark, 49.0, y - 2.5, 62.0, 2.8, INK);
                caption(&mut d, &dev.family, 49.0, y + 3.5, 94.0, 2.6, INK);
            }
            let mut routes = Vec::new();
            for (i, &edge) in rows.iter().enumerate() {
                let e = &connections[edge];
                if let (Some(&(a, _)), Some(&(b, _))) = (place.get(&e.from.id), place.get(&e.to.id))
                    && a == source
                    && b == source
                {
                    routes.push((edge, 165.0 + i as f32 * 5.0, port_ys[&(edge, 0)], port_ys[&(edge, 1)]));
                }
            }
            for &(edge, x, y0, y1) in &routes {
                let e = &connections[edge];
                let color = wire_color(m, e);
                colored_stroke(&mut d, &[(x, y0), (x, y1)], false, color);
                for y in [y0, y1] {
                    let mut gaps: Vec<_> = routes
                        .iter()
                        .filter_map(|&(other, at, a, b)| {
                            (other != edge && CARD_RIGHT < at && at < x && a.min(b) < y && y < a.max(b)).then_some(at)
                        })
                        .collect();
                    gaps.sort_by(f32::total_cmp);
                    let mut from = CARD_RIGHT;
                    for at in gaps {
                        colored_stroke(&mut d, &[(from, y), (at - 0.55, y)], false, color);
                        from = at + 0.55;
                    }
                    colored_stroke(&mut d, &[(from, y), (x, y)], false, color);
                }
            }
            for (index, edge) in connections.iter().enumerate() {
                let color = wire_color(m, edge);
                let joined = routes.iter().any(|r| r.0 == index);
                for (side, end) in [(0, &edge.from), (1, &edge.to)] {
                    if place.get(&end.id).is_none_or(|&(page, _)| page != source) {
                        continue;
                    }
                    let y = port_ys[&(index, side)];
                    caption(&mut d, &(index + 1).to_string(), CARD_RIGHT - 8.0, y, 7.0, 2.0, color);
                    if !joined {
                        colored_stroke(&mut d, &[(CARD_RIGHT, y), (CARD_RIGHT + 5.5, y)], false, color);
                    }
                }
            }
        }
        for (i, &index) in rows.iter().enumerate() {
            let e = &connections[index];
            let y = 27.0 + i as f32 * 9.0;
            let color = wire_color(m, e);
            caption(&mut d, &format!("{} · {}", index + 1, e.label), 281.0, y, 126.0, 2.6, color);
            caption(&mut d, &format!("{} — {}", port_name(&e.from), port_name(&e.to)), 281.0, y + 3.5, 126.0, 2.3, INK);
        }
        super::diagram_layout::foreground_symbols(&mut d, m);
        super::diagram_layout::check_effort(&d, &mut prims, &mut points)?;
        drawings.push(d);
    }
    Ok(drawings)
}

impl ElectricalNode {
    fn positions(&self) -> Vec<P2> {
        if !self.diagram_positions.is_empty() {
            return self.diagram_positions.clone();
        }
        let rows = self.devices.len().div_ceil(2);
        (0..self.devices.len()).map(|i| P2(if i < rows { 42. } else { 78. }, 17. + (i % rows) as f64 * 12.)).collect()
    }

    fn check_layout(&self) -> Result<(), String> {
        let points = &self.diagram_positions;
        if points.is_empty() {
            return Ok(());
        }
        if points.len() != self.devices.len() || points.len() > 8 {
            return Err("Состав узла изменился. Сбросьте компоновку.".into());
        }
        for (i, p) in points.iter().enumerate() {
            if !(37.0..=146.0).contains(&p.0) || !(15.0..=130.0).contains(&p.1) {
                return Err("За пределами схемы узла".into());
            }
            if points[..i].iter().any(|q| (p.0 - q.0).abs() < 10. && (p.1 - q.1).abs() < 10.) {
                return Err("УГО приборов пересекаются".into());
            }
        }
        Ok(())
    }

    fn move_symbol(&mut self, device: Guid, at: P2) -> Result<(), String> {
        let index = self.devices.iter().position(|&g| g == device).ok_or("Прибор не входит в узел")?;
        self.diagram_positions = self.positions();
        self.diagram_positions[index] = at;
        self.check_layout()
    }
}

/// Local paper mm, X right and Y down. Large paginated diagrams use the generated layout.
pub fn diagram_positions(m: &Model, id: Id) -> Result<Vec<(Guid, P2)>, String> {
    let node = get(m, id)?;
    let (devices, edges) = connections(m, node)?;
    if !fits_compact(&devices, &edges) {
        return Ok(Vec::new());
    }
    Ok(node.devices.iter().copied().zip(node.positions()).collect())
}

pub fn diagram_pixel(at: P2) -> (f32, f32) {
    super::diagram_layout::px(COMPACT_LEFT + at.0 as f32, COMPACT_TOP + at.1 as f32)
}

/// Preview on a private copy of just the node. Only releasing a handle commits an edit.
pub fn preview_move(m: &Model, id: Id, device: Guid, at: P2) -> Result<Vec<Drawing>, String> {
    let mut node = get(m, id)?.clone();
    let (devices, edges) = connections(m, &node)?;
    if !fits_compact(&devices, &edges) {
        return Err("Только компактные схемы".into());
    }
    node.move_symbol(device, at)?;
    compact_preview(m, &node, &devices, &edges)
}

fn compact_preview(m: &Model, node: &ElectricalNode, devices: &[End], edges: &[Connection]) -> Result<Vec<Drawing>, String> {
    let mut d = Drawing::new(View { scale: 5.0, cx: 210.0, cy: 148.5, width: 2100, height: 1485, angle: 0.0 });
    super::spds::a3(&mut d, m, &format!("Схема узла · {}", node.name), 1, 1);
    compact_node(&mut d, m, node, devices, edges, &mut 0)?;
    super::diagram_layout::foreground_symbols(&mut d, m);
    super::diagram_layout::check_effort(&d, &mut 0, &mut 0)?;
    Ok(vec![d])
}

fn fits_compact(devices: &[End], edges: &[Connection]) -> bool {
    devices.len() <= 8 && edges.len() <= 12
}

fn detail_drawing(m: &Model, node: &ElectricalNode, detail: &NodeDetail) -> Result<Drawing, String> {
    let paper = m.sheet(detail.sheet).and_then(|sheet| crate::model::paper(&sheet.size)).ok_or("Select a sheet for the node diagram")?;
    let drawing = detail_ink(m, node, paper, detail.at)?;
    if drawing
        .prims
        .iter()
        .flat_map(crate::render::Prim::points)
        .any(|(x, y)| x < 0.0 || y < 0.0 || x > drawing.view.width as f32 || y > drawing.view.height as f32)
    {
        return Err("The node diagram extends beyond the sheet. Choose a different point.".into());
    }
    Ok(drawing)
}

/// The placed diagram before clipping. Its upper-left corner is (0, 0), in paper mm.
pub fn detail_preview(m: &Model, id: Id) -> Result<Drawing, String> {
    let paper = super::systems::DiagramPaper::A3.size();
    let mut drawing = detail_ink(m, get(m, id)?, paper, P2(0., paper.1))?;
    drawing.view.cy -= paper.1;
    Ok(drawing)
}

fn detail_ink(m: &Model, node: &ElectricalNode, paper: P2, at: P2) -> Result<Drawing, String> {
    let (devices, edges) = connections(m, node)?;
    if !fits_compact(&devices, &edges) {
        return Err("The sheet detail supports up to 8 devices and 12 connections".into());
    }
    let mut drawing = Drawing::new(crate::sheet::page(paper));
    drawing.text_override = Some(super::spds::text_type(m));
    compact_node(&mut drawing, m, node, &devices, &edges, &mut 0)?;
    super::diagram_layout::foreground_symbols(&mut drawing, m);
    let origin = drawing.view.px(at);
    let offset = (origin.0 - COMPACT_LEFT * 5.0, origin.1 - COMPACT_TOP * 5.0);
    drawing.prims = drawing.prims.into_iter().map(|prim| prim.moved(offset.0, offset.1)).collect();
    Ok(drawing)
}

pub(crate) fn draw_sheet(d: &mut Drawing, m: &Model, node: &ElectricalNode, detail: &NodeDetail) {
    match detail_drawing(m, node, detail) {
        Ok(drawing) => {
            // Keep the node as the pick target, but preserve the glyph fill rule.
            let saved = d.part;
            for (prim, part) in drawing.prims.into_iter().zip(drawing.parts) {
                d.part(part);
                d.push(prim);
            }
            d.part(saved);
            d.notes.extend(drawing.notes);
        }
        Err(error) => {
            let previous = d.text_override.replace(super::spds::text_type(m));
            let (x, y) = d.view.px(detail.at);
            text(d, &format!("{} · Схема недоступна", node.name), x / 5.0, y / 5.0 + 3.0, 2.5, NODE_COLOR);
            d.text_override = previous;
            d.notes.push(error);
        }
    }
}

fn compact_node(
    d: &mut Drawing,
    m: &Model,
    node: &ElectricalNode,
    devices: &[End],
    edges: &[Connection],
    work: &mut usize,
) -> Result<(), String> {
    let positions: BTreeMap<_, _> =
        devices.iter().zip(node.positions()).map(|(dev, at)| (dev.id, (COMPACT_LEFT + at.0 as f32, COMPACT_TOP + at.1 as f32))).collect();
    let bottom = positions.values().map(|p| p.1).fold(COMPACT_TOP, f32::max) + 9.;
    let right = positions.values().map(|p| p.0).fold(COMPACT_LEFT, f32::max) + 40.;
    rectangle(d, COMPACT_LEFT, COMPACT_TOP, right - COMPACT_LEFT, bottom - COMPACT_TOP);
    caption(d, &node.name, COMPACT_LEFT + 3., COMPACT_TOP + 5., right - COMPACT_LEFT - 6., 3.2, INK);
    let left_column = |id| devices.iter().take(devices.len().div_ceil(2)).any(|dev| dev.id == id);
    let mut external = 0;
    let mut routes = Vec::new();
    for (index, e) in edges.iter().enumerate() {
        let a = positions.get(&e.from.id).copied();
        let b = positions.get(&e.to.id).copied();
        let offset = (index as f32 + 0.5) / edges.len() as f32 * 5.0 - 2.5;
        let color = wire_color(m, e);
        let short = e
            .line
            .and_then(|id| match m.elements.get(id) {
                Some(Element::ElectricalLine(line)) if !line.mark_prefix.is_empty() => Some(line.mark_prefix.as_str()),
                _ => None,
            })
            .unwrap_or(&e.label);
        let (points, anchor) = match (a, b) {
            (Some((x, y)), Some((end_x, end_y))) => {
                let lane = if (x - end_x).abs() < 12. { x.min(end_x) - 6. - 1.2 * index as f32 } else { (x + end_x) * 0.5 + offset * 1.5 };
                let start = y + offset;
                let end = end_y + offset;
                let width = (d.text_width(short, 2.3 * 5.) / 5.).min(23.);
                let anchor = if (x - end_x).abs() >= 12. {
                    let mid = (x + end_x - width) * 0.5;
                    (mid, (start + end) * 0.5 + if offset > 0. { 2. } else { -2. })
                } else {
                    let mid = (y + end_y) * 0.5;
                    if (y - end_y).abs() > 18. { (lane + 1., mid - 3.5) } else { (lane + 1., mid) }
                };
                (vec![(x, start), (lane, start), (lane, end), (end_x, end)], anchor)
            }
            (Some((x, y)), None) | (None, Some((x, y))) => {
                let outside = if a.is_some() { &e.to } else { &e.from };
                let exit = bottom + 4. + external as f32 * 4.5;
                external += 1;
                let inner = if left_column(a.map_or(e.to.id, |_| e.from.id)) { 1. } else { -1. };
                let lane = x + inner * (7. + 1.3 * external as f32);
                caption(d, &format!("{} · {}", short, port_name(outside)), right + 4., exit - 1., 155., 2.7, color);
                (vec![(x, y + offset), (lane, y + offset), (lane, exit), (right, exit)], (lane + 1., exit - 2.))
            }
            (None, None) => continue,
        };
        routes.push((points, color, e.ring));
        if a.is_some() && b.is_some() {
            caption(d, short, anchor.0, anchor.1, 23.0, 2.3, color);
        }
    }
    for (i, (points, color, dashed)) in routes.iter().enumerate() {
        for pair in points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if a.1 != b.1 {
                colored_stroke(d, &[a, b], *dashed, *color);
                continue;
            }
            let (left, right) = (a.0.min(b.0), a.0.max(b.0));
            let mut crossings: Vec<_> = routes
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .flat_map(|(_, (other, _, _))| other.windows(2))
                .filter_map(|p| {
                    let (v, w) = (p[0], p[1]);
                    (v.0 == w.0 && left + 0.5 < v.0 && v.0 < right - 0.5 && v.1.min(w.1) < a.1 && a.1 < v.1.max(w.1)).then_some(v.0)
                })
                .collect();
            crossings.sort_by(f32::total_cmp);
            let mut start = left;
            for x in crossings {
                if x - 0.5 > start {
                    colored_stroke(d, &[(start, a.1), (x - 0.5, a.1)], *dashed, *color);
                }
                start = x + 0.5;
            }
            if start < right {
                colored_stroke(d, &[(start, a.1), (right, a.1)], *dashed, *color);
            }
        }
    }
    for dev in devices {
        let (x, y) = positions[&dev.id];
        d.own(Some(dev.id));
        symbol_at_size(d, m, dev.id, (x, y), NODE_COLOR, 9.0, work)?;
        d.own(None);
        let label_x = if left_column(dev.id) { x - 35. } else { x + 6. };
        caption(d, &dev.mark, label_x, y - 2.0, 30.0, 2.8, INK);
        caption(d, &dev.family, label_x, y + 3.0, 30.0, 2.4, INK);
    }
    let mut cable_labels = BTreeSet::new();
    for e in edges {
        let cable = e
            .wire
            .and_then(|id| match m.elements.get(id) {
                Some(Element::Wire(w)) => Some(w.type_name.as_str()),
                _ => None,
            })
            .or_else(|| e.line.and_then(|id| line_cable(m, id)));
        if let Some(cable) = cable.filter(|c| !c.is_empty())
            && cable_labels.insert((e.line, cable))
        {
            let y = COMPACT_TOP + 17.0 + (cable_labels.len() - 1) as f32 * 5.0;
            let label =
                if e.wire.is_some() { e.label.clone() } else { format!("{} · {cable}", e.label.trim_end_matches(" · возврат")) };
            caption(d, &label, right + 5., y, 405. - right, 2.7, wire_color(m, e));
        }
    }
    Ok(())
}

/// Explicit connections between members already drawn in an overview's equipment column.
pub(super) fn overview_links(m: &Model, node: Id, positions: &BTreeMap<Id, f32>) -> Result<Vec<(f32, f32, Rgb)>, String> {
    let (_, edges) = connections(m, get(m, node)?)?;
    Ok(edges
        .iter()
        .filter_map(|edge| {
            let from = *positions.get(&edge.from.id)?;
            let to = *positions.get(&edge.to.id)?;
            // The overview omits the ring return; the node and model retain it.
            (from != to && !edge.ring).then(|| (from, to, wire_color(m, edge)))
        })
        .collect())
}

fn line_cable(m: &Model, id: Id) -> Option<&str> {
    let Some(Element::ElectricalLine(line)) = m.elements.get(id) else { return None };
    let mut types = line.segments.iter().filter_map(|&guid| match m.elements.get(guid) {
        Some(Element::Wire(w)) => Some(if w.cable.is_empty() { w.type_name.as_str() } else { w.cable.as_str() }),
        _ => None,
    });
    let first = types.next()?;
    types.all(|name| name == first).then_some(first)
}

fn wire_color(m: &Model, edge: &Connection) -> Rgb {
    edge.line.map_or(NODE_COLOR, |id| color_for_line(m, id))
}

fn port_name(end: &End) -> String {
    let mut name = end.mark.clone();
    if let Some(t) = &end.terminal {
        name.push_str(" / ");
        name.push_str(t);
    }
    if end.outside {
        name.push_str(" (вне узла)");
    }
    name
}

fn caption(d: &mut Drawing, label: &str, x: f32, y: f32, max: f32, size: f32, color: Rgb) {
    let width = d.text_width(label, size * 5.0) / 5.0;
    let size = if width > max { size * max / width } else { size };
    text(d, label, x, y, size, color);
}
