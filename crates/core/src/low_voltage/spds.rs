//! A3 sheet frame and the main table of form 3 (GOST R 21.101-2026, annexes Е and Ж).

use crate::model::Model;
use crate::pen::Pen;
use crate::render::{Drawing, Rgb};

use super::diagram_layout::px;

const INK: Rgb = Rgb(25, 25, 25);
pub(super) const FIELD_BOTTOM: f32 = 237.0;

pub(super) fn text_type(m: &Model) -> crate::text::TextType {
    m.text_types.get(crate::text::SPDS_TYPE).cloned().unwrap_or_else(crate::text::spds_type)
}

pub(super) fn a3(d: &mut Drawing, m: &Model, title: &str, sheet: usize, sheets: usize) {
    frame(d, m, title, sheet, sheets, super::systems::DiagramPaper::A3);
}

pub(super) fn frame(d: &mut Drawing, m: &Model, title: &str, sheet: usize, sheets: usize, paper: super::systems::DiagramPaper) {
    let crate::geom::P2(w, h) = paper.size();
    let dx = w as f32 - 420.0;
    let dy = h as f32 - 297.0;
    d.own(None);
    d.text_override = Some(text_type(m));
    let line = |d: &mut Drawing, a: (f32, f32), b: (f32, f32)| {
        d.stroke(vec![px(a.0 + dx, a.1 + dy), px(b.0 + dx, b.1 + dy)], Pen::BORDER, INK, None, false);
    };
    let rect = |d: &mut Drawing, left: f32, top: f32, right: f32, bottom: f32| {
        d.stroke(
            vec![px(left + dx, top + dy), px(right + dx, top + dy), px(right + dx, bottom + dy), px(left + dx, bottom + dy)],
            Pen::BORDER,
            INK,
            None,
            true,
        );
    };
    rect(d, 20.0 - dx, 5.0 - dy, 415.0, 292.0);
    rect(d, 230.0, FIELD_BOTTOM, 415.0, 292.0);
    for &x in &[240.0, 250.0, 260.0, 270.0, 285.0, 295.0] {
        line(d, (x, FIELD_BOTTOM), (x, 292.0));
    }
    for i in 1..11 {
        let y = FIELD_BOTTOM + 5.0 * i as f32;
        line(d, (230.0, y), (295.0, y));
    }
    for y in [247.0, 262.0, 277.0] {
        line(d, (295.0, y), (415.0, y));
    }
    line(d, (365.0, 262.0), (365.0, 292.0));
    for x in [380.0, 395.0] {
        line(d, (x, 262.0), (x, 277.0));
    }
    line(d, (365.0, 267.0), (415.0, 267.0));

    let info = m.project_info().map(|(_, p)| p);
    let field = |d: &mut Drawing, value: &str, x: f32, y: f32, w: f32, size: f32| {
        let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
        let width = d.text_width(&value, size * 5.0) / 5.0;
        let height = if width > w { size * w / width } else { size };
        d.text(&value, px(x + dx, y + dy), height * 5.0, INK);
    };
    if let Some(info) = info {
        field(d, &info.number, 355.0, 242.0, 115.0, 3.5);
        field(d, &info.address, 330.0, 269.5, 66.0, 2.5);
        field(d, &info.status, 372.5, 272.5, 13.0, 3.0);
        field(d, &info.organization, 390.0, 284.5, 46.0, 2.5);
        field(d, &info.author, 255.0, 264.5, 18.0, 2.2);
        field(d, &info.issue_date, 290.0, 264.5, 9.0, 2.2);
    }
    field(d, info.filter(|p| !p.building.is_empty()).map_or(&m.name, |p| &p.building), 355.0, 254.5, 115.0, 2.8);
    field(d, title, 330.0, 284.5, 66.0, 2.5);
    for (i, label) in ["Изм.", "Кол.уч.", "Лист", "№ док.", "Подп.", "Дата"].into_iter().enumerate() {
        let x = [235.0, 245.0, 255.0, 265.0, 277.5, 290.0][i];
        field(d, label, x, 259.5, 9.0, 2.0);
    }
    for (label, x) in [("Стадия", 372.5), ("Лист", 387.5), ("Листов", 405.0)] {
        field(d, label, x, 264.5, 14.0, 2.0);
    }
    field(d, "Разраб.", 235.0, 264.5, 9.0, 2.1);
    field(d, "ГИП", 235.0, 269.5, 9.0, 2.1);
    field(d, "Н.контр.", 235.0, 274.5, 9.0, 2.1);
    field(d, &sheet.to_string(), 387.5, 272.5, 13.0, 2.8);
    if sheet == 1 {
        field(d, &sheets.to_string(), 405.0, 272.5, 18.0, 2.8);
    }
    field(d, if paper == super::systems::DiagramPaper::A4 { "Формат А4" } else { "Формат А3" }, 402.0, 294.5, 24.0, 2.0);
}
