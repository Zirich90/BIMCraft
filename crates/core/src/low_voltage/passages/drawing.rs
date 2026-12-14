use super::*;
use crate::{
    geom::P2,
    low_voltage::{
        diagram_layout::{PAPER, rectangle, stroke, text},
        spds,
    },
    pen::Pen,
    render::{Drawing, Prim, Rgb, View},
    xlsx::Cell,
};
use std::path::Path;
const INK: Rgb = Rgb(24, 31, 40);
pub(crate) fn symbols(d: &mut Drawing, m: &Model, p: &Passage, place: impl FnOnce(&mut Drawing, f32) -> (f32, f32)) {
    let pt = P2(p.at[0], p.at[1]);
    let scale = d.k * crate::sheet::DENSITY as f32;
    let (x, y) = d.view.px(pt);
    d.own(p.opening.and_then(|g| m.elements.id(g)).or_else(|| m.elements.id(p.host)));
    let color = if p.active() { INK } else { Rgb(165, 85, 0) };
    let r = 2.5 * scale;
    let ring = if p.shape == "round" { circle(x, y, r) } else { vec![(x - r, y - r), (x + r, y - r), (x + r, y + r), (x - r, y + r)] };
    d.push(Prim::Fill { rings: vec![ring.clone()], color: crate::render::PAPER });
    d.stroke(ring, Pen::PROJECTION, color, None, true);
    for (dx, dy) in [(r, 0.), (0., r)] {
        d.stroke(vec![(x - dx, y - dy), (x + dx, y + dy)], Pen::PROJECTION, color, None, false);
    }
    let prev = d.text_override.replace(spds::text_type(m));
    let h = 2.5 * scale;
    let at = place(d, d.text_width(&p.mark, h) / 2.);
    d.text(&p.mark, at, h, color);
    d.text_override = prev;
    d.own(None);
}
fn circle(x: f32, y: f32, r: f32) -> Vec<(f32, f32)> {
    (0..64)
        .map(|i| {
            let (a, b) = (i as f32 * std::f32::consts::TAU / 64.).sin_cos();
            (x + a * r, y + b * r)
        })
        .collect()
}
fn sheet(m: &Model, p: &Passage, i: usize, total: usize) -> Drawing {
    let mut d = Drawing::new(View { scale: 5., cx: 210., cy: 148.5, width: 2100, height: 1485, angle: 0. });
    spds::a3(&mut d, m, "Задание на устройство отверстий", i, total);
    let host = m.elements.id(p.host).unwrap_or_default();
    let (kind, location) = match m.elements.get(host) {
        Some(Element::Wall(w)) => (
            "Стена",
            format!(
                "От начала стены {:.0} мм  /  от основания {:.0} мм",
                (P2(p.at[0], p.at[1]) - w.start).dot((w.end - w.start).unit()),
                p.at[2] - m.base_z(w)
            ),
        ),
        _ => ("Перекрытие", format!("X {:.0} мм   Y {:.0} мм", p.at[0], p.at[1])),
    };
    text(&mut d, &format!("{}    /    {} №{}    /    {}", p.mark, kind, host, p.status_ru()), 30., 20., 4.5, INK);
    let k = [1., 2., 5., 10., 20., 50., 100., 200.].into_iter().find(|k| p.width / k <= 150. && p.height / k <= 116.).unwrap_or(200.);
    let (a, b) = ((p.width / k / 2.) as f32, (p.height / k / 2.) as f32);
    let (x, y) = (120., 110.);
    if p.shape == "round" {
        d.stroke(circle(x * 5., y * 5., a * 5.), Pen::PROJECTION, INK, None, true);
    } else {
        rectangle(&mut d, x - a, y - b, 2. * a, 2. * b);
    }
    stroke(&mut d, &[(x - a - 8., y), (x + a + 8., y)], true);
    stroke(&mut d, &[(x, y - b - 8.), (x, y + b + 8.)], true);
    for u in [x - a, x + a] {
        stroke(&mut d, &[(u, y + b + 1.), (u, y + b + 16.)], false);
        stroke(&mut d, &[(u - 2., y + b + 14.), (u + 2., y + b + 10.)], false);
    }
    stroke(&mut d, &[(x - a - 3., y + b + 12.), (x + a + 3., y + b + 12.)], false);
    text(&mut d, &format!("{}{:.0}", if p.shape == "round" { "Ø" } else { "" }, p.width), x - 4., y + b + 8., 3., INK);
    if p.shape == "rect" {
        for v in [y - b, y + b] {
            stroke(&mut d, &[(x + a + 1., v), (x + a + 16., v)], false);
            stroke(&mut d, &[(x + a + 10., v + 2.), (x + a + 14., v - 2.)], false);
        }
        stroke(&mut d, &[(x + a + 12., y - b - 3.), (x + a + 12., y + b + 3.)], false);
        text(&mut d, &format!("{:.0}", p.height), x + a + 15., y, 3., INK);
    }
    text(&mut d, &format!("М 1:{k}    /    Размеры в мм"), 30., 34., 3., INK);
    text(&mut d, &location, 30., 201., 3.5, INK);
    text(&mut d, &format!("Центр    X {:.0}    Y {:.0}    Z {:.0} мм", p.at[0], p.at[1], p.at[2]), 30., 212., 3.5, INK);
    if let Some(product) = &p.product {
        let note = format!("{}    /    {}    /    EI {}    /    до {} %", product.article, product.source, product.ei, product.max_fill);
        let h = 3_f32.min(15. * 365. / d.text_width(&note, 15.).max(1.));
        text(&mut d, &note, 30., 225., h, INK);
    }
    for (j, (name, val)) in [
        ("Альбом", &p.album),
        ("Отверстие", &p.size()),
        ("Раздел трассы", &p.installer),
        ("Закладная", &p.insert),
        ("Заделка", &p.seal),
        ("Огнестойкость", &p.rating),
        ("Согласование", &p.reference),
        ("Резерв / занято", &format!("{} % / {:.1} %", p.reserve, p.fill(m).unwrap_or_default())),
        ("Системы", &p.systems(m).into_iter().collect::<Vec<_>>().join(", ")),
        ("Проверка", &p.issue(m).unwrap_or_else(|| "Без замечаний".into())),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 40. + j as f32 * 17.;
        rectangle(&mut d, 235., y, 170., 17.);
        text(&mut d, name, 238., y + 8., 3., INK);
        let h = 3_f32.min(15. * 115. / d.text_width(val, 15.).max(1.));
        text(&mut d, val, 288., y + 8., h, INK);
    }
    d
}
pub(super) fn report(s: &mut Session, p: &Value) -> R {
    let c = "passage_schedule";
    only(c, p, &["album", "path"])?;
    let album = string(c, p, "album")?;
    let m = &s.model;
    let selected: Vec<_> = m.passages.iter().filter(|r| album.as_ref().is_none_or(|v| v == &r.album)).collect();
    let materials: Vec<_> = m
        .passages
        .iter()
        .filter(|r| album.as_ref().is_none_or(|v| v == &r.installer))
        .flat_map(|r| {
            r.work_rows().map(move |(work,name)| json!({"work":work,"status":r.status_ru(),"album":r.installer,"mark":r.mark,"article":r.article(),"name":name,"quantity":1}))
        })
        .collect();
    let mut rows = vec![];
    let mut table = vec![];
    for r in &selected {
        let mut row = json!(r);
        row["fill_percent"] = json!(r.fill(m));
        row["systems"] = json!(r.systems(m));
        row["issue"] = json!(r.issue(m));
        row["host_id"] = json!(m.elements.id(r.host));
        row["route_ids"] = json!(r.routes.iter().filter_map(|g| m.elements.id(*g)).collect::<Vec<_>>());
        table.push(vec![
            Cell::Text(r.mark.clone()),
            Cell::Text(r.album.clone()),
            Cell::Text(r.status_ru().into()),
            Cell::Text(row["host_id"].to_string()),
            Cell::Text(r.size()),
            Cell::Number(r.at[0]),
            Cell::Number(r.at[1]),
            Cell::Number(r.at[2]),
            Cell::Number(r.reserve),
            r.fill(m).map_or(Cell::Empty, Cell::Number),
            Cell::Text(r.installer.clone()),
            Cell::Text(r.article().to_owned()),
            Cell::Text(r.product.as_ref().map_or_else(String::new, |v| v.source.clone())),
            r.product.as_ref().map_or(Cell::Empty, |v| Cell::Number(v.max_fill)),
            r.product.as_ref().map_or(Cell::Empty, |v| Cell::Number(f64::from(v.ei))),
            Cell::Text(r.insert.clone()),
            Cell::Text(r.seal.clone()),
            Cell::Text(r.rating.clone()),
            Cell::Text(r.reference.clone()),
            Cell::Text(r.systems(m).into_iter().collect::<Vec<_>>().join(", ")),
            Cell::Text(row["issue"].as_str().unwrap_or_default().into()),
        ]);
        rows.push(row);
    }
    if let Some(path) = string(c, p, "path")? {
        let path = Path::new(&path);
        let bytes = match path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_lowercase().as_str() {
            "pdf" => {
                let sheets: Vec<_> = selected.iter().filter(|p| p.status != "blocked").collect();
                if !(1..=64).contains(&sheets.len()) {
                    return Err("Для PDF выберите от 1 до 64 проходок".into());
                }
                let pages: Vec<_> = sheets.iter().enumerate().map(|(i, r)| sheet(m, r, i + 1, sheets.len())).collect();
                crate::pdf::pdf(&pages.iter().map(|d| (d, PAPER)).collect::<Vec<_>>())
            }
            "ods" => {
                let headings = [
                    "Марка",
                    "Альбом",
                    "Статус",
                    "Конструкция",
                    "Размер",
                    "X",
                    "Y",
                    "Z",
                    "Резерв, %",
                    "Занято, %",
                    "Раздел трассы",
                    "Код решения",
                    "Основание подбора",
                    "Макс. заполнение, %",
                    "EI изделия, мин",
                    "Закладная",
                    "Заделка",
                    "Огнестойкость",
                    "Согласование",
                    "Системы",
                    "Проверка",
                ]
                .map(str::to_owned);
                crate::ods::spreadsheet("Проходки", &headings, &table)
            }
            _ => return Err("Выберите PDF или ODS".into()),
        };
        crate::autosave::atomic_write_bytes(path, &bytes)?;
    }
    Ok(json!({"rows":rows,"materials":materials}))
}
