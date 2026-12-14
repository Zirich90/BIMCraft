use super::quantity::{Bucket, Cause};
use crate::commands::*;
use crate::engine::{Command, Files, Session};
use crate::font;
use crate::geom::P2;
use crate::library::Kind as LibKind;
use crate::model::{Element, Guid, Id, MAX_POINTS, Model};
use crate::pen::Pen;
use crate::render::{Drawing, Prim, Rgb};
use crate::sheet::{DENSITY, page};
use crate::{pdf, schedule};
use bimcraft_i18n::msg;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
const CELL_TEXT: f32 = 12.5;
const TITLE_TEXT: f32 = 17.5;
const PAD: f32 = 10.0;
const INK: Rgb = Rgb(25, 25, 25);

fn electrical_line_table(s: &mut Session, p: &Value) -> R {
    use crate::schedule::{Column, Kind, Table};
    let c = "electrical_line_table";
    if !p.is_object() {
        return Err(bad(c, "parameters must be an object"));
    }
    only(c, p, &["id", "system", "level", "path"])?;
    let m = &s.model;
    let selected = id_opt(c, p, "id")?.map(|guid| element_id(c, m, &json!(guid))).transpose()?;
    if selected.is_some_and(|id| !matches!(m.elements.get(id), Some(Element::ElectricalLine(_)))) {
        return Err(bad(c, "select an electrical line"));
    }
    let system = string(c, p, "system")?;
    let level = p.get("level").filter(|v| !v.is_null()).map(|_| level_param(c, m, p, "level")).transpose()?;
    let path = string(c, p, "path")?;
    if let Some(path) = &path
        && (path.trim().is_empty() || !path.to_lowercase().ends_with(".csv") && !path.to_lowercase().ends_with(".xlsx"))
    {
        return Err(bad(c, "path must end in .csv or .xlsx"));
    }
    let columns = [
        ("Line", Kind::Number),
        ("Line GUID", Kind::Text),
        ("System", Kind::Text),
        ("Level", Kind::Text),
        ("Role", Kind::Text),
        ("Order", Kind::Number),
        ("Id", Kind::Number),
        ("GUID", Kind::Text),
        ("Mark", Kind::Text),
        ("Family", Kind::Text),
        ("Type", Kind::Text),
        ("Terminals", Kind::Text),
        ("Placeholder", Kind::YesNo),
    ];
    let mut table = Table {
        columns: columns.into_iter().map(|(heading, kind)| Column { heading: heading.into(), kind }).collect(),
        rows: Vec::new(),
        ids: Vec::new(),
        totals: None,
    };
    let mut groups = BTreeMap::<(String, Option<Guid>, Id), Vec<usize>>::new();
    let mut devices = BTreeSet::new();
    let (mut line_count, mut terminal_count, mut bytes) = (0, 0, 0);
    for (&id, element) in m.elements.iter() {
        let Element::ElectricalLine(line) = element else { continue };
        if selected.is_some_and(|chosen| chosen != id) || system.as_ref().is_some_and(|system| !line.matches_system(system)) {
            continue;
        }
        line_count += 1;
        if line_count > MAX_POINTS {
            return Err(bad(c, format!("at most {MAX_POINTS} lines per table")));
        }
        let mut terminals = BTreeMap::<Guid, Vec<Value>>::new();
        for guid in &line.terminals {
            let Some(Element::ElectricalTerminal(t)) = m.elements.get(*guid) else { continue };
            terminals.entry(t.device).or_default().push(json!({
                "id":m.elements.id(*guid),"guid":guid,"name":t.name,"purpose":t.purpose,
                "address":t.address,"load_ma":t.load_ma,"limit_ma":t.limit_ma,
            }));
        }
        let ordered = line.order(m);
        let marks = line.document_marks(m, &ordered);
        let addressed = ordered.iter().copied().enumerate().map(|(i, guid)| (guid, Some(i)));
        let isolators = line.isolators.iter().copied().map(|guid| (guid, None));
        for (guid, order) in addressed.chain(isolators) {
            let Some(Element::Component(device)) = m.elements.get(guid) else { continue };
            if level.is_some_and(|level| device.level != level) {
                continue;
            }
            let attached = terminals.remove(&guid).unwrap_or_default();
            terminal_count += attached.len();
            if table.rows.len() >= MAX_POINTS || terminal_count > MAX_POINTS {
                return Err(bad(c, format!("at most {MAX_POINTS} rows and copied terminals per table")));
            }
            let device_id = m.elements.id(guid).unwrap_or_default();
            let row = vec![
                json!(id),
                json!(m.guid(id)),
                json!(line.system),
                json!(m.level(device.level).map(|l| &l.name)),
                json!(if guid == line.source {
                    "source"
                } else if order.is_none() {
                    "isolator"
                } else {
                    "device"
                }),
                json!(order.map(|i| i + 1)),
                json!(device_id),
                json!(guid),
                json!(order.and_then(|i| marks.get(i).cloned()).or_else(|| super::marking::document_mark(m, device))),
                json!(device.family),
                json!(device.type_name),
                json!(attached),
                json!(m.library.placeholder(&LibKind::FamilyType, &format!("{}: {}", device.family, device.type_name))),
            ];
            bytes += serde_json::to_vec(&row).map_err(|e| bad(c, e))?.len();
            if bytes as u64 > MAX_FILE / 16 {
                return Err(bad(c, "table cells exceed 16 MiB; filter by line, floor or system"));
            }
            groups.entry((line.system.clone(), Some(device.level), id)).or_default().push(table.rows.len());
            table.rows.push(row);
            table.ids.push(vec![device_id]);
            if guid != line.source {
                devices.insert(guid);
            }
        }
    }
    if let Some(path) = &path {
        export_report_table(c, &table, path, "Line Devices")?;
    }
    let groups: Vec<_> = groups
        .into_iter()
        .map(|((system, level, id), rows)| {
            json!({"line":id,"line_guid":m.guid(id),"system":system,"level":level.and_then(|g| m.elements.id(g)),
            "level_guid":level,"name":level.and_then(|g| m.level(g)).map(|l| &l.name),"rows":rows})
        })
        .collect();
    Ok(json!({"columns":table.columns.iter().map(|col| &col.heading).collect::<Vec<_>>(),
        "rows":table.rows,"elements":table.ids,"groups":groups,"device_count":devices.len()}))
}

fn electrical_specification(s: &mut Session, p: &Value) -> R {
    let c = "electrical_specification";
    if !p.is_object() {
        return Err(bad(c, "parameters must be an object"));
    }
    only(c, p, &["system", "path"])?;
    let system = string(c, p, "system")?;
    let path = string(c, p, "path")?;
    if path.as_ref().is_some_and(|path| {
        let path = path.to_lowercase();
        path.trim().is_empty() || !path.ends_with(".csv") && !path.ends_with(".xlsx") && !path.ends_with(".pdf") && !path.ends_with(".ods")
    }) {
        return Err(bad(c, "path must end in .csv, .xlsx, .ods or .pdf"));
    }
    let m = &s.model;
    let spec = specification(m, system.as_deref(), None)?;
    let display = spec.presentation();
    let work = spec.work();
    let ready = spec.ready();
    let positions: Vec<_> = spec
        .causes
        .iter()
        .map(|cause| match cause {
            Cause::Position(n) => Some(*n),
            Cause::Object(_) => None,
        })
        .collect();
    let Specification { table, items, excluded, diagnostics, sections, references, .. } = spec;
    let mut pages = 0;
    if let Some(path) = path {
        if path.to_lowercase().ends_with(".ods") {
            write_specification_ods(&path, &table, &sections, &display, m, &work)?;
        } else if path.to_lowercase().ends_with(".pdf") {
            let drawings = specification_pages(m, &display).map_err(|e| bad(c, e))?;
            pages = drawings.len();
            let refs: Vec<_> = drawings.iter().map(|page| (page, SPECIFICATION_PAPER)).collect();
            let bytes = pdf::pdf(&refs);
            if bytes.len() as u64 > MAX_FILE {
                return Err(bad(c, "PDF exceeds the file size limit"));
            }
            crate::autosave::atomic_write_bytes(Path::new(&path), &bytes).map_err(|e| bad(c, e))?;
        } else {
            export_report_table(c, &display, &path, "Specification")?;
        }
    }
    Ok(json!({"columns":table.columns.iter().map(|column| &column.heading).collect::<Vec<_>>(),
        "rows":table.rows,"elements":table.ids,"items":items,"work":work,"excluded":excluded,"diagnostics":diagnostics,"diagnostic_positions":positions,"pages":pages,"sections":sections,"references":references,"groups":super::quantity::layout(m),
        "ready":ready}))
}

pub(super) struct Specification {
    pub(super) table: schedule::Table,
    pub(super) items: Vec<Value>,
    pub(super) excluded: Vec<Id>,
    pub(super) diagnostics: Vec<String>,
    pub(super) causes: Vec<Cause>,
    pub(super) references: Vec<Value>,
    sections: BTreeMap<String, Vec<usize>>,
}

impl Specification {
    pub(super) fn ready(&self) -> bool {
        !self.table.rows.is_empty() && self.diagnostics.is_empty()
    }

    // Derive work from the final positions so filters and shared carriers cannot
    // produce different quantities in the specification and the work register.
    pub(super) fn work(&self) -> Vec<Value> {
        self.items
            .iter()
            .filter(|item| item["kind"] == "penetration")
            .map(|item| {
                json!({
                    "position":item["position"], "album":item["album"], "network":item["network"], "mark":item["mark"],
                    "work":item["work"], "material":item["name"], "article":item["article"], "status":item["status"],
                    "unit":item["unit"],"quantity":item["quantity"]
                })
            })
            .collect()
    }

    pub(super) fn presentation(&self) -> schedule::Table {
        let mut out = schedule::Table { columns: self.table.columns.clone(), rows: vec![], ids: vec![], totals: None };
        let heading = |out: &mut schedule::Table, text: String| {
            let mut row = vec![Value::Null; out.columns.len()];
            row[1] = json!(text);
            out.rows.push(row);
            out.ids.push(vec![]);
        };
        let mut group = "";
        let mut section = "";
        let mut number = 0;
        let mut sub = 0;
        for (i, item) in self.items.iter().enumerate() {
            let name = item["group"].as_str().unwrap_or_default();
            let key = item["section"].as_str().unwrap_or_default();
            if name != group {
                heading(&mut out, name.into());
                group = name;
                section = "";
            }
            if key != section {
                if let Some((_, execution)) = key.split_once(" / ОКЛ · ") {
                    if !section.contains(" / ОКЛ · ") {
                        number += 1;
                        sub = 0;
                        heading(&mut out, format!("{number}. Огнестойкие кабельные линии"));
                    }
                    sub += 1;
                    let mut carrier = 0.;
                    let mut cables = BTreeMap::new();
                    for &j in &self.sections[key] {
                        let length = self.items[j]["length_mm"].as_f64().unwrap_or_default() / 1000.;
                        if self.items[j]["kind"] == "carrier" {
                            carrier += length;
                        }
                        if self.items[j]["kind"] == "wire" {
                            let row = &self.table.rows[j];
                            let brand = row[2].as_str().filter(|s| !s.is_empty()).or_else(|| row[1].as_str()).unwrap_or_default();
                            *cables.entry(brand).or_insert(0.) += length;
                        }
                    }
                    let meters = crate::commands::hundredth;
                    let parts =
                        cables.into_iter().map(|(brand, len)| format!("{brand} — {} м", meters(len))).collect::<Vec<_>>().join(" + ");
                    let length = if carrier > 0. { format!(" — {} м", meters(carrier)) } else { String::new() };
                    let contents = if parts.is_empty() { parts } else { format!(" ({parts})") };
                    heading(&mut out, format!("{number}.{sub} {execution}{length}{contents}"));
                } else {
                    number += 1;
                    let title = key.split_once(" / ").map_or_else(|| super::quantity::label(key), |(_, s)| s);
                    heading(&mut out, format!("{number}. {title}"));
                }
                section = key;
            }
            out.rows.push(self.table.rows[i].clone());
            out.ids.push(self.table.ids[i].clone());
        }
        for r in &self.references {
            heading(
                &mut out,
                format!(
                    "{} · КНС {} учтена в разделе {}",
                    r["group"].as_str().unwrap_or_default(),
                    r["carrier"],
                    r["section"].as_str().unwrap_or_default()
                ),
            );
        }
        out
    }
}

pub(super) fn specification(m: &Model, system: Option<&str>, level: Option<Guid>) -> Result<Specification, String> {
    use crate::schedule::{Column, Kind, Table};
    let c = "electrical_specification";
    let mut memberships = BTreeMap::<Guid, BTreeSet<String>>::new();
    let mut included = BTreeMap::<Guid, BTreeSet<String>>::new();
    let mut occurrences = 0;
    for element in m.elements.values() {
        if let Element::ElectricalLine(line) = element {
            for guid in line.members().chain(line.isolators.iter().copied()).chain(line.segments.iter().copied()) {
                occurrences += 1;
                if occurrences > MAX_POINTS {
                    return Err(bad(c, "at most 10000 line member occurrences per specification; filter by system"));
                }
                if matches!(m.elements.get(guid), Some(Element::Component(c)) if !c.systems.is_empty()) {
                    continue;
                }
                included.entry(guid).or_default().insert(super::network_reports::network_name(line).to_owned());
                memberships.entry(guid).or_default().insert(if line.section().is_empty() {
                    "unclassified".into()
                } else {
                    super::quantity::key(line.section())
                });
            }
        }
    }
    for (_, guid, element) in m.elements.with_guids() {
        let primary = match element {
            Element::Component(component) => component
                .systems
                .first()
                .map(|system| (system.code(), system.section()))
                .or_else(|| component.provision.as_ref().map(|p| (p.system.as_str(), super::systems::section_for_name(&p.system))))
                .or_else(|| {
                    ((component.rack.is_some()
                        || m.families.get(&component.family).is_some_and(|f| f.category == crate::family::Category::Rack)
                        || super::assemblies::assigned(element).is_some())
                        && !included.contains_key(&guid))
                    .then_some(("unclassified", "unclassified"))
                }),
            Element::Wire(wire) if wire.feeder.is_none() && !included.contains_key(&guid) => {
                Some((wire.system.as_str(), super::systems::section_for_name(&wire.system)))
            }
            _ => None,
        };
        if let Some((name, section)) = primary {
            occurrences += 1;
            if occurrences > MAX_POINTS {
                return Err(bad(c, "at most 10000 system memberships per specification; filter by system"));
            }
            included.entry(guid).or_default().insert(name.into());
            memberships.entry(guid).or_default().insert(if section.is_empty() {
                "unclassified".to_owned()
            } else {
                super::quantity::key(section)
            });
        }
        if let Element::Wire(wire) = element
            && let Some(feeder) = &wire.feeder
            && let Some(systems) = included.get(&feeder.wire)
        {
            occurrences += systems.len();
            if occurrences > MAX_POINTS {
                return Err(bad(c, "at most 10000 copied system memberships per specification; filter by system"));
            }
            let systems = systems.clone();
            if let Some(sections) = memberships.get(&feeder.wire).cloned() {
                memberships.entry(guid).or_default().extend(sections);
            }
            included.entry(guid).or_default().extend(systems);
        }
        if included.len() > MAX_POINTS {
            return Err(bad(c, "at most 10000 included elements per specification; filter by system"));
        }
    }
    let mut carriers = Vec::new();
    for (guid, systems) in &included {
        if let Some(Element::Wire(wire)) = m.elements.get(*guid)
            && let Some(carrier) = wire.carrier
        {
            occurrences += systems.len();
            if occurrences > MAX_POINTS {
                return Err(bad(c, "at most 10000 copied system memberships per specification; filter by system"));
            }
            carriers.push((carrier, systems.clone(), memberships.get(guid).cloned().unwrap_or_default()));
        }
    }
    for (guid, systems, sections) in carriers {
        memberships.entry(guid).or_default().extend(sections);
        included.entry(guid).or_default().extend(systems);
        if included.len() > MAX_POINTS {
            return Err(bad(c, "at most 10000 included elements per specification; filter by system"));
        }
    }
    // Empty carriers are physical stock as well, including a corridor tray placed before wiring.
    for (_, guid, e) in m.elements.with_guids() {
        if let Element::CableCarrier(r) = e {
            included.entry(guid).or_insert_with(|| BTreeSet::from([r.system.clone()]));
            memberships.entry(guid).or_insert_with(|| {
                BTreeSet::from([if r.system.is_empty() { "unclassified".into() } else { super::quantity::key(&r.system) }])
            });
        }
    }
    if included.len() > MAX_POINTS {
        return Err(bad(c, "at most 10000 included elements per specification; filter by system"));
    }
    let plan = super::quantity::plan(m, &included, &memberships, system, level);
    let links = super::sks::links(m);
    let cords = super::sks::cords(m, &links);
    // A factory patch lead is bought by the piece. Keep its geometry in the cable journal.
    let cord_segments: BTreeSet<_> = links
        .iter()
        .filter(|l| l.ends.iter().any(|e| e.side == super::sks::PortSide::Front))
        .filter_map(|l| match m.elements.get(l.id) {
            Some(Element::ElectricalLine(line)) => Some(&line.segments),
            _ => None,
        })
        .flatten()
        .copied()
        .collect();
    let mut hardware_ids = Vec::new();
    let mut partitions = BTreeMap::new();
    struct Item {
        elements: Vec<Id>,
        guids: Vec<Guid>,
        systems: BTreeSet<String>,
        quantity: f64,
        length_mm: Option<f64>,
        unit: &'static str,
        name: String,
    }
    let mut groups = BTreeMap::<(Guid, String, Bucket), Item>::new();
    let mut excluded = Vec::new();
    let mut diagnostics = plan.diagnostics;
    for (guid, systems) in included {
        let Some(bucket) = plan.buckets.get(&guid) else { continue };
        let element = m.elements.get(guid).ok_or_else(|| bad(c, "included element is missing"))?;
        let id = m.elements.id(guid).ok_or_else(|| bad(c, "included element identity is missing"))?;
        if matches!(element, Element::CableCarrier(_)) && !crate::ods::placeholder_element(m, element) {
            hardware_ids.push(id);
            partitions.insert(
                id,
                format!("{}:{}:{}", plan.visible.contains(&guid), super::assemblies::assigned(element).unwrap_or_default(), bucket.section),
            );
        }
        if !plan.visible.contains(&guid)
            || cord_segments.contains(&guid)
            || matches!(element,Element::Wire(w) if w.feeder.as_ref().is_some_and(|f|cord_segments.contains(&f.wire)))
        {
            continue;
        }
        if crate::ods::placeholder_element(m, element) {
            excluded.push(id);
            diagnostics.push((Cause::Object(guid), format!("Element {id}: placeholder type excluded from specification")));
            continue;
        }

        let (kind, name, designation, quantity, length_mm, unit) = match element {
            Element::Component(component) => (
                LibKind::FamilyType,
                format!("{}: {}", component.family, component.type_name),
                String::new(),
                f64::from(component.provision.as_ref().map_or(1, |p| p.quantity)),
                None,
                "pcs",
            ),
            _ => {
                let run = element.run().ok_or_else(|| bad(c, "included material is not a physical run"))?;
                let geometry = m.run_geom(element).ok_or_else(|| bad(c, "included material has no physical geometry"))?;
                let reserve = if let Element::Wire(wire) = element {
                    if let Some(feeder) = &wire.feeder {
                        let Some(Element::Wire(parent)) = m.elements.get(feeder.wire) else {
                            return Err(bad(c, "wire feeder parent is missing"));
                        };
                        parent.reserve
                    } else {
                        wire.reserve
                    }
                } else {
                    0.0
                };
                let length = geometry.length() * (1.0 + reserve / 100.0);
                (LibKind::Type(element.category().into()), run.type_name.clone(), run.cable.clone(), length / 1000.0, Some(length), "m")
            }
        };
        let type_guid = m.library.guid(&kind, &name).ok_or_else(|| bad(c, "specification type has no library identity"))?;
        let item = groups.entry((type_guid, designation, bucket.clone())).or_insert_with(|| Item {
            elements: Vec::new(),
            guids: Vec::new(),
            systems: BTreeSet::new(),
            quantity: 0.0,
            length_mm: length_mm.map(|_| 0.0),
            unit,
            name,
        });
        item.elements.push(id);
        item.guids.push(guid);
        item.systems.extend(systems);
        item.quantity += quantity;
        if let (Some(total), Some(length)) = (&mut item.length_mm, length_mm) {
            *total += length;
        }
        if !item.quantity.is_finite() || item.length_mm.is_some_and(|length| !length.is_finite()) {
            return Err(bad(c, "specification quantity exceeds its numeric range"));
        }
    }
    let mut table = Table {
        columns: [
            (msg!("Position"), Kind::Number),
            (msg!("Description"), Kind::Text),
            (msg!("Brand"), Kind::Text),
            (msg!("Article"), Kind::Text),
            (msg!("Manufacturer"), Kind::Text),
            (msg!("Unit"), Kind::Text),
            (msg!("Quantity"), Kind::Number),
            (msg!("Mass kg"), Kind::Number),
            (msg!("Note"), Kind::Text),
        ]
        .into_iter()
        .map(|(heading, kind)| Column { heading: heading.into(), kind })
        .collect(),
        rows: Vec::new(),
        ids: Vec::new(),
        totals: None,
    };
    let mut items = Vec::new();
    let mut buckets = Vec::new();
    let mut bytes = 0;
    let mut sorted: Vec<_> = groups.into_iter().collect();
    sorted.sort_by(|((a_guid, a_designation, a_section), a), ((b_guid, b_designation, b_section), b)| {
        crate::low_voltage::diagram_layout::natural_label(&a.name, &b.name)
            .then(a_designation.cmp(b_designation))
            .then(a_guid.cmp(b_guid))
            .then(a_section.cmp(b_section))
    });
    for ((type_guid, designation, section), item) in sorted {
        let (_, entry) = m.library.by_guid(type_guid).ok_or_else(|| bad(c, "specification type is missing"))?;
        let mut product = entry.product.clone().unwrap_or_default();
        super::assemblies::complete_tube(m, &item.elements, &mut product);
        let missing: Vec<_> = [
            ("description", product.description.as_str()),
            ("brand", product.brand.as_str()),
            ("article", product.article.as_str()),
            ("manufacturer", product.manufacturer.as_str()),
        ]
        .into_iter()
        .filter_map(|(field, value)| value.trim().is_empty().then_some(field))
        .collect();
        let position = table.rows.len() + 1;
        if !missing.is_empty() {
            diagnostics.push((
                Cause::Position(position),
                if m.language.code() == "ru" {
                    format!("{} · Уточните данные изделия в каталоге", item.name)
                } else {
                    format!("{}: missing product fields {}", item.name, missing.join(", "))
                },
            ));
        }
        let ru = m.language.code() == "ru";
        let note = if missing.is_empty() {
            String::new()
        } else if ru {
            "Уточнить данные изделия".into()
        } else {
            format!("Missing: {}", missing.join(", "))
        };
        let unit = match (ru, item.unit) {
            (true, "m") => "м",
            (true, "pcs") => "шт.",
            _ => item.unit,
        };
        let rounded = (item.quantity * 1e9).round() / 1e9;
        let shown =
            if rounded > 0. && (rounded - item.quantity).abs() <= item.quantity * f64::EPSILON * 8. { rounded } else { item.quantity };
        let row = vec![
            json!(position),
            json!(if product.description.trim().is_empty() { &item.name } else { &product.description }),
            json!(if designation.is_empty() { &product.brand } else { &designation }),
            json!(product.article),
            json!(product.manufacturer),
            json!(unit),
            json!(shown),
            json!(product.mass_kg),
            json!(note),
        ];
        bytes += serde_json::to_vec(&row).map_err(|e| bad(c, e))?.len();
        if bytes as u64 > MAX_FILE / 16 {
            return Err(bad(c, "specification cells exceed 16 MiB; filter by system"));
        }
        let material = match item.guids.first().and_then(|g| m.elements.get(*g)) {
            Some(Element::Wire(_)) => "wire",
            Some(Element::CableCarrier(_)) => "carrier",
            _ => "equipment",
        };
        items.push(json!({"position":position,"kind":material,"type_guid":type_guid,"name":item.name,"systems":item.systems,
            "elements":item.elements,"guids":item.guids,"quantity":item.quantity,"unit":item.unit,"length_mm":item.length_mm,
            "missing_product_fields":missing}));
        buckets.push(section);
        table.ids.push(item.elements);
        table.rows.push(row);
    }
    let (hardware, mut missing, loads) = super::hardware::partitioned(m, &hardware_ids, &partitions);
    missing.retain(|v| plan.visible.contains(&m.guid(v.carrier)));
    for id in loads
        .iter()
        .filter(|v| v.status == "overload" && plan.visible.contains(&m.guid(v.carrier)))
        .map(|v| v.carrier)
        .collect::<std::collections::BTreeSet<_>>()
    {
        diagnostics.push((Cause::Object(m.guid(id)), format!("КНС №{id} · перегрузка опоры")));
    }
    if !missing.is_empty() {
        diagnostics.push((
            Cause::Object(m.guid(missing[0].carrier)),
            format!("КНС · не найдено основание для {} опор, первая на участке №{}", missing.len(), missing[0].carrier),
        ));
    }
    let mut takeoff = super::assemblies::Takeoff::default();
    let mut counts = BTreeMap::<Id, usize>::new();
    for load in &loads {
        *counts.entry(load.carrier).or_default() += 1;
    }
    for &g in &plan.visible {
        let Some(e) = m.elements.get(g) else { continue };
        let Some(card) = super::assemblies::recipe(m, e) else { continue };
        if crate::ods::placeholder_element(m, e) {
            continue;
        }
        let Some(id) = m.elements.id(g) else { continue };
        let mounts = counts.get(&id).copied().unwrap_or_default();
        if card.mounts() && mounts == 0 {
            diagnostics.push((Cause::Object(g), format!("КНС {id} · нет пригодных точек крепления для {}", card.key())));
        }
        takeoff.add(card, &plan.buckets[&g], Some(id), None, m.run_geom(e).map_or(0., |g| g.length() / 1000.), mounts)?;
    }
    for part in hardware {
        let Some(&id) = part.elements.first() else { continue };
        if !plan.visible.contains(&m.guid(id)) {
            continue;
        }
        if matches!(part.kind, "anchor" | "rod" | "console" | "rail" | "clamp")
            && m.elements
                .get(id)
                .and_then(|e| super::assemblies::recipe(m, e))
                .is_some_and(|c| c.mounts() && c.support_kind().is_none_or(|kind| kind == part.kind))
        {
            continue;
        }
        let Some(bucket) = plan.buckets.get(&m.guid(id)) else { continue };
        let position = table.rows.len() + 1;
        let selected = part.article.is_some();
        let row = vec![
            json!(position),
            json!(part.name),
            json!(""),
            json!(part.article.as_deref().unwrap_or_default()),
            json!(part.manufacturer.as_deref().unwrap_or_default()),
            json!("шт."),
            json!(part.quantity),
            Value::Null,
            json!(match (selected, part.kind) {
                (true, "bend") => "Проектное решение",
                (true, _) => "По нагрузке на опору",
                (false, _) => "Подобрать изделие",
            }),
        ];
        bytes += serde_json::to_vec(&row).map_err(|e| bad(c, e))?.len();
        if position > MAX_POINTS || bytes as u64 > MAX_FILE / 16 {
            return Err(bad(c, "specification too large; filter by system"));
        }
        if !selected {
            diagnostics.push((Cause::Position(position), format!("{} · Уточните изделие КНС", part.name)));
        }
        let guids: Vec<_> = part.elements.iter().map(|&id| m.guid(id)).collect();
        items.push(json!({"position":position,"name":part.name,"kind":part.kind,"quantity":part.quantity,"unit":"шт.","elements":part.elements,"guids":guids,"article":part.article,"manufacturer":part.manufacturer,"missing_product_fields":if selected{json!([])}else{json!(["article","manufacturer"])}}));
        buckets.push(bucket.clone());
        table.ids.push(part.elements);
        table.rows.push(row);
    }
    for p in &m.passages {
        if level.is_some() && m.elements.get(p.host).and_then(|e| m.level_of(e)) != level {
            continue;
        }
        let owner = p.routes.iter().filter_map(|g| plan.buckets.get(g).map(|bucket| (g, bucket))).min_by_key(|(_, bucket)| *bucket);
        let systems = p.systems(m);
        if system.is_some_and(|filter| {
            owner.map_or_else(
                || {
                    !systems.iter().any(|name| {
                        name == filter
                            || super::systems::System::named(name).is_some_and(|profile| super::systems::matches_name(profile, filter))
                    })
                },
                |(g, _)| !plan.visible.contains(g),
            )
        }) {
            continue;
        }
        if let Some(issue) = p.issue(m) {
            diagnostics.push((
                Cause::Object(p.opening.or_else(|| p.routes.first().copied()).unwrap_or(p.host)),
                format!("{} · {}", p.mark, issue),
            ));
        }
        if !p.counted() {
            continue;
        }
        let network =
            systems.iter().map(|key| super::quantity::label(super::systems::section_for_name(key))).collect::<Vec<_>>().join(", ");
        let group = owner.map_or_else(|| p.installer.clone(), |(_, bucket)| bucket.group.clone());
        let bucket = Bucket {
            order: owner.map_or(usize::MAX, |(_, bucket)| bucket.order),
            category: 1002,
            section: format!("{group} / Закладные · {} · {network}", p.installer),
            group,
        };
        let sources = p.opening.map_or_else(|| p.routes.clone(), |g| vec![g]);
        let ids: Vec<_> = sources.iter().filter_map(|&g| m.elements.id(g)).collect();
        if let Some(card) = p.assembly.as_ref().and_then(|k| m.assemblies.cards.get(k)) {
            takeoff.add(card, &bucket, ids.first().copied(), Some(&p.mark), 0., 0)?;
        }
        for (work, name) in p.work_rows() {
            let position = table.rows.len() + 1;
            if position > MAX_POINTS {
                return Err(bad(c, "specification too large"));
            }
            items
                .push(json!({"position":position,"name":name,"kind":"penetration","article":p.article(),"album":p.installer,"mark":p.mark,
                "quantity":1,"unit":"шт.","elements":ids,"guids":sources,"work":work,"network":network,"status":p.status_ru()}));
            buckets.push(bucket.clone());
            table.ids.push(ids.clone());
            table.rows.push(vec![
                json!(position),
                json!(name),
                json!(""),
                json!(p.article()),
                json!(""),
                json!("шт."),
                json!(1),
                Value::Null,
                json!(format!("{} · {} · {}", p.installer, p.mark, p.status_ru())),
            ]);
        }
    }
    let mut cord_groups = BTreeMap::<(Bucket, u32), Vec<&super::sks::Cord>>::new();
    for cord in &cords {
        let g = m.guid(cord.panel);
        if plan.visible.contains(&g)
            && !excluded.contains(&cord.panel)
            && let Some(bucket) = plan.buckets.get(&g)
        {
            cord_groups.entry((bucket.clone(), cord.length_mm)).or_default().push(cord);
        }
    }
    for ((bucket, length), group) in cord_groups {
        let position = table.rows.len() + 1;
        if position > MAX_POINTS {
            return Err(bad(c, "specification too large"));
        }
        let ids: Vec<_> = group.iter().map(|c| c.panel).collect::<BTreeSet<_>>().into_iter().collect();
        let guids: Vec<_> = ids.iter().map(|&id| m.guid(id)).collect();
        let ru = m.language.code() == "ru";
        let name = if ru {
            format!("Патч-корд RJ45, {} м", (f64::from(length) / 1000.).to_string().replace('.', ","))
        } else {
            format!("RJ45 patch cord, {} m", f64::from(length) / 1000.)
        };
        let unit = if ru { "шт." } else { "pcs" };
        let note = if ru { "Уточнить категорию и артикул" } else { "Confirm category and article" };
        items.push(json!({"position":position,"name":name,"kind":"patch_cord","cord_length_mm":length,"quantity":group.len(),"unit":unit,"elements":ids,"guids":guids,"channels":group}));
        buckets.push(bucket);
        table.ids.push(ids);
        table.rows.push(vec![
            json!(position),
            json!(name),
            json!(""),
            json!(""),
            json!(""),
            json!(unit),
            json!(group.len()),
            Value::Null,
            json!(note),
        ]);
    }
    takeoff.append(m, &mut table, &mut buckets, &mut items, &mut diagnostics)?;
    let mut sections = BTreeMap::<String, Vec<usize>>::new();
    let mut records: Vec<_> = buckets.into_iter().zip(items).zip(table.rows.drain(..).zip(table.ids.drain(..))).enumerate().collect();
    let mut positions = vec![0; records.len()];
    records.sort_by(|(_, ((a, _), _)), (_, ((b, _), _))| a.cmp(b));
    let mut items = Vec::new();
    for (original, ((bucket, mut item), (mut row, ids))) in records {
        let index = items.len();
        item["section"] = json!(bucket.section);
        item["group"] = json!(bucket.group);
        positions[original] = index + 1;
        item["position"] = json!(index + 1);
        row[0] = json!(index + 1);
        sections.entry(bucket.section).or_default().push(index);
        items.push(item);
        table.ids.push(ids);
        table.rows.push(row);
    }
    let (causes, diagnostics) = diagnostics
        .into_iter()
        .map(|(cause, message)| {
            let cause = match cause {
                Cause::Position(n) => Cause::Position(positions[n - 1]),
                other => other,
            };
            (cause, message)
        })
        .unzip();
    Ok(Specification { table, items, excluded, diagnostics, causes, sections, references: plan.references })
}

pub(super) fn work_sheet(work: &[Value]) -> Option<crate::ods::ExtraSheet> {
    use crate::xlsx::Cell;
    if work.is_empty() {
        return None;
    }
    let headings = [
        "Поз. спецификации",
        "Раздел сети",
        "Система",
        "Марка",
        "Наименование работ",
        "Материал",
        "Артикул",
        "Ед. изм.",
        "Объём",
        "Статус",
    ]
    .map(str::to_owned)
    .to_vec();
    let rows = work
        .iter()
        .map(|r| {
            ["position", "album", "network", "mark", "work", "material", "article", "unit", "quantity", "status"]
                .iter()
                .map(|&key| match &r[key] {
                    Value::String(s) => Cell::Text(s.clone()),
                    v => v.as_f64().map_or(Cell::Empty, Cell::Number),
                })
                .collect()
        })
        .collect();
    Some(crate::ods::ExtraSheet { name: "ВОР", widths_mm: &[40, 32, 36, 24, 49, 68, 34, 20, 18, 34], headings, rows })
}

fn write_specification_ods(
    path: &str,
    table: &schedule::Table,
    sections: &BTreeMap<String, Vec<usize>>,
    display: &schedule::Table,
    m: &Model,
    work: &[Value],
) -> Result<(), String> {
    let headings: Vec<_> = table.columns.iter().map(|column| m.language.word(&column.heading).to_owned()).collect();
    let rows = |table: &schedule::Table, indices: &[usize]| {
        std::iter::once(headings.clone())
            .chain(indices.iter().map(|&index| {
                table.rows[index]
                    .iter()
                    .map(|value| match value {
                        Value::String(text) => text.clone(),
                        Value::Null => String::new(),
                        other => other.to_string(),
                    })
                    .collect()
            }))
            .collect::<Vec<_>>()
    };
    let sheets: Vec<_> = std::iter::once(("Specification".to_owned(), rows(display, &(0..display.rows.len()).collect::<Vec<_>>())))
        .chain(sections.iter().enumerate().map(|(i, (name, indices))| {
            let label: String = name.chars().filter(|c| !c.is_control() && !"[]:*?/\\'".contains(*c)).take(24).collect();
            (format!("{} {}", i + 1, label), rows(table, indices))
        }))
        .collect();
    let bytes = super::catalogue::styled_sheets(
        sheets.iter().map(|(name, rows)| (name.as_str(), rows.as_slice())),
        m.spds_enabled().then(|| m.spds_lettering()).as_ref(),
        work_sheet(work).as_ref(),
    )?;
    crate::autosave::atomic_write_bytes(Path::new(path), &bytes)
}

fn export_report_table(c: &str, table: &crate::schedule::Table, path: &str, sheet: &str) -> Result<(), String> {
    export_report_table_with_xlsx(c, table, path, sheet, schedule::to_xlsx)
}

pub(super) fn export_report_table_with_xlsx(
    c: &str,
    table: &crate::schedule::Table,
    path: &str,
    sheet: &str,
    to_xlsx: impl FnOnce(&crate::schedule::Table, &str) -> Vec<u8>,
) -> Result<(), String> {
    let xlsx = path.to_lowercase().ends_with(".xlsx");
    if xlsx {
        for value in table.rows.iter().flatten() {
            let text = value.as_str().map(str::to_owned).unwrap_or_else(|| value.to_string());
            if text.encode_utf16().count() > 32767 {
                return Err(bad(c, "an XLSX cell exceeds 32767 characters; export CSV or filter the table"));
            }
            if text.chars().any(|c| (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') || matches!(c, '\u{FFFE}' | '\u{FFFF}')) {
                return Err(bad(c, "an XLSX cell contains characters XML cannot preserve; export CSV"));
            }
        }
    }
    let bytes = if xlsx { to_xlsx(table, sheet) } else { schedule::to_csv(table).into_bytes() };
    if bytes.len() as u64 > MAX_FILE {
        return Err(bad(c, "export exceeds the file size limit"));
    }
    crate::autosave::atomic_write_bytes(std::path::Path::new(path), &bytes).map_err(|e| bad(c, e))
}

fn catalogue_link(s: &mut Session, p: &Value) -> R {
    only("catalogue_link", p, &["path"])?;
    if s.read_only.is_some() {
        return Err("Cannot change a catalogue binding in a read-only session".into());
    }
    if p.get("path") == Some(&Value::Null) {
        let model = s.model_mut();
        model.catalogue_retired.clear();
        model.catalogue_unexported.clear();
        model.catalogue_pending_edits.clear();
        s.set_catalogue_path(None);
        s.catalogue_owned.clear();
        s.catalogue_baseline = Default::default();
        return Ok(json!({"path":null}));
    }
    require_catalogue_write(s)?;
    let destination = string("catalogue_link", p, "path")?;
    let path = match &destination {
        Some(path) => crate::ods::workbook_path(Path::new(path))?,
        None => s
            .project_directory()
            .map(|dir| crate::ods::workbook_path(&dir.join("equipment.ods")))
            .ok_or("Open or save a project, or specify a catalogue path")??,
    };
    if s.path.as_ref().and_then(|p| std::path::absolute(p).ok()).as_ref() == Some(&path) {
        return Err("Catalogue path must differ from the project file".into());
    }
    let mut model = (*s.model).clone();
    let current = s.catalogue_path();
    let already_linked = current == Some(path.as_path());
    let exists = crate::ods::workbook_exists(&path)?;
    if destination.is_none() && exists {
        return Err(format!("{} already exists. Use Link Existing to select it.", path.display()));
    }
    // A project can retain pending edits from a legacy or unavailable approval.
    let resume_pending = current.is_none()
        && exists
        && (!model.catalogue_retired.is_empty() || !model.catalogue_unexported.is_empty() || !model.catalogue_pending_edits.is_empty());
    if !already_linked && !resume_pending {
        model.catalogue_retired.clear();
        model.catalogue_unexported.clear();
        model.catalogue_pending_edits.clear();
    }
    model.check()?;
    let unowned = BTreeSet::new();
    let reply = if exists {
        let owned = if already_linked { &s.catalogue_owned } else { &unowned };
        crate::ods::sync_bound(&mut model, &path, already_linked || resume_pending, !resume_pending, owned)?
    } else {
        use std::io::Write;
        let mut staged =
            tempfile::NamedTempFile::new_in(path.parent().ok_or("Catalogue path needs a parent directory")?).map_err(|e| e.to_string())?;
        let bytes = crate::ods::write(&crate::ods::catalogue_rows(&model))?;
        staged.write_all(&super::assemblies::write_to_workbook(bytes, &model)?).map_err(|e| e.to_string())?;
        staged.as_file().sync_all().map_err(|e| e.to_string())?;
        staged.persist_noclobber(&path).map_err(|e| e.to_string())?;
        json!({"path":path,"updated":0})
    };
    if model != *s.model {
        *s.model_mut() = model;
    }
    s.set_catalogue_path(Some(path));
    s.remember_catalogue();
    Ok(reply)
}

fn catalogue_sync(s: &mut Session, p: &Value) -> R {
    only("catalogue_sync", p, &["read_only"])?;
    let write = !flag("catalogue_sync", p, "read_only")?;
    if write {
        require_catalogue_write(s)?;
    }
    let path = s.catalogue_path().ok_or("No ODS catalogue is linked")?;
    let mut model = (*s.model).clone();
    let reply = crate::ods::sync_bound(&mut model, path, true, write, &s.catalogue_owned)?;
    if model != *s.model {
        *s.model_mut() = model;
    }
    if write {
        s.remember_catalogue();
    }
    Ok(reply)
}

fn require_catalogue_write(s: &Session) -> Result<(), String> {
    if s.catalogue_writable() { Ok(()) } else { Err("Cannot write an ODS catalogue in a read-only session".into()) }
}

fn catalogue_pending(s: &mut Session, p: &Value) -> R {
    only("catalogue_pending", p, &[])?;
    let types: Vec<_> = crate::ods::pending_products(&s.model)
        .into_iter()
        .map(|(id, entry)| json!({"id":id,"guid":entry.guid,"name":entry.name,"kind":entry.kind}))
        .collect();
    Ok(json!({"types":types}))
}

fn catalogue_export(s: &mut Session, p: &Value) -> R {
    only("catalogue_export", p, &["path"])?;
    require_catalogue_write(s)?;
    let path = string("catalogue_export", p, "path")?.ok_or("catalogue_export: path is required")?;
    let path = crate::ods::workbook_path(Path::new(&path))?;
    crate::ods::workbook_exists(&path)?;
    if s.path.as_ref().and_then(|p| std::path::absolute(p).ok()).as_ref() == Some(&path) {
        return Err("Catalogue path must differ from the project file".into());
    }
    let bytes = crate::ods::write(&crate::ods::catalogue_rows(&s.model))?;
    let bytes = super::assemblies::write_to_workbook(bytes, &s.model)?;
    crate::autosave::atomic_write_bytes(&path, &bytes)?;
    Ok(json!({"path":path}))
}

pub(crate) const SPECIFICATION_PAPER: P2 = P2(420.0, 297.0);

pub(crate) fn specification_cell(units: crate::units::Units, kind: schedule::Kind, value: &serde_json::Value) -> String {
    let shown = schedule::shown(units, kind, value);
    if shown == "0" && value.as_f64().is_some_and(|number| number != 0.0) { value.to_string() } else { shown }
}

pub(crate) fn specification_pages(m: &Model, t: &schedule::Table) -> Result<Vec<Drawing>, String> {
    layout_specification(m, t, None, |_, _, _, _| {})
}

pub(super) fn layout_specification(
    m: &Model,
    t: &schedule::Table,
    code: Option<&str>,
    mut locate: impl FnMut(usize, usize, f32, f32),
) -> Result<Vec<Drawing>, String> {
    let framed = code.is_some();
    let widths =
        if framed { [15., 130., 60., 40., 40., 20., 20., 20., 50.] } else { [14.0, 144.0, 44.0, 36.0, 44.0, 14.0, 22.0, 22.0, 50.0] };
    const LEFT: f32 = 100.0;
    let top = if framed { 25. } else { 100. };
    let bottom = |first: bool| {
        if !framed {
            1385.
        } else if first {
            1185.
        } else {
            1385.
        }
    };
    if t.rows.is_empty() {
        return Err("no items match the PDF selection".into());
    }
    if t.columns.len() != widths.len() || t.rows.len() > crate::model::MAX_POINTS {
        return Err("specification needs nine columns and at most 10000 rows".into());
    }
    fn wrap(m: &Model, text: &str, width: f32) -> Result<Vec<String>, String> {
        if text.chars().count() > 1024 {
            return Err("specification PDF cell exceeds 1024 characters; export CSV or XLSX".into());
        }
        if text.chars().any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n')) {
            return Err("specification PDF cell contains control characters".into());
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n").replace('\t', " ");
        if !m.spds_enabled() && !font::supports(&text.replace('\n', " ")) {
            return Err("specification PDF cell contains characters the lettering font cannot print; export CSV or XLSX".into());
        }
        let mut out = Vec::new();
        for paragraph in text.split('\n') {
            let mut line = String::new();
            for c in paragraph.chars() {
                line.push(c);
                if m.annotation_width(&line, CELL_TEXT) > width {
                    line.pop();
                    if line.is_empty() {
                        return Err("specification PDF character does not fit its column".into());
                    }
                    if let Some(at) = line.rfind(' ').filter(|&at| at > 0) {
                        let rest = line.split_off(at + 1);
                        line.pop();
                        out.push(std::mem::replace(&mut line, rest));
                    } else {
                        out.push(std::mem::take(&mut line));
                    }
                    line.push(c);
                }
            }
            out.push(line);
        }
        Ok(out)
    }
    fn height(cells: &[Vec<String>]) -> f32 {
        cells.iter().map(Vec::len).max().unwrap_or(1) as f32 * 20.0 + 14.0
    }
    fn row(widths: [f32; 9], d: &mut Drawing, cells: &[Vec<String>], y: f32, height: f32) {
        let mut x = LEFT;
        for (cell, width) in cells.iter().zip(widths) {
            let width = width * DENSITY as f32;
            d.stroke(vec![(x, y), (x + width, y), (x + width, y + height), (x, y + height)], Pen::FINE, INK, None, true);
            for (i, text) in cell.iter().enumerate() {
                d.text(text, (x + PAD + d.text_width(text, CELL_TEXT) / 2.0, y + 17.0 + 20.0 * i as f32), CELL_TEXT, INK);
            }
            x += width;
        }
    }
    fn effort(d: &Drawing, from: usize, primitives: &mut usize, vertices: &mut usize) -> Result<(), String> {
        *primitives += d.prims.len() - from;
        *vertices += d
            .prims
            .iter()
            .skip(from)
            .map(|p| match p {
                Prim::Line { pts, .. } => pts.len(),
                Prim::Fill { rings, .. } => rings.iter().map(Vec::len).sum(),
                Prim::Image { .. } => 4,
            })
            .sum::<usize>();
        if *primitives > 200_000 || *vertices > 2_000_000 {
            return Err("specification PDF exceeds its geometry budget; filter by system".into());
        }
        Ok(())
    }
    let titles = [
        "Поз.",
        "Наименование и техническая характеристика",
        "Тип, марка, обозначение документа, опросного листа",
        "Код продукции",
        "Поставщик",
        "Ед. изм.",
        "Кол.",
        "Масса 1 ед., кг",
        "Примечание",
    ];
    let headings: Vec<_> = t
        .columns
        .iter()
        .zip(widths)
        .enumerate()
        .map(|(i, (c, width))| wrap(m, if framed { titles[i] } else { m.language.word(&c.heading) }, width * DENSITY as f32 - 2.0 * PAD))
        .collect::<Result<_, _>>()?;
    let header_height = height(&headings);
    let start = || {
        let mut d = Drawing::new(page(SPECIFICATION_PAPER));
        d.text_override = (framed || m.spds_enabled()).then(|| m.spds_lettering());
        d.weights = m.line_weights().at(m.units.default_scale());
        if !framed {
            d.text(m.language.word(msg!("Electrical Equipment and Material Specification")), (1050.0, 50.0), TITLE_TEXT, INK);
        }
        row(widths, &mut d, &headings, top, header_height);
        d
    };
    let (mut primitives, mut vertices) = (0, 0);
    let mut pages = Vec::new();
    let mut d = start();
    effort(&d, 0, &mut primitives, &mut vertices)?;
    let mut y = top + header_height;
    for cells in &t.rows {
        if cells.len() != widths.len() {
            return Err("specification PDF row must have nine cells".into());
        }
        let position = cells[0].as_u64();
        let cells: Vec<_> = cells
            .iter()
            .zip(&t.columns)
            .zip(widths)
            .map(|((value, column), width)| wrap(m, &specification_cell(m.units, column.kind, value), width * DENSITY as f32 - 2.0 * PAD))
            .collect::<Result<_, _>>()?;
        let h = if framed { height(&cells).max(40.) } else { height(&cells) };
        if top + header_height + h > bottom(pages.is_empty() && y == top + header_height) {
            return Err("specification PDF row does not fit a readable A3 page; shorten the cell or export CSV or XLSX".into());
        }
        if y + h > bottom(pages.is_empty()) {
            if pages.len() >= 63 {
                return Err("specification PDF needs more than 64 A3 pages; filter by system".into());
            }
            d.weigh(|_| true);
            pages.push(d);
            d = start();
            effort(&d, 0, &mut primitives, &mut vertices)?;
            y = top + header_height;
        }
        let from = d.prims.len();
        // Presentation adds unnumbered headings and cross-references. Only actual
        // positions are navigable, after wrapping and resolving the page break.
        if let Some(n) = position {
            locate(pages.len(), n as usize, y / DENSITY as f32, h / DENSITY as f32);
        }
        row(widths, &mut d, &cells, y, h);
        effort(&d, from, &mut primitives, &mut vertices)?;
        y += h;
    }
    pages.push(d);
    let count = pages.len();
    for (i, d) in pages.iter_mut().enumerate() {
        let from = d.prims.len();
        if let Some(code) = code {
            super::spds::specification_frame(d, m, code, i + 1, count);
        } else {
            d.text(&format!("{}/{}", i + 1, count), (2000.0, 1425.0), CELL_TEXT, INK);
        }
        effort(d, from, &mut primitives, &mut vertices)?;
        d.weigh(|_| true);
    }
    Ok(pages)
}

pub(crate) const CATALOGUE_PENDING: Command = other(
    "catalogue_pending",
    "Unassigned Catalogue Products",
    "{} list ODS-added types without model instances; built-in unused types and placeholders are excluded",
    catalogue_pending,
);
pub(crate) const CATALOGUE_LINK: Command = edit_files(
    "catalogue_link",
    "Link Catalogue",
    &[],
    "{path?:string|null} bind an ODS catalogue (import existing or create new); omit path to create equipment.ods beside the source IFC or saved project; null unlinks without deleting the file",
    catalogue_link,
    Files::Conditional,
);
pub(crate) const CATALOGUE_SYNC: Command = edit_files(
    "catalogue_sync",
    "Synchronize Catalogue",
    &[],
    "{read_only?:bool} accept new ODS rows and protect existing model rows; read_only skips workbook writes",
    catalogue_sync,
    Files::Conditional,
);
pub(crate) const CATALOGUE_EXPORT: Command = other_files(
    "catalogue_export",
    "Export Catalogue",
    "{path} export cable, carrier and family type GUIDs, dimensions and product data to the first ODS sheet",
    catalogue_export,
    Files::Write,
);
pub(crate) const ELECTRICAL_LINE_TABLE: Command = other_files(
    "electrical_line_table",
    "Electrical Line Device Table",
    "{id?:line id|GUID, system?:string, level?:name|id|GUID, path?:string} read device tables for matching lines, with source and standalone isolators, GUIDs, line locks, equipment marks or fallback traversal numbers and explicit terminal addresses. Groups reference row indices by system, floor and line; device_count excludes sources and counts each device once. Optional CSV/XLSX export; at most 10000 rows and copied terminals, 16 MiB of JSON cells. Does not change the project",
    electrical_line_table,
    Files::Conditional,
);
pub(crate) const ELECTRICAL_SPECIFICATION: Command = other_files(
    "electrical_specification",
    "Electrical Equipment and Material Specification",
    "{system?:string, path?:CSV|XLSX|ODS|PDF} read a bill of unique source/device/isolator GUIDs and physical wires/carriers of explicit lines, plus equipment provision quantities. Groups by catalogue type identity and cable designation, not by line; shared members count once. Wire lengths include physical feeder legs and parent reserve, never an inferred circuit route. Quantities use the stated unit (pcs or m); items retain length_mm and element identities. Placeholder types are excluded and reported; missing product metadata is explicit. Optional atomic CSV/XLSX or paginated A3 PDF, at most 10000 included elements, 64 PDF pages and 16 MiB of cells. Does not change the project or certify procurement readiness",
    electrical_specification,
    Files::Conditional,
);

fn catalogue_import(s: &mut Session, p: &Value) -> R {
    only("catalogue_import", p, &["path", "conflicts"])?;
    let path = string("catalogue_import", p, "path")?.ok_or("catalogue_import: path is required")?;
    let bytes = crate::ods::read_workbook(Path::new(&path))?;
    let rows = crate::ods::read(&bytes)?;
    let rows = crate::ods::transfer_rows(&s.model, &rows, string("catalogue_import", p, "conflicts")?.as_deref())?;
    let count = crate::ods::apply_catalogue(s.model_mut(), &rows)?;
    super::assemblies::merge_workbook(s.model_mut(), &bytes)?;
    Ok(json!({"updated":count}))
}

pub(crate) const CATALOGUE_IMPORT: Command = edit_files(
    "catalogue_import",
    "Import Catalogue",
    &[],
    "{path, conflicts?: error|update|copy} import first ODS sheet; copied products receive local GUIDs; resolve conflicting products by update or separate copy",
    catalogue_import,
    Files::Read,
);

/// Output primitive for script-defined tabular reports. The script supplies the headings and data.
pub(crate) const TABLE_XLSX: Command = other_files(
    "table_xlsx",
    "Write XLSX Table",
    "{path:XLSX, headings:[text,…], rows:[[text|number|null,…],…], sheet?:text} write a rectangular table; preserve numeric cells",
    table_xlsx,
    Files::Write,
);
fn table_xlsx(_: &mut Session, p: &Value) -> R {
    const C: &str = "table_xlsx";
    only(C, p, &["path", "headings", "rows", "sheet"])?;
    let path = string(C, p, "path")?.filter(|p| p.to_ascii_lowercase().ends_with(".xlsx")).ok_or("give an .xlsx path")?;
    let headings: Vec<String> = serde_json::from_value(p["headings"].clone()).map_err(|_| bad(C, "give column headings"))?;
    if headings.is_empty() || headings.len() > 256 || headings.iter().any(|h| h.chars().count() > 200 || h.chars().any(char::is_control)) {
        return Err(bad(C, "give 1 to 256 short printable headings"));
    }
    let rows = p["rows"].as_array().filter(|r| r.len() <= MAX_POINTS).ok_or("too many or missing table rows")?;
    let mut data = Vec::with_capacity(rows.len());
    let mut size = 0;
    for row in rows {
        let cells = row.as_array().filter(|r| r.len() == headings.len()).ok_or("row width differs from headings")?;
        for cell in cells {
            if !(cell.is_string() || cell.is_number() || cell.is_null()) {
                return Err(bad(C, "expected text, numeric or empty cell"));
            }
            size += cell.as_str().map_or(32, str::len);
        }
        if size > 16 << 20 {
            return Err(bad(C, "table exceeds 16 MiB"));
        }
        data.push(cells.clone());
    }
    let table = schedule::Table {
        columns: headings.into_iter().map(|heading| schedule::Column { heading, kind: schedule::Kind::Text }).collect(),
        rows: data,
        ids: vec![],
        totals: None,
    };
    let sheet = string(C, p, "sheet")?.unwrap_or_else(|| "Report".to_string());
    export_report_table(C, &table, &path, &sheet)?;
    Ok(json!({"path":path,"rows":table.rows.len()}))
}
