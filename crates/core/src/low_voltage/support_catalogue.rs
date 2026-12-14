//! Screening of distributed dead load. A support's tributary span ends halfway to each neighbour.
use crate::{
    commands::{R, edit, ids_param, num, only},
    engine::{Command, Session},
    library::Kind,
    model::{Element, Id, Model},
    runs::Geom,
    view3d::{P3, dot, sub},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(crate) const COMMAND: Command = edit(
    "carrier_catalogue",
    "Support catalogue",
    &[],
    "{products?:[{kind:console|rail|clamp,manufacturer,article,length_mm,capacity_kn}],masses?:[{id:id|GUID,kg_m:number|null}]} Replace the project support list (empty restores stock) or set cable/carrier type mass per metre in the project catalogue.",
    apply,
);

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Product {
    pub kind: String,
    pub manufacturer: String,
    pub article: String,
    pub length_mm: f64,
    pub capacity_kn: f64,
}

pub fn stock() -> Vec<Product> {
    // https://www.dkc.ru/ru/catalog/459/ — BBL30 series, overall length and ETIM load.
    [("BBL3010", 137.), ("BBL3020", 237.), ("BBL3030", 337.)]
        .into_iter()
        .map(|(code, length_mm)| Product {
            kind: "console".into(),
            manufacturer: "ДКС".into(),
            article: code.into(),
            length_mm,
            capacity_kn: 0.7,
        })
        .collect()
}

pub(super) fn check(rows: &[Product]) -> Result<(), String> {
    let mut keys = BTreeSet::new();
    if rows.len() > 2000 {
        return Err("Слишком много изделий в каталоге креплений.".into());
    }
    for r in rows {
        if !matches!(r.kind.as_str(), "rail" | "console" | "clamp")
            || [&r.manufacturer, &r.article].iter().any(|s| s.trim().is_empty() || s.len() > 150 || s.chars().any(char::is_control))
            || !(1.0..=20000.).contains(&r.length_mm)
            || !(0.0001..=10000.).contains(&r.capacity_kn)
            || !keys.insert((r.manufacturer.trim(), r.article.trim()))
        {
            return Err("Проверьте вид опоры, производителя, уникальность артикула, длину и допустимую нагрузку.".into());
        }
    }
    Ok(())
}

fn apply(s: &mut Session, p: &Value) -> R {
    let c = "carrier_catalogue";
    only(c, p, &["products", "masses"])?;
    if let Some(rows) = p.get("products") {
        let rows: Vec<Product> = serde_json::from_value(rows.clone()).map_err(|e| e.to_string())?;
        check(&rows)?;
        s.model_mut().support_products = rows;
    }
    if let Some(rows) = p.get("masses") {
        let rows = rows.as_array().filter(|v| v.len() <= 2000).ok_or("Ожидается список масс типов.")?;
        let mut seen = BTreeSet::new();
        for row in rows {
            only(c, row, &["id", "kg_m"])?;
            let id = *ids_param(c, &s.model, row)?.first().ok_or("Выберите элемент.")?;
            let value = if row.get("kg_m") == Some(&Value::Null) {
                None
            } else {
                Some(num(c, row, "kg_m")?.filter(|v| *v > 0. && *v <= 1e6).ok_or("Укажите положительную массу в кг/м.")?)
            };
            let e = s.model.elements.get(id).ok_or("Нет элемента")?;
            let (Element::Wire(r) | Element::CableCarrier(r)) = e else {
                return Err("Выберите кабель или КНС.".into());
            };
            let kind = Kind::Type(e.category().into());
            let name = r.type_name.clone();
            let lib = &mut s.model_mut().library;
            let key = lib.id(&kind, &name).ok_or("Нет типа в каталоге")?;
            if !seen.insert(key) || lib.placeholder(&kind, &name) {
                return Err("Тип повторяется или удалён из каталога.".into());
            }
            let mut prod = lib.get(key).and_then(|v| v.product.clone()).unwrap_or_default();
            prod.mass_kg = value;
            lib.set_product(&kind, &name, Some(prod))?;
        }
    }
    Ok(json!({"products":s.model.support_products.len()}))
}

pub fn mass(m: &Model, id: Id) -> Option<f64> {
    let e = m.elements.get(id)?;
    let r = e.run()?;
    let entry = m.library.get(m.library.id(&Kind::Type(e.category().into()), &r.type_name)?)?;
    if entry.placeholder {
        return None;
    }
    entry.product.as_ref()?.mass_kg.filter(|v| *v > 0.)
}

#[derive(Clone, Serialize)]
pub struct Load {
    pub carrier: Id,
    pub at: P3,
    pub mass_kg: Option<f64>,
    pub force_kn: Option<f64>,
    pub status: &'static str,
    pub article: Option<String>,
    pub manufacturer: Option<String>,
    pub capacity_kn: Option<f64>,
    pub length_mm: Option<f64>,
}
pub(super) struct Span {
    carrier: Id,
    weights: Vec<(f64, f64, Option<f64>)>,
}
impl Span {
    pub fn new(m: &Model, id: Id, g: Geom) -> Self {
        let mut weights = vec![(0., g.length(), mass(m, id))];
        let guid = m.guid(id);
        let along = |p| dot(sub(p, g.a), g.frame().0);
        for (&wid, e) in m.elements.iter() {
            if matches!(e,Element::Wire(w) if w.carrier==Some(guid))
                && let Some(w) = m.run_geom(e)
            {
                let (a, b) = (along(w.a), along(w.b));
                weights.push((a.min(b), a.max(b), mass(m, wid)));
            }
        }
        Self { carrier: id, weights }
    }
    pub fn load(&self, rows: &[Product], kind: &str, length: f64, at: P3, range: [f64; 2]) -> Load {
        let mass_kg = self.weights.iter().try_fold(0., |sum, &(a, b, w)| {
            let covered = b.min(range[1]) - a.max(range[0]);
            if covered <= 0. { Some(sum) } else { Some(sum + covered * w? / 1000.) }
        });
        let force_kn = mass_kg.map(|mass| mass * 9.80665 / 1000.);
        let fits =
            |r: &&Product| r.kind == kind && if kind == "console" { r.length_mm >= length } else { (r.length_mm - length).abs() < 0.01 };
        let candidates = rows.iter().filter(fits);
        let order = |a: &&Product, b: &&Product| a.length_mm.total_cmp(&b.length_mm).then(a.capacity_kn.total_cmp(&b.capacity_kn));
        let selected = candidates.clone().filter(|r| force_kn.is_some_and(|f| f <= r.capacity_kn)).min_by(order);
        let best = selected.or_else(|| candidates.max_by(|a, b| a.capacity_kn.total_cmp(&b.capacity_kn)));
        let status = if force_kn.is_none() {
            "missing_mass"
        } else if best.is_none() {
            "no_product"
        } else if selected.is_none() {
            "overload"
        } else {
            "ok"
        };
        Load {
            carrier: self.carrier,
            at,
            mass_kg,
            force_kn,
            status,
            article: selected.map(|r| r.article.clone()),
            manufacturer: selected.map(|r| r.manufacturer.clone()),
            capacity_kn: best.map(|r| r.capacity_kn),
            length_mm: selected.map(|r| r.length_mm),
        }
    }
}
