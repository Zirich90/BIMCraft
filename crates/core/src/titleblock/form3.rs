//! СПДС, ГОСТ Р 21.101-2026, приложения Е и Ж. Coordinates in paper mm.
use super::*;

fn line(tb: &mut TitleBlock, a: (f64, f64), b: (f64, f64), pen: Pen) {
    tb.lines.push(Stroke { points: vec![P2(a.0, a.1), P2(b.0, b.1)], closed: false, pen, color: None });
}

fn label(tb: &mut TitleBlock, x: f64, y: f64, size: f64, text: &str) {
    tb.texts.push(Text {
        at: P2(x, y - size / 2.),
        text: text.into(),
        size,
        align: Align::Center,
        color: None,
        angle: 0.,
        width_factor: 1.,
    });
}

/// Editable project family. The binding margin and format label are relative to the paper.
pub fn template() -> TitleBlock {
    let mut tb = TitleBlock {
        width: 185.,
        height: 55.,
        font: crate::text::ISOCPEUR.into(),
        spds_form3: true,
        lines: vec![],
        texts: vec![],
        ..Default::default()
    };
    let heavy = Pen::BORDER;
    for x in [0., 20., 40., 55., 65., 185.] {
        line(&mut tb, (x, 0.), (x, 55.), heavy);
    }
    for x in [10., 30.] {
        line(&mut tb, (x, 30.), (x, 55.), heavy);
    }
    for y in [0., 15., 30., 45., 55.] {
        line(&mut tb, (if y == 15. || y == 45. { 65. } else { 0. }, y), (185., y), heavy);
    }
    for i in [1, 2, 3, 4, 5, 7, 8, 9, 10] {
        let y = f64::from(i) * 5.;
        line(&mut tb, (0., y), (65., y), if i == 7 { heavy } else { Pen::FINE });
    }
    line(&mut tb, (135., 0.), (135., 30.), heavy);
    for x in [150., 165.] {
        line(&mut tb, (x, 15.), (x, 30.), heavy);
    }
    line(&mut tb, (135., 25.), (185., 25.), heavy);
    for (x, text) in [(5., "Изм."), (15., "Кол.уч."), (25., "Лист"), (35., "№ док."), (47.5, "Подп."), (60., "Дата")]
    {
        label(&mut tb, x, 32.5, 2., text);
    }
    for (x, text) in [(142.5, "Стадия"), (157.5, "Лист"), (175., "Листов")] {
        label(&mut tb, x, 27.5, 2.5, text);
    }
    for (x, y, size, text) in [
        (125., 50., 3.5, "{PROJECT_NUMBER}"),
        (125., 37.5, 3.5, "{PROJECT}"),
        (100., 22.5, 3.5, "{BUILDING}"),
        (100., 7.5, 3.5, "{SHEET_NAME}"),
        (142.5, 20., 3.5, "{PROJECT_STATUS}"),
        (157.5, 20., 3.5, "{SHEET_NUMBER}"),
        (175., 20., 3.5, "{SHEET_COUNT}"),
        (160., 7.5, 3.5, "{ORGANIZATION}"),
        (10., 27.5, 2.5, "Разраб."),
        (30., 27.5, 2.5, "{AUTHOR}"),
        (60., 27.5, 2.0, "{ISSUE_DATE}"),
        (10., 22.5, 2.5, "Проверил"),
        (30., 22.5, 2.5, "{CHECKED_BY}"),
        (10., 7.5, 2.5, "Н. контр."),
        (30., 7.5, 2.5, "{NORM_CONTROL}"),
        (10., 2.5, 2.5, "ГИП"),
        (30., 2.5, 2.5, "{CHIEF_ENGINEER}"),
    ] {
        label(&mut tb, x, y, size, text);
    }
    for (key, label) in [("CHECKED_BY", "Проверил"), ("NORM_CONTROL", "Н. контроль"), ("CHIEF_ENGINEER", "ГИП")] {
        tb.fields.push(Field { key: key.into(), label: label.into(), scope: Scope::Sheet, default: String::new() });
    }
    tb
}

// Only the printed values depend on the scope. Never overwrite the sheet identifier.
pub(super) fn numbering(m: &Model, g: crate::ids::Guid, out: &mut BTreeMap<String, String>) {
    out.insert("SHEET_COUNT".into(), String::new());
    let Some(name) = m.numbering_set(g) else { return };
    let mut sheets = m.print_sets[name].views.iter().copied().filter(|&id| m.sheet(id).is_some());
    let first = sheets.next();
    let count = 1 + sheets.count();
    page_numbers(out, first == Some(g), count);
}

pub(crate) fn page_numbers(out: &mut BTreeMap<String, String>, first: bool, count: usize) {
    if count == 1 {
        out.insert("SHEET_NUMBER".into(), String::new());
    }
    if first {
        out.insert("SHEET_COUNT".into(), count.to_string());
    }
}

// Balance complete words across the cell. Measure glyph advances once, including
// the chosen font's spaces, so Cyrillic names stay centred in both canvas and PDF.
fn wrap(layout: &crate::text::Layout, rows: usize) -> String {
    let chars = &layout.lines[0].chars;
    let words: Vec<_> = chars.split(|c| c.ch == ' ').filter(|w| !w.is_empty()).collect();
    let breaks = |limit: f64| {
        let mut start = 0.;
        let mut lines = Vec::new();
        for word in &words {
            let last = word.last().unwrap();
            if last.x + last.advance - start > limit && word[0].x > start {
                start = word[0].x;
                lines.push(word[0].index);
            }
        }
        lines
    };
    let mut lo = layout.width / rows as f64;
    let mut hi = layout.width;
    while hi - lo > 0.05 {
        let mid = (lo + hi) * 0.5;
        if breaks(mid).len() >= rows {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let mut lines = breaks(hi).into_iter().peekable();
    chars
        .iter()
        .map(|c| {
            if lines.peek() == Some(&(c.index + 1)) {
                lines.next();
                '\n'
            } else {
                c.ch
            }
        })
        .collect()
}

pub(super) fn fitted(t: &Text, font: &str, text: &str) -> crate::text::Layout {
    let width = match t.text.as_str() {
        "{PROJECT_NUMBER}" | "{PROJECT}" => 116.,
        "{BUILDING}" | "{SHEET_NAME}" => 66.,
        "{ORGANIZATION}" => 46.,
        "{SHEET_NUMBER}" | "{PROJECT_STATUS}" => 13.,
        "{SHEET_COUNT}" | "{AUTHOR}" | "{CHECKED_BY}" | "{NORM_CONTROL}" | "{CHIEF_ENGINEER}" => 18.,
        "{ISSUE_DATE}" | "Кол.уч." | "№ док." => 9.,
        _ => return t.layout(font, text),
    };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut fit = t.clone();
    let mut layout = t.layout(font, &text);
    if layout.width <= width {
        return layout;
    }
    let multiline = matches!(t.text.as_str(), "{PROJECT}" | "{BUILDING}" | "{SHEET_NAME}" | "{ORGANIZATION}")
        && t.align == Align::Center
        && t.angle == 0.
        && t.size <= 3.5;
    let mut shown = text.clone();
    if multiline && text.contains(' ') {
        shown = wrap(&layout, 2);
        let two = fit.layout(font, &shown);
        if two.width > width * 1.2 {
            let three = wrap(&layout, 3);
            fit.size = fit.size.min(2.5);
            let smaller = fit.layout(font, &three);
            if smaller.width < two.width {
                shown = three;
                layout = smaller;
            } else {
                fit.size = t.size;
                layout = two;
            }
        } else {
            layout = two;
        }
    }
    if layout.width > width {
        fit.width_factor *= width / layout.width;
        layout = fit.layout(font, &shown);
    }
    // The template anchor denotes the baseline of a single line. Move the lines
    // around its original cap-height centre without changing the stored anchor.
    let dy = (t.size - layout.size - layout.lines.last().unwrap().top) / 2.;
    for line in &mut layout.lines {
        line.baseline += dy;
        line.top += dy;
        if t.align == Align::Center {
            for c in &mut line.chars {
                c.x += (layout.width - line.width) / 2.;
            }
        }
    }
    layout
}

pub(crate) fn additional(d: &mut Drawing, size: &str, paper: P2, first: bool) {
    let mut tb = TitleBlock { lines: vec![], texts: vec![], font: crate::text::ISOCPEUR.into(), ..Default::default() };
    for x in [8., 13.] {
        line(&mut tb, (x, 5.), (x, 90.), Pen::BORDER);
    }
    for y in [5., 30., 65., 90.] {
        line(&mut tb, (8., y), (20., y), Pen::BORDER);
    }
    let mut rotated = |x, y, text: &str| {
        tb.texts.push(Text {
            at: P2(x + 1.25, y),
            text: text.into(),
            size: 2.5,
            angle: 90.,
            align: Align::Center,
            width_factor: 1.,
            color: None,
        });
    };
    rotated(10.5, 17.5, "Инв. № подл.");
    rotated(10.5, 47.5, "Подп. и дата");
    rotated(10.5, 77.5, "Взам. инв. №");
    if first {
        rotated(7.5, 122.5, "Согласовано");
        line(&mut tb, (5., 90.), (20., 90.), Pen::BORDER);
        for x in [5., 10., 15.] {
            line(&mut tb, (x, 90.), (x, 155.), Pen::BORDER);
        }
        for y in [110., 130., 145., 155.] {
            line(&mut tb, (10., y), (20., y), Pen::BORDER);
        }
        line(&mut tb, (5., 155.), (10., 155.), Pen::BORDER);
    }
    label(&mut tb, paper.0 - 20., 2.5, 2.5, &format!("Формат {}", size.replace('A', "А")));
    draw(d, &tb, P2(0., 0.), &BTreeMap::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_keep_their_words_and_fit_in_the_printed_rows() {
        let tb = template();
        let t = tb.texts.iter().find(|t| t.text == "{SHEET_NAME}").unwrap();
        for (rows, name) in [
            (1, "План сети связи"),
            (2, "План размещения оборудования сети связи"),
            (3, "План размещения оборудования и прокладки кабелей системы видеонаблюдения первого этажа"),
        ] {
            let layout = fitted(t, &tb.font, name);
            assert_eq!(layout.lines.len(), rows, "{name}");
            assert!(layout.width <= 66.001);
            let lines: Vec<String> = layout.lines.iter().map(|line| line.chars.iter().map(|c| c.ch).collect()).collect();
            assert_eq!(lines.join(" "), name);
            for line in &layout.lines {
                let start = line.chars.first().unwrap().x;
                assert!((start * 2. + line.width - layout.width).abs() < 1e-6);
                let baseline = t.at.1 + t.size - line.baseline;
                assert!(baseline - layout.size * 0.3 > 0.5 && baseline + layout.size < 14.5);
            }
        }
    }

    #[test]
    fn document_code_stays_whole_and_short_names_are_unchanged() {
        let tb = template();
        let t = tb.texts.iter().find(|t| t.text == "{PROJECT_NUMBER}").unwrap();
        assert_eq!(fitted(t, &tb.font, "ИОС5.ГЧ"), t.layout(&tb.font, "ИОС5.ГЧ"));
        let long = "Пример-ИОС5.ГЧ".repeat(5);
        let layout = fitted(t, &tb.font, &long);
        assert_eq!(layout.lines.len(), 1);
        assert!(layout.width <= 116.001);
        assert_eq!(layout.lines[0].chars.iter().map(|c| c.ch).collect::<String>(), long);
    }
}

/// ГОСТ Р 21.101-2026, приложение Е, форма 6. Local origin at lower left.
pub(crate) fn continuation() -> TitleBlock {
    let mut tb =
        TitleBlock { width: 185., height: 15., font: crate::text::ISOCPEUR.into(), lines: vec![], texts: vec![], ..Default::default() };
    for x in [0., 10., 20., 30., 40., 55., 65., 175., 185.] {
        line(&mut tb, (x, 0.), (x, 15.), Pen::BORDER);
    }
    for y in [0., 15.] {
        line(&mut tb, (0., y), (185., y), Pen::BORDER);
    }
    line(&mut tb, (0., 5.), (65., 5.), Pen::BORDER);
    line(&mut tb, (0., 10.), (65., 10.), Pen::FINE);
    line(&mut tb, (175., 8.), (185., 8.), Pen::BORDER);
    for (x, text) in [(5., "Изм."), (15., "Кол.уч."), (25., "Лист"), (35., "№ док."), (47.5, "Подп."), (60., "Дата")]
    {
        label(&mut tb, x, 2.5, 2., text);
    }
    label(&mut tb, 120., 7.5, 3.5, "{PROJECT_NUMBER}");
    label(&mut tb, 180., 11.5, 2.5, "Лист");
    label(&mut tb, 180., 4., 3.5, "{SHEET_NUMBER}");
    tb
}
