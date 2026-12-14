//! Print the same numbered connections that the Data workspace shows.

use super::diagram_layout::{PAPER, rectangle, stroke, text};
use super::sks::{Endpoint, PortSide, Row, device};
use crate::model::Model;
use crate::render::{Drawing, Rgb, View};

const ROWS: usize = 14;
const INK: Rgb = Rgb(25, 25, 25);
const MUTED: Rgb = Rgb(85, 85, 85);

pub(super) fn pdf(model: &Model, rows: &[Row]) -> Result<Vec<u8>, String> {
    let total = rows.len().div_ceil(ROWS);
    if !(1..=64).contains(&total) {
        return Err(if total == 0 { "No port connections to draw".into() } else { "Structured cabling diagram exceeds 64 sheets".into() });
    }
    let mut pages = Vec::with_capacity(total);
    for (page, rows) in rows.chunks(ROWS).enumerate() {
        let mut d = Drawing::new(View { scale: 5.0, cx: 210.0, cy: 148.5, width: 2100, height: 1485, angle: 0.0 });
        rectangle(&mut d, 10.0, 10.0, 400.0, 277.0);
        text(&mut d, "Структурная схема СКС", 17.0, 22.0, 4.2, INK);
        text(&mut d, &format!("Лист {} / {}", page + 1, total), 363.0, 22.0, 2.7, INK);
        for (x, label) in [(20.0, "Коммутатор"), (150.0, "Патч-панель"), (280.0, "Розетка / коммутатор")]
        {
            text(&mut d, label, x, 40.0, 3.2, INK);
        }
        for (i, row) in rows.iter().enumerate() {
            let y = 55.0 + i as f32 * 14.7;
            if let Some(patch) = row.patch {
                node(&mut d, model, patch, 150.0, y, true)?;
                if row.switch.is_some() {
                    stroke(&mut d, &[(131.0, y), (150.0, y)], !row.front_routed);
                }
                if row.outlet.is_some() {
                    stroke(&mut d, &[(261.0, y), (280.0, y)], !row.rear_routed);
                }
            } else {
                stroke(&mut d, &[(131.0, y), (280.0, y)], !row.front_routed);
            }
            if let Some(end) = row.switch {
                node(&mut d, model, end, 20.0, y, false)?;
            }
            if let Some(end) = row.outlet {
                node(&mut d, model, end, 280.0, y, false)?;
            }
        }
        text(&mut d, "Штриховая линия — связь задана, кабель ещё не проложен.", 20.0, 276.0, 2.5, MUTED);
        pages.push(d);
    }
    let refs: Vec<_> = pages.iter().map(|page| (page, PAPER)).collect();
    Ok(crate::pdf::pdf(&refs))
}

fn node(d: &mut Drawing, model: &Model, end: Endpoint, x: f32, y: f32, patch: bool) -> Result<(), String> {
    let info = device(model, end.device).ok_or("Network device is missing")?;
    let mut label: String = info.name.chars().filter(|c| !c.is_control()).take(105).collect();
    let mut trimmed = label.len() != info.name.len();
    while crate::font::width(&label, 2.6) + crate::font::width("…", 2.6) > 105.0 {
        label.pop();
        trimmed = true;
    }
    if trimmed {
        label.push('…');
    }
    let suffix = match end.side {
        PortSide::Outlet => "гнездо",
        _ => "порт",
    };
    let port = if patch { format!("{:02} перед / {:02} зад", end.port, end.port) } else { format!("{suffix} {:02}", end.port) };
    rectangle(d, x, y - 5.8, 111.0, 11.6);
    text(d, &label, x + 3.0, y - 1.6, 2.6, INK);
    text(d, &port, x + 3.0, y + 3.1, 2.4, MUTED);
    Ok(())
}
