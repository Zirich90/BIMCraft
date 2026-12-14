//! Product references from the manufacturers' catalogues. No network lookup at project load.
use super::*;
const PR: &str = "https://www.promrukav.ru/upload/promrukav_katalog_i_instrukcija_po_montazhu_okl_01-2026.pdf";
const IEK: &str = "https://www.iek.ru/upload/iblock/76a/dj6lf6g2r5eb7urfwqbj4wwg2qj856k5/5_kabelenesushchie-sistemy_final.pdf#page=60";
pub(super) const REVIEW: &str = "Сверьте сертификат и исполнение. Для ПР-ГТ нужны бетон, гофра ПВХ указанного артикула, Технокабель-НН ТУ 27.32.13-001-43000513-2020 и проверка креплений у вводов, поворотов и проходок.";
fn part(brand: &str, article: &str, name: String) -> Part {
    Part { manufacturer: brand.into(), article: article.into(), name, rule: "mount".into(), ..Default::default() }
}
pub(super) fn cards() -> &'static BTreeMap<String, Card> {
    static STOCK: std::sync::OnceLock<BTreeMap<String, Card>> = std::sync::OnceLock::new();
    STOCK.get_or_init(|| {
        let mut cards = BTreeMap::new();
        for (d, range, smo, pack, tube) in [
            (20, "19–20", "PR08.2534", "100", "PR.012031"),
            (25, "25–26", "PR08.2536", "100", "PR.012531"),
            (32, "31–32", "PR08.2537", "050", "PR.013231"),
        ] {
            let bracket = part("Промрукав", smo, format!("Скоба металлическая СМО {range} мм"));
            for (prefix, p, src) in [
                ("PR-SMO", bracket.clone(), format!("{PR}#page=64")),
                ("IEK-CF", part("IEK", &format!("CTA10D-CF{d}-K41-{pack}"), format!("Держатель с защёлкой CF Ø{d} мм, серый")), IEK.into()),
                (
                    "DKC-51",
                    part("DKC", &format!("510{d}"), format!("Держатель с защёлкой Ø{d} мм")),
                    format!("https://www.dkc.ru/ru/catalog/95/510{d}/"),
                ),
            ] {
                let card = Card {
                    code: format!("{prefix}-{d}"),
                    version: 1,
                    name: format!("{} · {}", p.manufacturer, p.name),
                    target: "carrier".into(),
                    host_type: format!("PVC {d}"),
                    source: src,
                    parts: vec![p],
                    ..Default::default()
                };
                cards.insert(card.key(), card);
            }
            {
                let mut cables = Vec::new();
                for mark in ["КПСнг(А)-FRLS", "КПСЭнг(А)-FRLS"] {
                    for pairs in [1, 2] {
                        for size in ["0,5", "0,75", "1", "1,5", "2,5"] {
                            cables.push(format!("{mark} {pairs}х2х{size}"));
                        }
                    }
                }
                let card = Card {
                    code: format!("PR-GT-{d}"),
                    version: 1,
                    name: format!("ОКЛ-ПР-Технокабель-НН · бетон · гофра {tube}"),
                    target: "okl".into(),
                    host_type: format!("PVC {d}"),
                    pitch_mm: 300,
                    minutes: 31,
                    certificate: "ССБК.RU.ПБ10.Н00574".into(),
                    source: format!("{PR}#page=152"),
                    cables,
                    parts: vec![
                        bracket,
                        part("Промрукав", "PR08.3481", "Дюбель металлический универсальный 5×30".into()),
                        part("Промрукав", "PR17.00345", "Саморез с прессшайбой усиленный ГОСТ 4,2×32".into()),
                    ],
                    ..Default::default()
                };
                cards.insert(card.key(), card);
            }
        }
        supports(&mut cards);
        let label = Card {
            code: "DKC-DM1202".into(),
            version: 1,
            name: "Маркировка готовой огнестойкой проходки".into(),
            target: "passage".into(),
            source: "https://www.dkc.ru/ru/catalog/1144/dm1202/".into(),
            parts: vec![Part {
                rule: "each".into(),
                ..part("DKC", "DM1202", "Маркировочная табличка для огнестойких проходок 120×90 мм".into())
            }],
            ..Default::default()
        };
        cards.insert(label.key(), label);
        cards
    })
}
pub(super) fn built_in(c: &Card) -> bool {
    if cards().get(&c.key()) == Some(c) {
        return true;
    }
    let Some(base) = cards().get(&format!("{}@1", c.code)) else { return false };
    let mut spec = c.clone();
    spec.version = 1;
    for p in &mut spec.parts {
        p.price_rub = None;
        p.labor_min = None;
    }
    &spec == base
}
fn product<'a>(m: &'a Model, kind: &str, ty: &str) -> Option<&'a crate::library::Product> {
    let id = m.library.id(&crate::library::Kind::Type(kind.into()), ty)?;
    m.library.get(id)?.product.as_ref()
}
pub(super) fn check_wire(m: &Model, w: &crate::model::Run) -> Result<(), String> {
    if let Some(p) = product(m, "wire", &w.type_name)
        && !p.manufacturer.trim().is_empty()
        && !p.manufacturer.to_lowercase().contains("технокабель-нн")
    {
        return Err(format!("Для ПР-ГТ нужен кабель Технокабель-НН, указан {}.", p.manufacturer));
    }
    Ok(())
}
fn article(c: &Card) -> &'static str {
    match c.host_type.as_str() {
        "PVC 20" => "PR.012031",
        "PVC 32" => "PR.013231",
        _ => "PR.012531",
    }
}
// Only the selected assembly specifies this tube. Other runs of the same type keep their own catalogue data.
pub(in crate::low_voltage) fn complete_tube(m: &Model, ids: &[Id], p: &mut crate::library::Product) {
    let Some(c) = ids.first().and_then(|id| m.elements.get(*id)).and_then(|e| recipe(m, e)) else { return };
    if c.target != "okl" || !built_in(c) || !ids.iter().all(|i| m.elements.get(*i).and_then(assigned) == Some(c.key().as_str())) {
        return;
    }
    if p.article.trim().is_empty() {
        p.article = article(c).into();
    }
    if p.brand.trim().is_empty() {
        p.brand = "ТУ 22.21.29-001-52715257-2017".into();
    }
    if p.manufacturer.trim().is_empty() {
        p.manufacturer = "Промрукав".into();
    }
    if p.description.trim().is_empty() {
        p.description = format!("Труба гофрированная ПВХ лёгкая с зондом Ø{} мм", c.host_type.trim_start_matches("PVC "));
    }
}
pub(super) fn geometry(m: &Model, e: &Element, c: &Card) -> Result<(), String> {
    if built_in(c) {
        let t = m.run_type(e).ok_or("Нет сечения КНС.")?;
        if c.support_kind().is_some() {
            let kind = if c.host_type.starts_with("Tray") { "Tray" } else { "Channel" };
            if t.round || t.material != "Metal" || format!("{kind} {} x {}", t.width, t.depth) != c.host_type {
                return Err("Проверьте размеры и материал лотка или короба.".into());
            }
            return Ok(());
        }
        let (label, material) = if c.host_type == "Steel 25" { ("Steel", "Metal") } else { ("PVC", "PVC") };
        if !t.round || t.material != material || t.width != t.depth || format!("{label} {}", t.width) != c.host_type {
            return Err("Сечение или материал трубы не соответствует держателю.".into());
        }
        if c.target == "okl"
            && let Some(p) = product(m, "cablecarrier", &c.host_type)
        {
            let tube = article(c);
            if (!p.article.trim().is_empty() && p.article.trim() != tube)
                || (!p.manufacturer.trim().is_empty() && !p.manufacturer.to_lowercase().contains("промрукав"))
            {
                return Err(format!("Для этой ОКЛ нужна гофра Промрукав {tube}."));
            }
        }
        if e.run().is_some_and(|r| r.supports.is_some_and(|s| s.mode != super::super::hardware::Mode::Fixed)) {
            return Err("Для подвесов и консолей нужна отдельная сборка.".into());
        }
    }
    Ok(())
}
pub(super) fn load(s: &mut Session, p: &Value) -> R {
    only("assembly_stock", p, &[])?;
    let book = &mut s.model_mut().assemblies.cards;
    let before = book.len();
    for c in cards().values() {
        insert(book, c.clone())?;
    }
    Ok(json!({"added":book.len()-before,"total":book.len()}))
}

fn supports(cards: &mut BTreeMap<String, Card>) {
    let mut add = |code: String, host: String, mut p: Part, rule: &str, source: String| {
        p.rule = rule.into();
        let c = Card {
            code,
            version: 1,
            name: format!("{} · {}", p.manufacturer, p.name),
            target: "carrier".into(),
            host_type: host,
            source,
            parts: vec![p],
            ..Default::default()
        };
        cards.insert(c.key(), c);
    };
    add(
        "PR-STEEL-25".into(),
        "Steel 25".into(),
        part("Промрукав", "PR08.2536", "Скоба металлическая СМО 25–26 мм".into()),
        "mount",
        format!("{PR}#page=64"),
    );
    for (width, article) in [(50, "PR08.2291"), (100, "PR08.2424"), (200, "PR08.2293")] {
        let host = format!("Tray {width} x 50");
        add(
            format!("PR-WALL-{width}"),
            host.clone(),
            part("Промрукав", article, format!("Кронштейн подвеса настенный {width} мм")),
            "console",
            "https://www.promrukav.ru/upload/documents/promrukav_trm_metallicheskie_lotki_2021.pdf#page=75".into(),
        );
        if width >= 100 {
            add(
                format!("IEK-WALL-{width}"),
                host.clone(),
                part("IEK", &format!("CLP1CW-{width}-1"), format!("Кронштейн настенный {width} мм")),
                "console",
                IEK.replace("#page=60", "#page=257"),
            );
            let sku = format!("BBL30{}", width / 10);
            add(
                format!("DKC-WALL-{width}"),
                host,
                part("DKC", &sku, format!("Консоль лёгкая {width} мм")),
                "console",
                format!("https://www.dkc.ru/ru/catalog/459/{}/", sku.to_lowercase()),
            );
        }
    }
    // The carrier model uses a crossbar 100 mm wider than the carrier.
    for (width, holder) in [(40, 200), (50, 200), (100, 200), (200, 300)] {
        let host = if width == 40 { "Channel 40 x 25".into() } else { format!("Tray {width} x 50") };
        for (suffix, finish) in [("", "оцинкованный"), ("-INOX", "AISI 304")] {
            add(
                format!("IEK-VH-{width}{suffix}"),
                host.clone(),
                part("IEK", &format!("CLW10-VH-{holder}{suffix}"), format!("Держатель горизонтальный {} мм, {finish}", holder + 50)),
                "rail",
                IEK.replace("#page=60", "#page=243"),
            );
        }
    }
}

pub(super) fn marking(c: &Card) -> bool {
    c.code == "DKC-DM1202" && built_in(c)
}
pub(super) fn check_label(m: &Model, p: &super::super::passages::Passage, minutes: u32) -> Result<(), String> {
    if !p.active() || p.product.as_ref().is_none_or(|v| v.ei == 0 || u32::from(v.ei) < minutes) {
        return Err("Для маркировки нужна согласованная огнестойкая проходка с подходящим EI.".into());
    }
    if let Some(issue) = p.issue(m) {
        return Err(issue);
    }
    Ok(())
}
