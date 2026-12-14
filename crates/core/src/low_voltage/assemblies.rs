//! Versioned installation recipes. A placed object keeps its selected revision.
mod estimate;
mod selection;
mod stock;
pub use selection::priority;
pub(crate) use selection::{AUTO, SELECT, STOCK};
pub(super) use stock::complete_tube;
mod takeoff;
#[cfg(test)]
mod tests;
mod writer;
use crate::{
    commands::{R, edit, edit_files, ids_param, only, other, parameter},
    engine::{Command, Files, Session},
    model::{Element, Guid, Id, Model},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};
pub(super) use takeoff::Takeoff;
pub(super) use writer::{merge_workbook, write_to_workbook};
const FIELD: &str = "BIMCraft_Монтаж";
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Book {
    pub cards: BTreeMap<String, Card>,
    pub path: Option<PathBuf>,
}
impl Book {
    pub fn empty(&self) -> bool {
        self.cards.is_empty() && self.path.is_none()
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Card {
    pub code: String,
    pub version: u32,
    pub name: String,
    pub target: String,
    pub host_type: String,
    pub base: String,
    pub cables: Vec<String>,
    pub pitch_mm: u32,
    pub minutes: u32,
    pub certificate: String,
    pub source: String,
    pub parts: Vec<Part>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub name: String,
    pub article: String,
    #[serde(default)]
    pub manufacturer: String,
    pub unit: String,
    pub quantity: f64,
    pub rule: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_rub: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labor_min: Option<f64>,
}
impl Default for Part {
    fn default() -> Self {
        Self {
            name: String::new(),
            article: String::new(),
            manufacturer: String::new(),
            unit: "шт.".into(),
            quantity: 1.,
            price_rub: None,
            labor_min: None,
            rule: "each".into(),
        }
    }
}
fn valid(s: &str) -> bool {
    s.len() <= 512 && !s.chars().any(char::is_control)
}
impl Card {
    pub fn key(&self) -> String {
        format!("{}@{}", self.code, self.version)
    }
    pub fn carrier(&self) -> bool {
        matches!(self.target.as_str(), "carrier" | "okl")
    }
    pub fn mounts(&self) -> bool {
        self.parts.iter().any(|p| matches!(p.rule.as_str(), "mount" | "rail" | "console"))
    }
    pub fn support_kind(&self) -> Option<&str> {
        self.parts.iter().map(|p| p.rule.as_str()).find(|r| matches!(*r, "rail" | "console"))
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.code.trim().is_empty()
            || self.code.trim() != self.code
            || self.code.contains('@')
            || self.version == 0
            || self.name.trim().is_empty()
            || ![&self.code, &self.name, &self.host_type, &self.base, &self.certificate, &self.source].iter().all(|s| valid(s))
        {
            return Err("Проверьте код, версию, название и длину полей решения.".into());
        }
        if !self.carrier() && !matches!(self.target.as_str(), "device" | "passage") {
            return Err("Неизвестный вид сборки.".into());
        }
        if self.parts.is_empty()
            || self.parts.len() > 128
            || self.cables.len() > 128
            || self.cables.iter().any(|s| !valid(s) || s.trim().is_empty() || s.contains(';'))
        {
            return Err("Укажите от 1 до 128 комплектующих и проверьте марки кабелей.".into());
        }
        if self.target == "okl"
            && (self.certificate.trim().is_empty()
                || self.minutes == 0
                || self.cables.is_empty()
                || self.host_type.trim().is_empty()
                || self.source.trim().is_empty())
        {
            return Err("Для ОКЛ укажите тип КНС, марки кабелей, время, сертификат и источник.".into());
        }
        if self.minutes > 1440
            || (!self.carrier() && (!self.cables.is_empty() || self.pitch_mm != 0))
            || self.pitch_mm != 0 && !(100..=20000).contains(&self.pitch_mm)
        {
            return Err("Проверьте время и шаг креплений КНС (100–20000 мм).".into());
        }
        if let Some(rule) = self.support_kind()
            && self.parts.iter().any(|p| matches!(p.rule.as_str(), "rail" | "console" | "mount") && p.rule != rule)
        {
            return Err("Разделите подвесы, консоли и полные комплекты креплений.".into());
        }
        let mut seen = BTreeSet::new();
        for p in &self.parts {
            if p.name.trim().is_empty()
                || p.unit.trim().is_empty()
                || ![&p.name, &p.article, &p.manufacturer, &p.unit].iter().all(|s| valid(s))
                || p.price_rub.is_some_and(|v| !(0.0..=1e9).contains(&v))
                || p.labor_min.is_some_and(|v| !(0.0..=1e6).contains(&v))
                || !(p.quantity > 0. && p.quantity <= 1e6)
                || !(p.rule == "each" || self.carrier() && matches!(p.rule.as_str(), "metre" | "mount" | "rail" | "console"))
            {
                return Err("Проверьте название, единицу, норму и способ подсчёта комплектующего.".into());
            }
            if !seen.insert((&p.manufacturer, if p.article.is_empty() { &p.name } else { &p.article }, &p.rule)) {
                return Err(format!("Повторная позиция {}", p.name));
            }
        }
        Ok(())
    }
}
pub(crate) const SAVE: Command = edit(
    "assembly_save",
    "Save installation assembly",
    &[],
    "{code,version,name,target:carrier|okl|device|passage,host_type?,base?,cables?:[string],pitch_mm?,minutes?,certificate?,source?,parts:[{name,article,manufacturer?,rule:each|metre|mount|rail|console,quantity,unit,price_rub?,labor_min?}]} Add an immutable revision.",
    save,
);
pub(crate) const APPLY: Command = edit(
    "assembly_apply",
    "Apply installation assembly",
    &[],
    "{key:code@version|null,ids:[id|GUID]} or {key,passage:mark}. Null removes the assignment.",
    apply,
);
pub(crate) const LIST: Command =
    other("assembly_catalogue", "Installation assemblies", "{} Show the linked Writer file, revisions and assignments.", list);
pub(crate) const INSPECT: Command = crate::commands::other_files(
    "assembly_inspect",
    "Preview installation library",
    "{path:.ods} Read without linking or changing the project.",
    writer::inspect,
    Files::Read,
);
pub(crate) const IMPORT: Command = edit_files(
    "assembly_import",
    "Import installation assemblies",
    &[],
    "{path:.ods,keys?:[code@version],expected?:object} Selected revisions do not change the link. Merge and link a spreadsheet. Existing revisions are immutable.",
    writer::import,
    Files::Read,
);
pub(crate) const EXPORT: Command = edit_files(
    "assembly_export",
    "Export installation assemblies",
    &[],
    "{path:.ods,update?:bool,keys?:[code@version]} Create and link a spreadsheet, or update the linked file without losing foreign changes.",
    writer::export,
    Files::Write,
);
fn insert(cards: &mut BTreeMap<String, Card>, card: Card) -> Result<(), String> {
    card.validate()?;
    let key = card.key();
    if let Some(old) = cards.get(&key)
        && old != &card
    {
        return Err(format!("Версия {key} уже существует. Создайте новую версию."));
    }
    cards.insert(key, card);
    Ok(())
}
fn save(s: &mut Session, p: &Value) -> R {
    let card: Card = serde_json::from_value(p.clone()).map_err(|e| e.to_string())?;
    let key = card.key();
    insert(&mut s.model_mut().assemblies.cards, card)?;
    Ok(json!({"key":key}))
}
pub fn assigned(e: &Element) -> Option<&str> {
    e.params()?.get(FIELD)?.as_str().filter(|s| !s.is_empty())
}
pub(super) fn recipe<'a>(m: &'a Model, e: &Element) -> Option<&'a Card> {
    m.assemblies.cards.get(assigned(e)?)
}
pub(super) fn edge(m: &Model, r: &crate::model::Run) -> f64 {
    r.params.get(FIELD).and_then(Value::as_str).and_then(|key| m.assemblies.cards.get(key)).map_or(f64::INFINITY, Card::edge)
}
pub(super) fn support(m: &Model, r: &crate::model::Run) -> Option<super::hardware::Supports> {
    let mut cfg = r.supports;
    if let Some(c) = r.params.get(FIELD).and_then(Value::as_str).and_then(|key| m.assemblies.cards.get(key)) {
        if c.pitch_mm != 0 {
            cfg.get_or_insert_with(Default::default).pitch = f64::from(c.pitch_mm);
        } else if c.mounts() {
            cfg.get_or_insert_with(Default::default);
        }
    }
    cfg
}
fn list(s: &mut Session, p: &Value) -> R {
    only("assembly_catalogue", p, &[])?;
    let ids: BTreeMap<_, _> = s.model.elements.iter().filter_map(|(&id, e)| assigned(e).map(|k| (id, k))).collect();
    let marks: BTreeMap<_, _> = s.model.passages.iter().filter_map(|v| v.assembly.as_ref().map(|k| (&v.mark, k))).collect();
    Ok(json!({"catalogue":s.model.assemblies,"elements":ids,"passages":marks}))
}
fn compatible(m: &Model, c: &Card, e: &Element) -> Result<(), String> {
    let (ty, base) = match e {
        Element::CableCarrier(r) if c.carrier() => (&r.type_name, &r.mount),
        Element::Component(d) if c.target == "device" && d.is_placed() => (&d.type_name, &d.mount),
        _ => return Err("Вид сборки не соответствует выбранному объекту.".into()),
    };
    stock::geometry(m, e, c)?;
    check_host(m, c, ty, base.as_ref().map(|v| v.host))
}
fn check_host(m: &Model, c: &Card, ty: &str, base: Option<Guid>) -> Result<(), String> {
    if !c.host_type.is_empty() && c.host_type != ty {
        return Err(format!("Нужен тип «{}», выбран «{ty}».", c.host_type));
    }
    let actual = base.and_then(|g| m.elements.get(g)).map_or("free", Element::category);
    if !c.base.is_empty() && c.base != actual {
        return Err(format!("Требуется основание {}, сейчас {actual}.", c.base));
    }
    Ok(())
}
fn apply(s: &mut Session, p: &Value) -> R {
    let cmd = "assembly_apply";
    only(cmd, p, &["ids", "passage", "key"])?;
    let key = match p.get("key") {
        Some(Value::Null) => None,
        Some(Value::String(k)) if s.model.assemblies.cards.contains_key(k) => Some(k.clone()),
        _ => return Err("Выберите версию решения или null для снятия.".into()),
    };
    if let Some(mark) = p.get("passage") {
        if p.get("ids").is_some() {
            return Err("Выберите проходку или объекты.".into());
        }
        let passage = s.model_mut().passages.iter_mut().find(|v| mark == &v.mark).ok_or("Нет проходки с этой маркой.")?;
        passage.assembly = key.clone();
    } else {
        let ids = ids_param(cmd, &s.model, p)?;
        if ids.is_empty() {
            return Err("Выберите КНС или прибор.".into());
        }
        if key.is_some() && !s.model.parameters.contains_key(FIELD) {
            parameter(s, &json!({"name":FIELD,"categories":["component","cablecarrier"],"read_only":true}))?;
        }
        for id in ids {
            let Some(e @ (Element::CableCarrier(_) | Element::Component(_))) = s.model_mut().elements.get_mut(id) else {
                return Err("Выберите КНС или прибор.".into());
            };
            let params = e.params_mut().ok_or("Нет параметров объекта.")?;
            if let Some(k) = &key {
                params.insert(FIELD.into(), json!(k));
            } else {
                params.remove(FIELD);
            }
        }
    }
    check(&s.model)?;
    Ok(json!({"key":key,"ids":p["ids"],"passage":p["passage"]}))
}
pub(crate) fn check(m: &Model) -> Result<(), String> {
    let book = &m.assemblies;
    if book.empty() && !m.parameters.contains_key(FIELD) && !m.passages.iter().any(|p| p.assembly.is_some()) {
        return Ok(());
    }
    if book.cards.len() > 512
        || book.path.as_ref().is_some_and(|p| {
            p.as_os_str().len() > 4096
                || !p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("ods") || ext.eq_ignore_ascii_case("odt"))
        })
    {
        return Err("Проверьте путь к файлу и размер каталога (до 512 версий).".into());
    }
    let mut rows = 1;
    for (key, card) in &book.cards {
        card.validate()?;
        if card.key() != *key {
            return Err("Ключ версии не совпадает с карточкой.".into());
        }
        rows += card.parts.len() + 3;
    }
    if rows > crate::ods::MAX_ROWS {
        return Err("Слишком много строк базы монтажных решений.".into());
    }
    let mut sharing = None;
    for (&id, e) in m.elements.iter() {
        if let Some(key) = assigned(e) {
            let c = book.cards.get(key).ok_or_else(|| format!("Не найдена сборка {key}"))?;
            compatible(m, c, e).map_err(|err| format!("{id} · {err}"))?;
            if c.support_kind().is_some() {
                super::hardware::preview_supports(m, id, c)?;
            }
            if let Element::CableCarrier(r) = e
                && c.pitch_mm > 0
                && r.start.dist(r.end).hypot(r.end_offset.unwrap_or(r.offset) - r.offset) > f64::from(c.pitch_mm) * 9999.
            {
                return Err("Слишком много креплений на одном участке.".into());
            }
        }
        if let Element::Wire(w) = e
            && let Some(c) = w.carrier.and_then(|g| m.elements.get(g)).and_then(|host| recipe(m, host))
        {
            if !c.cables.is_empty() && !c.cables.contains(&w.cable) {
                return Err(format!("Кабель {id} «{}» не входит в {}.", w.cable, c.key()));
            }
            if stock::built_in(c) {
                if c.target == "okl" {
                    stock::check_wire(m, w)?;
                } else if sharing.get_or_insert_with(|| super::lines::RingSharing::for_model(m)).protected(m, id) != Some(false) {
                    return Err(format!("Для кабеля {id} требуется ОКЛ или уточнение системы."));
                }
            }
        }
    }
    for p in &m.passages {
        if let Some(key) = &p.assembly {
            let c = book.cards.get(key).filter(|c| c.target == "passage").ok_or("Нужна сборка проходки.")?;
            check_host(m, c, &p.shape, Some(p.host))?;
            if stock::marking(c) {
                stock::check_label(m, p, super::passages::required(m, p)?.into())?;
            }
        }
    }
    Ok(())
}
