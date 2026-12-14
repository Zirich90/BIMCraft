//! Quantity ownership is determined before filtering or folding equal catalogue rows.
use super::systems::{System, section_for_name};
use crate::{
    commands::{R, edit, only},
    engine::{Command, Session},
    model::{Element, Guid, Id, Model},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub name: String,
    pub systems: Vec<String>,
}
pub fn defaults() -> Vec<Group> {
    [
        ("Общие системы", &["ots", "sot", "skud", "lan", "sks", "intercom"][..]),
        ("Противопожарные системы", &["sps", "soue", "mgn", "suppression"][..]),
    ]
    .into_iter()
    .map(|(name, systems)| Group { name: name.into(), systems: systems.iter().map(|s| s.to_string()).collect() })
    .collect()
}
pub fn layout(m: &Model) -> Vec<Group> {
    if m.spec_groups.is_empty() { defaults() } else { m.spec_groups.clone() }
}
pub fn key(s: &str) -> String {
    match s.trim().to_lowercase().as_str() {
        "ос" => "ots".into(),
        "вн" => "sot".into(),
        _ => section_for_name(s.trim()).to_lowercase(),
    }
}
pub fn label(code: &str) -> &str {
    match code {
        "ots" => "ОС / ОТС",
        "sot" => "ВН / СОТ",
        "skud" => "СКУД",
        "lan" => "ЛВС",
        "sks" => "СКС",
        "intercom" => "Двусторонняя связь",
        "sps" => "СПС",
        "soue" => "СОУЭ",
        "mgn" => "МГН",
        "suppression" => "Пожаротушение",
        "shared" => "Общее оборудование",
        "unclassified" => "Без системы",
        _ => code,
    }
}
pub(crate) const COMMAND: Command = edit(
    "spec_structure",
    "Specification structure",
    &[],
    "{groups:[{name:string,systems:[system]}]} Ordered specification groups. First participating group owns shared assemblies. Use [] to restore defaults.",
    apply,
);
pub fn check(groups: &[Group]) -> Result<(), String> {
    let mut names = BTreeSet::new();
    let mut systems = BTreeSet::new();
    if groups.len() > 64 {
        return Err("Не более 64 групп спецификации.".into());
    }
    let invalid = |s: &str| s.trim().is_empty() || s.chars().count() > 80 || s.chars().any(char::is_control);
    for g in groups {
        if invalid(&g.name) || !names.insert(g.name.trim().to_lowercase()) || g.systems.is_empty() {
            return Err("Задайте уникальное имя группы и хотя бы одну систему.".into());
        }
        for s in &g.systems {
            if invalid(s) || !systems.insert(key(s)) || systems.len() > 256 {
                return Err(format!("Проверьте систему «{s}». Каждая система входит только в одну группу."));
            }
        }
    }
    Ok(())
}
fn apply(s: &mut Session, p: &Value) -> R {
    only("spec_structure", p, &["groups"])?;
    let mut groups: Vec<Group> = serde_json::from_value(p["groups"].clone()).map_err(|e| e.to_string())?;
    check(&groups)?;
    for g in &mut groups {
        g.name = g.name.trim().into();
        for name in &mut g.systems {
            *name = key(name);
        }
    }
    s.model_mut().spec_groups = groups;
    Ok(json!({"groups":layout(&s.model)}))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Bucket {
    pub order: usize,
    pub category: usize,
    pub group: String,
    pub section: String,
}
/// Positions are one-based and refer to the final, sorted specification.
#[derive(Clone, Copy)]
pub enum Cause {
    Object(Guid),
    Position(usize),
}

pub struct Warning {
    pub cause: Cause,
    pub message: String,
    pub product: Option<Value>,
    pub ids: Vec<Id>,
}

/// Same diagnostics as export, with their sources retained for navigation.
pub fn review(m: &Model) -> Result<(bool, Vec<Warning>), String> {
    let mut spec = super::ods::specification(m, None, None)?;
    let warnings = spec
        .causes
        .into_iter()
        .zip(spec.diagnostics)
        .map(|(cause, message)| {
            let ids = match cause {
                Cause::Object(g) => m.elements.id(g).into_iter().collect(),
                Cause::Position(n) => spec.table.ids[n - 1].clone(),
            };
            let product = match cause {
                Cause::Position(n) if !spec.items[n - 1]["type_guid"].is_null() => Some(spec.items[n - 1].take()),
                _ => None,
            };
            Warning { cause, message, ids, product }
        })
        .collect();
    Ok((!spec.table.rows.is_empty(), warnings))
}

pub(super) struct Plan {
    pub buckets: BTreeMap<Guid, Bucket>,
    pub references: Vec<Value>,
    pub diagnostics: Vec<(Cause, String)>,
    pub visible: BTreeSet<Guid>,
}
type Systems = BTreeMap<Guid, BTreeSet<String>>;

fn protected(s: &str) -> bool {
    System::named(s).is_some_and(System::requires_okl) || key(s) == "soue"
}
fn param<'a>(e: &'a Element, name: &str) -> Option<&'a str> {
    e.params()?.get(name)?.as_str().map(str::trim).filter(|s| !s.is_empty())
}
pub(super) fn plan(m: &Model, included: &Systems, sections: &Systems, filter: Option<&str>, level: Option<Guid>) -> Plan {
    let groups = layout(m);
    let order: BTreeMap<_, _> =
        groups.iter().enumerate().flat_map(|(i, g)| g.systems.iter().enumerate().map(move |(j, s)| (key(s), (i, j)))).collect();
    let rank = |s: &str| order.get(&key(s)).copied().unwrap_or((groups.len(), 0));
    let group = |s: &str| groups.get(rank(s).0).map_or_else(|| label(&key(s)).to_owned(), |g| g.name.clone());
    let mut out = Plan { buckets: BTreeMap::new(), references: vec![], diagnostics: vec![], visible: BTreeSet::new() };
    let sharing = super::lines::RingSharing::for_model(m);
    let mut modes = BTreeMap::<Guid, BTreeSet<bool>>::new();
    for (id, g, e) in m.elements.with_guids() {
        if let Element::Wire(r) = e {
            modes.entry(r.carrier.unwrap_or(g)).or_default().insert(sharing.voice(m, id));
        }
    }

    for (&g, names) in included {
        let Some(e) = m.elements.get(g) else { continue };
        if level.is_some() && m.level_of(e) != level {
            continue;
        }
        let Some(codes) = sections.get(&g) else { continue };
        let previous = out.diagnostics.len();
        let primary = codes.iter().min_by_key(|s| rank(s)).map(String::as_str).unwrap_or("unclassified");
        let mut owner = primary;
        let mut kind = rank(primary).1;
        let mut section = if codes.len() > 1 { "shared".to_owned() } else { primary.to_owned() };
        if matches!(e, Element::CableCarrier(_) | Element::Wire(_)) {
            let carrier = match e {
                Element::Wire(r) => r.carrier.or_else(|| m.elements.get(r.feeder.as_ref()?.wire)?.run()?.carrier),
                _ => Some(g),
            };
            let host = carrier.and_then(|c| m.elements.get(c));
            let card = host.and_then(|e| super::assemblies::recipe(m, e)).filter(|c| c.target == "okl");
            let is_carrier = matches!(e, Element::CableCarrier(_));
            let okl = card.is_some()
                || carrier.and_then(|c| sections.get(&c)).is_some_and(|v| v.iter().any(|s| protected(s)))
                || names.iter().any(|s| protected(s))
                || codes.iter().any(|s| protected(s))
                || host.and_then(|e| param(e, "ОКЛ")).is_some();
            if is_carrier || okl {
                let root = carrier.unwrap_or(g);
                let assignments = sections.get(&root).unwrap_or(codes);
                let occupants = included.get(&root).unwrap_or(names);
                owner = assignments.iter().min_by_key(|s| rank(s)).map_or(primary, String::as_str);
                let owner_group = group(owner);
                if okl {
                    let execution = card
                        .map(|c| format!("{} · {} · {} мин", c.name, c.key(), c.minutes))
                        .unwrap_or_else(|| host.and_then(|v| param(v, "ОКЛ")).unwrap_or("Исполнение не задано").into());
                    let certificate =
                        card.map(|c| c.certificate.as_str()).or_else(|| host.and_then(|v| param(v, "Сертификат ОКЛ"))).unwrap_or("");
                    let placement = host.and_then(Element::run).map_or("Без КНС", |r| &r.type_name);
                    let separate = if modes.get(&root).is_some_and(|set| set.contains(&true)) { " · СОУЭ 100 В" } else { "" };
                    section = format!("{owner_group} / ОКЛ · {execution} · {placement}{separate}");
                    if !certificate.is_empty() {
                        section.push_str(" · ");
                        section.push_str(certificate);
                    }
                    kind = 1001;
                    if (is_carrier || carrier.is_none()) && (execution == "Исполнение не задано" || certificate.is_empty())
                    {
                        let location = if is_carrier { "" } else { " · Без КНС" };
                        out.diagnostics.push((
                            Cause::Object(g),
                            format!("№{}{location} · Уточните исполнение и сертификат ОКЛ", m.elements.id(g).unwrap_or_default()),
                        ));
                    }
                } else {
                    kind = 1000;
                    section = format!("{owner_group} / КНС");
                }
                if is_carrier {
                    if occupants.iter().any(|s| protected(s)) && occupants.iter().any(|s| !protected(s)) {
                        out.diagnostics.push((
                            Cause::Object(g),
                            format!("КНС №{} · Проверьте совместимость обычных и огнестойких линий", m.elements.id(g).unwrap_or_default()),
                        ));
                    }
                    if modes.get(&root).is_some_and(|set| set.len() > 1) {
                        out.diagnostics.push((
                            Cause::Object(g),
                            format!("КНС №{} · СОУЭ 100 В требует отдельной прокладки", m.elements.id(g).unwrap_or_default()),
                        ));
                    }
                    let others: BTreeSet<_> = assignments.iter().map(|s| group(s)).filter(|name| *name != owner_group).collect();
                    for other in others {
                        if filter.is_none_or(|s| group(s) == other && assignments.contains(&key(s))) {
                            out.references
                                .push(json!({"group":other,"owner":owner_group,"section":section,"carrier":m.elements.id(g),"guid":g}));
                        }
                    }
                }
            }
        }
        let visible = filter.is_none_or(|f| {
            let matches = |s: &str| s == f || System::named(s).is_some_and(|v| super::systems::matches_name(v, f));
            if kind >= 1000 {
                key(owner) == key(f) && (key(f) != "soue" || System::named(f).is_none() || names.iter().any(|s| matches(s.as_str())))
            } else {
                names.iter().any(|s| matches(s.as_str())) || codes.contains(&key(f)) && System::named(f).is_none()
            }
        });
        if visible {
            out.visible.insert(g);
        } else {
            out.diagnostics.truncate(previous);
        }
        let bucket = Bucket { order: rank(owner).0, category: kind, group: group(owner), section };
        out.buckets.insert(g, bucket);
    }

    out
}

/// Printed body row, in mm from the top of the zero-based page.
pub struct PrintedRow {
    pub page: usize,
    pub position: usize,
    pub top: f32,
    pub height: f32,
    pub incomplete: bool,
}

/// Separate untitled A3 document. Preview and PDF consume the same geometry.
pub struct SpecificationProof {
    pub pages: Vec<crate::render::Drawing>,
    pub rows: Vec<PrintedRow>,
    pub ready: bool,
}

impl SpecificationProof {
    pub fn save_pdf(&self, path: &std::path::Path) -> Result<(), String> {
        let refs: Vec<_> = self.pages.iter().map(|page| (page, super::ods::SPECIFICATION_PAPER)).collect();
        let bytes = crate::pdf::pdf(&refs);
        if bytes.len() as u64 > crate::commands::MAX_FILE {
            return Err("PDF превышает допустимый размер".into());
        }
        crate::autosave::atomic_write_bytes(path, &bytes)
    }
}

pub fn specification_proof(m: &Model, code: &str) -> Result<SpecificationProof, String> {
    let mut local;
    let m = if m.spds_enabled() && m.language == crate::language::Language::Russian {
        m
    } else {
        local = m.clone();
        local.language = crate::language::Language::Russian;
        local.low_voltage_graphics.spds = Some(true);
        &local
    };
    let spec = super::ods::specification(m, None, None)?;
    let table = spec.presentation();
    if table.rows.is_empty() {
        return Err("В спецификации пока нет позиций".into());
    }
    let mut rows = Vec::with_capacity(spec.items.len());
    let pages = super::ods::layout_specification(m, &table, Some(code.trim()), |page, position, top, height| {
        let incomplete = spec.items[position - 1]["missing_product_fields"].as_array().is_some_and(|a| !a.is_empty());
        rows.push(PrintedRow { page, position, top, height, incomplete });
    })?;
    Ok(SpecificationProof { pages, rows, ready: spec.ready() })
}
