//! One live elevation per cabinet per sheet. Positions are paper millimetres, Y up.
use super::{Grid, Kind, component, grid, members};
use crate::commands::{R, edit, element_id, flag, only, point_req};
use crate::engine::{Command, Session};
use crate::geom::P2;
use crate::low_voltage::{
    diagram_layout::{colored_stroke, px, rectangle, text},
    nodes, sks, spds,
};
use crate::model::{Element, Guid, Id, Model, paper};
use crate::render::{Drawing, Prim, Rgb};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Elevation {
    pub cabinet: Guid,
    pub at: P2,
}
const CMD: &str = "rack_elevation";
pub(crate) const PLACE: Command = edit(
    CMD,
    "Cabinet elevation",
    &[],
    "{cabinet:id|GUID,sheet:id|GUID,at:[x,y]} place or reposition a live cabinet elevation by its upper left corner (paper mm, Y up). Use remove:true instead of at to remove only this drawing.",
    place,
);

fn place(s: &mut Session, p: &Value) -> R {
    only(CMD, p, &["cabinet", "sheet", "at", "remove"])?;
    let sheet = element_id(CMD, &s.model, &p["sheet"])?;
    let id = element_id(CMD, &s.model, &p["cabinet"])?;
    let cabinet = s.model.guid(id);
    let remove = flag(CMD, p, "remove")?;
    if remove == p.get("at").is_some() {
        return Err("Choose a point or remove the elevation".into());
    }
    if s.model.is_pinned(sheet) {
        return Err("Sheet is pinned".into());
    }
    let Some(Element::Sheet(sh)) = s.model_mut().elements.get_mut(sheet) else { return Err("Select a sheet".into()) };
    sh.rack_views.retain(|v| v.cabinet != cabinet);
    if !remove {
        sh.rack_views.push(Elevation { cabinet, at: point_req(CMD, p, "at")? });
    }
    Ok(json!({"cabinet":id,"sheet":sheet,"removed":remove}))
}

const PITCH: f32 = 4.4;
const WIDTH: f32 = 108.;
const INK: Rgb = Rgb(28, 32, 38);
fn size(g: Grid, n: usize) -> (f32, f32) {
    match g.kind {
        Kind::Rack => (WIDTH, 10. + PITCH * f32::from(g.slots)),
        Kind::Din => (WIDTH.max(10. + 5. * f32::from(g.slots)), 12. + 14. * f32::from(g.rows) + 5. * n as f32),
    }
}
pub(super) fn check(m: &Model) -> Result<(), String> {
    for e in m.elements.values() {
        let Element::Sheet(sh) = e else { continue };
        if sh.rack_views.is_empty() {
            continue;
        }
        let P2(w, h) = paper(&sh.size).ok_or("Missing sheet size")?;
        let mut seen = BTreeSet::new();
        for v in &sh.rack_views {
            let id = m.elements.id(v.cabinet).ok_or("Missing cabinet")?;
            let g = grid(m, component(m, id)?).ok_or("Select a cabinet")?;
            let (width, height) = size(g, members(m, v.cabinet).count());
            let P2(x, y) = v.at;
            if !seen.insert(v.cabinet) || !v.at.is_finite() || x < 0. || y > h || x + f64::from(width) > w || y < f64::from(height) {
                return Err("Cabinet elevation outside sheet".into());
            }
        }
    }
    Ok(())
}

fn label(d: &mut Drawing, s: &str, x: f32, y: f32, width: f32, h: f32) {
    let mut value = s.chars().take(120).collect::<String>();
    if d.text_width(&value, h * 5.) > width * 5. {
        while !value.is_empty() && d.text_width(&value, h * 5.) > (width - 4.) * 5. {
            value.pop();
        }
        value.push_str("...");
    }
    text(d, &value, x, y, h, INK);
}
fn details(m: &Model, id: Id) -> (String, String) {
    let Some(Element::Component(c)) = m.elements.get(id) else { return Default::default() };
    let mark =
        c.params.get("Mark").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map_or_else(|| format!("№{id}"), str::to_owned);
    let ty = match c.type_name.as_str() {
        "Default" | "По умолчанию" => "",
        "24 ports" => "24P",
        "48 ports" => "48P",
        "8 ports" => "8P",
        v => v,
    };
    let raw = nodes::device_name(m, id);
    let display = if m.language.code() == "ru" {
        match raw {
            "Master clock" => "Часовая станция",
            "Network Switch" => "Коммутатор",
            "DIN module" => "Модуль DIN",
            "Patch Panel" => "Патч-панель",
            "Video Recorder" => "Видеорегистратор",
            v => v,
        }
    } else {
        raw
    };
    (mark, format!("{display}  {ty}").trim_end().to_owned())
}
fn name(m: &Model, id: Id) -> String {
    let (mark, display) = details(m, id);
    format!("{mark}   {display}")
}
pub(crate) fn lettering(m: &Model) -> crate::text::TextType {
    crate::text::TextType { font: crate::text::ISOCPEUR.into(), width_factor: spds::text_type(m).width_factor, ..crate::text::spds_type() }
}

/// Snapshot the membership counts once, so moving the pointer does not scan
/// every model element. The last entry is the one a placement command adds.
#[derive(Clone)]
pub struct LayoutPlan(Vec<(Id, Grid, usize, P2)>);

/// Paper rectangles in mm, [left, bottom, right, top].
#[derive(Clone, Copy)]
pub struct Placed {
    pub id: Id,
    pub face: [f64; 4],
    pub table: Option<[f64; 4]>,
    grid: Grid,
    pitch: f32,
}

impl LayoutPlan {
    pub fn new(m: &Model, sh: &crate::model::Sheet) -> Self {
        Self(
            sh.rack_views
                .iter()
                .filter_map(|v| {
                    let id = m.elements.id(v.cabinet)?;
                    let g = grid(m, component(m, id).ok()?)?;
                    Some((id, g, members(m, v.cabinet).count(), v.at))
                })
                .collect(),
        )
    }

    /// Also support the first placement of a cabinet on this sheet.
    pub fn with_cabinet(mut self, m: &Model, id: Id) -> Self {
        if !self.0.iter().any(|v| v.0 == id)
            && let Ok(c) = component(m, id)
            && let Some(g) = grid(m, c)
        {
            self.0.push((id, g, members(m, m.guid(id)).count(), P2(0., 0.)));
        }
        self
    }

    pub(crate) fn positions(&self, m: &Model, sh: &crate::model::Sheet, format: &str, moving: Option<(Id, P2)>) -> Vec<Placed> {
        let Some(P2(pw, ph)) = paper(format) else { return vec![] };
        let margins = if let Some(tb) = m.title_blocks.get(&sh.title_block).filter(|t| t.spds_form3) {
            crate::sheet::form3_margins(tb)
        } else {
            m.standard().sheet_margins(format)
        };
        let mut right_edge = (pw - margins.right) as f32 - 2.;
        let top_edge = margins.top as f32 + 2.;
        let mut next_y = top_edge;
        let bottom_edge = (ph - margins.bottom - margins.title_height) as f32 - 3.;
        let mut views = self.0.clone();
        if let Some((id, at)) = moving
            && let Some(i) = views.iter().position(|v| v.0 == id)
        {
            let (_, g, n, _) = views.remove(i);
            views.push((id, g, n, at));
        }
        views
            .iter()
            .map(|&(id, g, n, at)| {
                let (mut w, h) = size(g, n);
                let mut pitch = 0.;
                let mut table = None;
                if g.kind == Kind::Rack {
                    let right =
                        views.iter().map(|v| v.3).filter(|p| p.0 > at.0 && p.1 > at.1 - f64::from(h)).map(|p| p.0).fold(pw, f64::min);
                    w = ((right - at.0) as f32 - 5.).clamp(WIDTH, 134.4);
                    if n > 0 {
                        pitch = ((bottom_edge - top_edge - 11.) / n as f32).clamp(2.5, 4.5);
                        let height = 11. + pitch * n as f32;
                        if next_y + height > bottom_edge {
                            right_edge -= TABLE_WIDTH + 3.;
                            next_y = top_edge;
                        }
                        table = Some([
                            f64::from(right_edge - TABLE_WIDTH),
                            ph - f64::from(next_y + height),
                            f64::from(right_edge),
                            ph - f64::from(next_y),
                        ]);
                        next_y += height + 3.;
                    }
                }
                Placed { id, face: [at.0, at.1 - f64::from(h), at.0 + f64::from(w), at.1], table, grid: g, pitch }
            })
            .collect()
    }
}

pub(crate) fn draw(d: &mut Drawing, m: &Model, sheet: Guid) {
    let Some(sh) = m.sheet(sheet) else { return };
    if sh.rack_views.is_empty() {
        return;
    }
    let old = d.text_override.replace(lettering(m));
    for layout in LayoutPlan::new(m, sh).positions(m, sh, &sh.size, None) {
        let id = layout.id;
        let Ok(host) = component(m, id) else { continue };
        let g = layout.grid;
        let cabinet = m.guid(id);
        d.own(Some(id));
        let [left, _, right, y_top] = layout.face;
        let (px, py) = d.view.px(P2(left, y_top));
        let (x, y) = (px / 5., py / 5.);
        let w = (right - left) as f32;
        let title = match (m.language.code() == "ru", g.kind) {
            (true, Kind::Rack) => "Фасад шкафа",
            (true, Kind::Din) => "Фасад щита",
            (false, Kind::Rack) => "Rack elevation",
            (false, Kind::Din) => "Board elevation",
        };
        let mark = host
            .params
            .get("Mark")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map_or_else(|| format!("№{id}"), str::to_owned);
        let kind = if g.kind == Kind::Rack { format!("{}U", g.slots) } else { format!("DIN {}×{}", g.rows, g.slots) };
        label(d, &format!("{title} {mark}  ·  {kind}"), x + 1., y + 4., w - 2., 3.);
        let top = y + 9.;
        match g.kind {
            Kind::Rack => {
                let items = installed(m, cabinet, g.slots);
                rack_face(d, m, &items, g.slots, x, top, w);
                if let Some([tx, _, _, ty]) = layout.table {
                    let (a, b) = d.view.px(P2(tx, ty));
                    schedule(d, m, &items, &mark, a / 5., b / 5., layout.pitch);
                }
            }
            Kind::Din => {
                let mut placed = members(m, cabinet).collect::<Vec<_>>();
                placed.sort_by_key(|p| (p.2, p.3));
                let cell = (w - 10.) / f32::from(g.slots);
                for row in 1..=g.rows {
                    let yy = top + 14. * f32::from(row - 1);
                    text(d, &format!("R{row}"), x + 1., yy + 6., 2.5, INK);
                    for slot in 1..=g.slots {
                        let xx = x + 10. + cell * f32::from(slot - 1);
                        text(d, &slot.to_string(), xx + 0.7, yy + 1.6, 2., INK);
                        if !placed.iter().any(|p| p.2 == row && slot >= p.3 && slot < p.3 + p.4) {
                            rectangle(d, xx, yy + 4., cell, 7.);
                        }
                    }
                }
                for (i, &(device, _, row, slot, n)) in placed.iter().enumerate() {
                    let xx = x + 10. + cell * f32::from(slot - 1);
                    let yy = top + 14. * f32::from(row - 1) + 4.;
                    rectangle(d, xx, yy, cell * f32::from(n), 7.);
                    text(d, &(i + 1).to_string(), xx + 0.7, yy + 3.5, 2.4, INK);
                    let range = if n == 1 { slot.to_string() } else { format!("{slot}–{}", slot + n - 1) };
                    label(
                        d,
                        &format!("{}    R{row}  M{range}     {}", i + 1, name(m, device)),
                        x + 1.,
                        top + 14. * f32::from(g.rows) + 3. + 5. * i as f32,
                        w - 2.,
                        2.5,
                    );
                }
            }
        }
    }
    d.text_override = old;
}

pub struct UnitRow {
    pub units: String,
    pub device: Option<Id>,
    pub mark: String,
    pub title: String,
    pub slot: u16,
    pub span: u16,
}

/// Top down, including contiguous free space. A multi-unit appliance owns one row.
pub fn rows(m: &Model, host: Guid, slots: u16) -> Vec<UnitRow> {
    let mut items = members(m, host).collect::<Vec<_>>();
    items.sort_by_key(|p| p.3);
    let mut result = Vec::new();
    let mut high = slots;
    while high > 0 {
        let (slot, device) = match items.last() {
            Some(&(_, _, _, start, span)) if start + span - 1 < high => (start + span, None),
            Some(&(id, _, _, start, _)) => {
                items.pop();
                (start, Some(id))
            }
            None => (1, None),
        };
        let (mark, title) =
            device.map_or_else(|| (String::new(), if m.language.code() == "ru" { "Свободно" } else { "Free" }.into()), |id| details(m, id));
        let units = if high == slot { format!("U{slot:02}") } else { format!("U{high:02}–{slot:02}") };
        result.push(UnitRow { units, device, mark, title, slot, span: high - slot + 1 });
        high = slot - 1;
    }
    result
}

fn block(d: &mut Drawing, x: f32, y: f32, w: f32, h: f32, color: Rgb) {
    d.push(Prim::Fill { rings: vec![vec![px(x, y), px(x + w, y), px(x + w, y + h), px(x, y + h)]], color });
}
const LIGHT: Rgb = Rgb(211, 224, 231);
const DARK: Rgb = Rgb(29, 31, 33);
const CYAN: Rgb = Rgb(72, 207, 251);

pub(crate) fn installed(m: &Model, host: Guid, slots: u16) -> Vec<UnitRow> {
    rows(m, host, slots).into_iter().filter(|r| r.device.is_some()).collect()
}
const TABLE_WIDTH: f32 = 88.;
fn schedule(d: &mut Drawing, m: &Model, items: &[UnitRow], mark: &str, x: f32, y: f32, pitch: f32) {
    let ru = m.language.code() == "ru";
    let columns = [0., 16., 37., TABLE_WIDTH];
    let title = if ru { "Компоновка шкафа" } else { "Rack layout" };
    label(d, &format!("{title}  {mark}"), x + 1., y + 2.7, TABLE_WIDTH - 2., 2.7);
    let top = y + 5.5;
    let h = 5.5 + pitch * items.len() as f32;
    block(d, x, top, TABLE_WIDTH, 5.5, Rgb(230, 235, 238));
    rectangle(d, x, top, TABLE_WIDTH, h);
    for offset in &columns[1..3] {
        colored_stroke(d, &[(x + offset, top), (x + offset, top + h)], false, INK);
    }
    let header = if ru { ["Юниты", "Марка", "Оборудование"] } else { ["Units", "Mark", "Equipment"] };
    for (i, heading) in header.iter().enumerate() {
        text(d, heading, x + columns[i] + 1., top + 2.75, 2.5, INK);
    }
    for (n, row) in items.iter().enumerate() {
        let y = top + 5.5 + pitch * n as f32;
        colored_stroke(d, &[(x, y), (x + TABLE_WIDTH, y)], false, INK);
        for (i, value) in [&row.units, &row.mark, &row.title].iter().enumerate() {
            label(d, value, x + columns[i] + 1., y + pitch / 2., columns[i + 1] - columns[i] - 2., (pitch * 0.6).min(2.5));
        }
    }
}
fn rack_face(d: &mut Drawing, m: &Model, items: &[UnitRow], slots: u16, x: f32, top: f32, w: f32) {
    let ru = m.language.code() == "ru";
    let mut points = std::collections::BTreeMap::new();
    let supplies = super::power::Circuit::read(m);
    let links = sks::links(m);
    let patched = links.iter().filter(|l| l.ends[0].side != l.ends[1].side).flat_map(|l| l.ends).collect::<BTreeSet<_>>();
    block(d, x, top, w, PITCH * f32::from(slots), DARK);
    let k = w / 134.4;
    let left = x + 8. * k;
    for slot in 1..=slots {
        let y = top + PITCH * f32::from(slots - slot);
        text(d, &format!("U{slot:02}"), x + k, y + PITCH / 2., 2. * k, LIGHT);
        block(d, left, y + 0.06, w - 9. * k, PITCH - 0.12, Rgb(78, 80, 82));
        block(d, left + 0.15, y + 0.21, w - 9. * k - 0.3, PITCH - 0.42, DARK);
    }
    for row in items {
        let y = top + PITCH * f32::from(slots + 1 - row.slot - row.span);
        let h = PITCH * f32::from(row.span);
        let mid = y + h / 2.;
        let Some(device) = row.device else { continue };
        let Ok(c) = component(m, device) else { continue };
        block(d, left, y + 0.1, w - 9. * k, h - 0.2, Rgb(61, 67, 71));
        for a in [left + k, x + w - 2.5 * k] {
            for b in [y + 0.65, y + h - 0.65] {
                block(d, a, b - 0.3, 0.65 * k, 0.6, DARK);
                block(d, a + 0.1 * k, b - 0.05, 0.45 * k, 0.1, LIGHT);
            }
        }
        if super::organizer::is_guide(&c.family) {
            block(d, left + 3. * k, y + 0.7, w - 15. * k, h - 1.4, DARK);
            for i in 0..12 {
                let a = left + (5. + 10.25 * i as f32) * k;
                block(d, a, y + 0.5, 2.8 * k, h - 1., LIGHT);
                block(d, a + 0.12 * k, y + 0.62, 2.56 * k, h - 1.24, Rgb(80, 91, 97));
            }
            continue;
        }
        let face = super::front::panel(m, device);
        let caption = match face {
            Some(f) if f.side == sks::PortSide::Front => {
                if ru {
                    "ПАНЕЛЬ"
                } else {
                    "PANEL"
                }
            }
            Some(_) => {
                if ru {
                    "КОММУТАТОР"
                } else {
                    "SWITCH"
                }
            }
            None => &row.title,
        };
        let lx = left + 2.5 * k;
        let limit = if face.is_some() { 19. } else { 66. } * k;
        let mut font = 1.65 * k;
        for (value, b) in [(caption, mid - 0.92), (row.mark.as_str(), mid + 0.92)] {
            let width = d.text_width(value, font * 5.) / 5.;
            if width > limit {
                font *= limit / width;
            }
            text(d, value, lx, b, font, LIGHT);
        }
        if let Some(face) = face {
            let width = w - 31. * k;
            let band = h / face.layout.rows as f32;
            let pitch = width * (face.layout.right - face.layout.left) as f32 / face.columns() as f32;
            let size = (pitch * 0.75).min(band * 0.63).min(3.);
            for port in 1..=face.ports {
                let Some([u, v]) = face.jack(port) else { continue };
                let a = x + 28. * k + width * u as f32;
                let b = y + h * v as f32 + band * 0.19;
                let ep = sks::Endpoint { device, port, side: face.side };
                let active = patched.contains(&ep);
                let color = if active { CYAN } else { LIGHT };
                let fh = (band * 0.43).min(pitch * 0.6).min(1.65);
                d.text(&port.to_string(), px(a, b - band * 0.50), fh * 5., color);
                block(d, a - size / 2., b - size * 0.4, size, size * 0.8, color);
                if !active {
                    block(d, a - size * 0.44, b - size * 0.34, size * 0.88, size * 0.68, DARK);
                }
                for i in 0..6 {
                    block(
                        d,
                        a + size * (i as f32 * 0.12 - 0.33),
                        b - size * 0.34,
                        size * 0.055,
                        size * 0.15,
                        if active { DARK } else { Rgb(231, 179, 98) },
                    );
                }
                points.insert(ep, (a, b));
            }
        } else if super::power::output_count(&c.family) > 0 {
            for (i, p) in supplies.on(device).filter(|p| p.output).enumerate().take(8) {
                let a = x + (78. + 6. * i as f32) * k;
                block(d, a, mid - 1.3, 4. * k, 2.6, if p.busy { CYAN } else { LIGHT });
                for j in [1., 2.5] {
                    block(d, a + j * k, mid - 0.45, 0.5 * k, 0.9, DARK);
                }
            }
        }
    }
    let lanes = super::organizer::lanes(m, links.iter().filter(|l| l.ends.iter().all(|e| points.contains_key(e))));
    for link in links {
        let [a, b] = link.ends;
        if a.side != b.side
            && let (Some(&p), Some(&q)) = (points.get(&a), points.get(&b))
        {
            let mid = lanes.get(&link.id).map_or((p.1 + q.1) / 2., |&slot| top + PITCH * (f32::from(slots) - slot + 0.5));
            colored_stroke(d, &[p, (p.0, mid), (q.0, mid), q], false, CYAN);
        }
    }
}
