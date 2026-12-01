//! Project and level reports derived from physical cables and electrical line membership.

use crate::commands::{MAX_FILE, R, bad, level_param, only, other_files, string};
use crate::engine::{Command, Files, Session};
use crate::library::Kind;
use crate::model::{Element, Guid, MAX_POINTS, Model};
use crate::xlsx::Cell;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const JOURNAL: &str = "cable_journal";
const SPEC: &str = "spec_export";

pub(crate) const SPEC_EXPORT: Command = other_files(
    SPEC,
    "Export Network Specification",
    "{path: .ods, scope?: project|level, level?: name|id|GUID} write one sheet with grouped equipment, cables, carriers and OKL, numbering positions within each system",
    spec_export,
    Files::Write,
);

pub(super) fn network_name(line: &super::lines::ElectricalLine) -> &str {
    if line.system.trim().is_empty() { line.system_profile().map_or("", |profile| profile.code()) } else { line.system.trim() }
}

#[derive(Clone, Default)]
struct Cable {
    length: f64,
    carriers: BTreeMap<Guid, f64>,
}

struct NetworkLine {
    id: u64,
    system: String,
    okl: bool,
    equipment: Vec<Guid>,
    routes: Vec<Guid>,
}

struct Networks {
    lines: Vec<NetworkLine>,
    cables: BTreeMap<Guid, Cable>,
}

impl Networks {
    fn collect(model: &Model, level: Option<Guid>, command: &str) -> Result<Self, String> {
        let mut lines = Vec::new();
        let mut cables = BTreeMap::<Guid, Cable>::new();
        let mut references = 0;
        for (id, _, element) in model.elements.with_guids() {
            let Element::ElectricalLine(line) = element else { continue };
            references += line.segments.len() + line.members().count() + line.isolators.len();
            if references > 4 * MAX_POINTS {
                return Err(bad(command, "too many network memberships; select a smaller project scope"));
            }
            let equipment = line
                .members()
                .chain(line.isolators.iter().copied())
                .filter(
                    |guid| matches!(model.elements.get(*guid), Some(Element::Component(c)) if level.is_none_or(|level| c.level == level)),
                )
                .collect::<Vec<_>>();
            let mut seen = BTreeSet::new();
            let routes = line
                .segments
                .iter()
                .map(|&segment| super::lines::route_head(model, segment))
                .filter(|&head| seen.insert(head))
                .collect::<Vec<_>>();
            for &head in &routes {
                cables.entry(head).or_default();
            }
            let system = network_name(line);
            lines.push(NetworkLine {
                id,
                system: system.into(),
                okl: line.system_profile().is_some_and(super::systems::System::requires_okl),
                equipment,
                routes,
            });
        }

        let mut active = BTreeSet::new();
        for (id, guid, element) in model.elements.with_guids() {
            let Element::Wire(wire) = element else { continue };
            if level.is_some_and(|level| wire.level != level) {
                continue;
            }
            let owner = wire.feeder.as_ref().map_or(guid, |feeder| feeder.wire);
            let head = super::lines::route_head(model, owner);
            let Some(cable) = cables.get_mut(&head) else { continue };
            let geometry = model.run_geom(element).ok_or_else(|| bad(command, format!("wire {id} has no physical geometry")))?;
            active.insert(head);
            let length = geometry.length();
            cable.length += length;
            if let Some(carrier) = wire.carrier {
                *cable.carriers.entry(carrier).or_default() += length;
            }
        }
        cables.retain(|head, cable| {
            if let Some(Element::Wire(wire)) = model.elements.get(*head) {
                cable.length *= 1.0 + wire.reserve / 100.0;
            }
            active.contains(head)
        });
        for line in &mut lines {
            line.routes.retain(|head| cables.contains_key(head));
        }
        lines.retain(|line| level.is_none() || !line.equipment.is_empty() || !line.routes.is_empty());
        Ok(Self { lines, cables })
    }
}

pub(super) fn scoped_journal(s: &Session, p: &Value, scope: &str) -> R {
    let model = &s.model;
    let level = match scope {
        "project" if p["id"].is_null() => None,
        "project" => return Err(bad(JOURNAL, "id is only used for line or level scope")),
        "level" if !p["id"].is_null() => Some(level_param(JOURNAL, model, &json!({"level":p["id"]}), "level")?),
        "level" => return Err(bad(JOURNAL, "give the level as id")),
        _ => return Err(bad(JOURNAL, "scope must be line, level or project")),
    };
    let mode = string(JOURNAL, p, "mode")?.unwrap_or_else(|| "segments".into());
    if !matches!(mode.as_str(), "line" | "segments") {
        return Err(bad(JOURNAL, "mode must be segments or line"));
    }
    let networks = Networks::collect(model, level, JOURNAL)?;
    let mut rows = Vec::new();
    let mut carrier_systems = BTreeMap::<Guid, BTreeMap<&str, bool>>::new();
    for line in &networks.lines {
        let section = if line.okl { "OKL" } else { "Cables" };
        let mut total = Cable::default();
        for &head in &line.routes {
            let cable = &networks.cables[&head];
            if mode == "segments" {
                rows.push(json!({"id":model.elements.id(head),"guid":head,"line":line.id,"system":line.system,"section":section,
                    "length":crate::commands::hundredth(cable.length),"carrier_paths":carrier_paths(model,&cable.carriers)}));
            } else {
                total.length += cable.length;
                for (&carrier, &length) in &cable.carriers {
                    *total.carriers.entry(carrier).or_default() += length;
                }
            }
            for &carrier in cable.carriers.keys() {
                carrier_systems.entry(carrier).or_default().entry(&line.system).and_modify(|okl| *okl |= line.okl).or_insert(line.okl);
            }
        }
        if mode == "line" {
            rows.push(json!({"id":line.id,"line":line.id,"system":line.system,"section":section,
                "length":crate::commands::hundredth(total.length),"carrier_paths":carrier_paths(model,&total.carriers)}));
        }
    }
    let carriers: Vec<_> = carrier_systems
        .into_iter()
        .map(|(guid, systems)| {
            let section = if systems.values().any(|&okl| okl) { "OKL" } else { "Carriers" };
            json!({"id":model.elements.id(guid),"guid":guid,"systems":systems.keys().collect::<Vec<_>>(),"section":section})
        })
        .collect();
    Ok(json!({"scope":scope,"level":level,"rows":rows,"carriers":carriers}))
}

fn carrier_paths(model: &Model, carriers: &BTreeMap<Guid, f64>) -> Vec<Value> {
    carriers
        .iter()
        .map(|(&guid, &length)| json!({"carrier":model.elements.id(guid),"guid":guid,"meters":crate::commands::hundredth(length / 1000.0)}))
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Section {
    Equipment,
    Cables,
    Carriers,
    Okl,
}

impl Section {
    fn title(self) -> &'static str {
        match self {
            Self::Equipment => "Оборудование и изделия",
            Self::Cables => "Кабели",
            Self::Carriers => "КНС",
            Self::Okl => "ОКЛ",
        }
    }
}

struct Entry {
    quantity: f64,
    carriers: BTreeMap<Guid, f64>,
    shared_by: BTreeSet<String>,
}

fn spec_export(s: &mut Session, p: &Value) -> R {
    only(SPEC, p, &["path", "scope", "level"])?;
    let path = string(SPEC, p, "path")?.ok_or_else(|| bad(SPEC, "give an ODS path"))?;
    let path = Path::new(&path);
    if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("ods")) {
        return Err(bad(SPEC, "path must end in .ods"));
    }
    let level = match string(SPEC, p, "scope")?.as_deref().unwrap_or("project") {
        "project" if p["level"].is_null() => None,
        "level" if !p["level"].is_null() => Some(level_param(SPEC, &s.model, p, "level")?),
        _ => return Err(bad(SPEC, "use project scope or level scope with a level")),
    };
    let model = &s.model;
    let networks = Networks::collect(model, level, SPEC)?;
    let mut members = BTreeMap::<(&str, Guid), Section>::new();
    let mut affiliations = BTreeMap::<Guid, BTreeMap<&str, (f64, bool)>>::new();
    let mut counted = BTreeSet::new();
    for line in &networks.lines {
        members.extend(line.equipment.iter().map(|guid| ((line.system.as_str(), *guid), Section::Equipment)));
        for &head in &line.routes {
            let section = if line.okl { Section::Okl } else { Section::Cables };
            members.entry((line.system.as_str(), head)).and_modify(|old| *old = (*old).max(section)).or_insert(section);
            if counted.insert((line.system.as_str(), head)) {
                for (&carrier, &length) in &networks.cables[&head].carriers {
                    let value = affiliations.entry(carrier).or_default().entry(&line.system).or_default();
                    value.0 += length;
                    value.1 |= line.okl;
                }
            }
        }
    }
    for (_, guid, element) in model.elements.with_guids() {
        if let Element::Component(component) = element
            && let Some(provision) = &component.provision
            && level.is_none_or(|level| component.level == level)
        {
            members.insert((provision.system.trim(), guid), Section::Equipment);
        }
    }
    let mut shared = BTreeMap::new();
    for (carrier, systems) in affiliations {
        let Some((&owner, _)) = systems.iter().max_by(|a, b| a.1.1.cmp(&b.1.1).then(a.1.0.total_cmp(&b.1.0)).then(b.0.cmp(a.0))) else {
            continue;
        };
        let section = if systems.values().any(|(_, okl)| *okl) { Section::Okl } else { Section::Carriers };
        members.insert((owner, carrier), section);
        shared.insert(carrier, systems.keys().filter(|&&system| system != owner).map(|system| (*system).to_owned()).collect::<Vec<_>>());
    }
    if members.len() > 4 * MAX_POINTS {
        return Err(bad(SPEC, "too many materials; select a smaller scope"));
    }

    let mut groups = BTreeMap::new();
    let mut excluded = BTreeSet::new();
    for ((system, guid), section) in members {
        let element = model.elements.get(guid).ok_or_else(|| bad(SPEC, "a network item is missing"))?;
        if crate::ods::placeholder_element(model, element) {
            excluded.insert(model.elements.id(guid));
            continue;
        }
        let (kind, name, designation, unit, quantity) = match element {
            Element::Component(c) => (
                Kind::FamilyType,
                format!("{}: {}", c.family, c.type_name),
                "",
                "шт.",
                f64::from(c.provision.as_ref().map_or(1, |provision| provision.quantity)),
            ),
            Element::Wire(wire) => {
                (Kind::Type("wire".into()), wire.type_name.clone(), wire.cable.as_str(), "м", networks.cables[&guid].length / 1000.0)
            }
            Element::CableCarrier(carrier) => (
                Kind::Type("cablecarrier".into()),
                carrier.type_name.clone(),
                "",
                "м",
                model.run_geom(element).ok_or_else(|| bad(SPEC, "a carrier has no geometry"))?.length() / 1000.0,
            ),
            _ => continue,
        };
        let library = model
            .library
            .id(&kind, &name)
            .and_then(|id| model.library.get(id))
            .ok_or_else(|| bad(SPEC, format!("missing catalogue type {name}")))?;
        let key = (system, section, name, designation, unit, library.guid);
        let entry = groups.entry(key).or_insert_with(|| Entry { quantity: 0.0, carriers: BTreeMap::new(), shared_by: BTreeSet::new() });
        entry.quantity += quantity;
        if let Some(cable) = networks.cables.get(&guid) {
            for (&carrier, &length) in &cable.carriers {
                *entry.carriers.entry(carrier).or_default() += length;
            }
        }
        if let Some(systems) = shared.get(&guid) {
            entry.shared_by.extend(systems.iter().cloned());
        }
    }

    let headings = ["Поз.", "Наименование", "Тип/марка", "Код продукции", "Поставщик", "Ед. изм.", "Кол.", "Примечание"].map(str::to_owned);
    let mut rows = Vec::new();
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by(|(a, _), (b, _)| {
        a.0.cmp(b.0)
            .then(a.1.cmp(&b.1))
            .then_with(|| super::diagram_layout::natural_label(&a.2, &b.2))
            .then(a.3.cmp(b.3))
            .then(a.5.cmp(&b.5))
    });
    let mut previous = None;
    let mut position = 0;
    let mut systems = 0;
    let mut items = 0;
    let mut bytes = 0;
    for ((system, section, name, designation, unit, guid), entry) in groups {
        if previous.is_none_or(|(old, _)| old != system) {
            position = 0;
            systems += 1;
        }
        if previous != Some((system, section)) {
            let display = if system.is_empty() { "Без системы" } else { system };
            rows.push(vec![Cell::Empty, Cell::Text(format!("{display} / {}", section.title()))]);
            previous = Some((system, section));
        }
        position += 1;
        items += 1;
        let (_, library) = model.library.by_guid(guid).ok_or_else(|| bad(SPEC, "catalogue type changed"))?;
        let product = library.product.clone().unwrap_or_default();
        let mut notes: Vec<_> = entry
            .carriers
            .iter()
            .map(|(&carrier, &length)| {
                format!("КНС {} — {} м", model.elements.id(carrier).unwrap_or_default(), crate::commands::hundredth(length / 1000.0))
            })
            .collect();
        if !entry.shared_by.is_empty() {
            notes.push(format!("Совместно с {}", entry.shared_by.into_iter().collect::<Vec<_>>().join(", ")));
        }
        let row = vec![
            Cell::Number(f64::from(position)),
            Cell::Text(if product.description.is_empty() { name } else { product.description }),
            Cell::Text(if designation.is_empty() { product.brand } else { designation.to_owned() }),
            Cell::Text(product.article),
            Cell::Text(product.manufacturer),
            Cell::Text(unit.to_owned()),
            Cell::Number(crate::commands::hundredth(entry.quantity)),
            Cell::Text(notes.join("; ")),
        ];
        for cell in &row {
            if let Cell::Text(text) = cell {
                if text.len() > crate::ods::MAX_CELL || text.chars().any(|c| c < ' ' && !matches!(c, '\t' | '\r' | '\n')) {
                    return Err(bad(SPEC, "a specification cell is too long or contains control characters"));
                }
                bytes += text.len();
            }
        }
        if bytes as u64 > MAX_FILE / 16 {
            return Err(bad(SPEC, "specification cells exceed the report limit"));
        }
        rows.push(row);
    }
    if rows.len() >= crate::ods::MAX_ROWS {
        return Err(bad(SPEC, "too many specification rows"));
    }
    let bytes = crate::ods::spreadsheet("Спецификация", &headings, &rows);
    if bytes.len() as u64 > MAX_FILE {
        return Err(bad(SPEC, "specification exceeds the file size limit"));
    }
    crate::autosave::atomic_write_bytes(path, &bytes).map_err(|error| bad(SPEC, error))?;
    Ok(json!({"systems":systems,"items":items,"excluded":excluded,"level":level}))
}
