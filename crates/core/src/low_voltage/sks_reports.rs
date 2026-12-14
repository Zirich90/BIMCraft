//! Working cable and commutation tables derived from numbered copper connections.

use super::rack::{self, Kind as RackKind};
use super::sks::{self, Endpoint, PortSide};
use crate::commands::{R, bad, element_id, hundredth, only, other_files, string};
use crate::engine::{Command, Files, Session};
use crate::language::Language;
use crate::model::{Element, Guid, Id, MAX_POINTS, Model};
use crate::schedule::{Column, Kind, Table};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const JOURNAL: &str = "sks_journal";
const COMMUTATION: &str = "sks_commutation";

pub(crate) const SKS_JOURNAL: Command = other_files(
    JOURNAL,
    "SKS Cable Journal",
    "{path?:CSV|XLSX,lang?:en|ru} read one project row per numbered copper line, with both marked ports, actual wire mark/type and measured length in mm including leads and reserve. Unrouted lines have null length. Optional CSV/XLSX export. Does not change the project",
    journal_command,
    Files::Conditional,
);

pub(crate) const SKS_COMMUTATION: Command = other_files(
    COMMUTATION,
    "Rack Patching Table",
    "{cabinet:id|GUID,path?:CSV|XLSX,lang?:en|ru} read occupied patch channels touching a 19-inch rack, including the opposite panel face outside the rack, direct links and incomplete channels. cord_length_mm is the nominal length for a connected patch cord. Optional CSV/XLSX export. Does not change the project",
    commutation_command,
    Files::Conditional,
);

fn mark(params: &BTreeMap<String, Value>) -> Option<&str> {
    params.get("Mark").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// The two faces of one panel channel intentionally carry the same mark.
pub fn port_mark(model: &Model, end: Endpoint) -> String {
    let prefix = match model.elements.get(end.device) {
        Some(Element::Component(c)) => mark(&c.params),
        _ => None,
    };
    let port = end.port;
    prefix.map_or_else(|| format!("№{}-{port:02}", end.device), |prefix| format!("{prefix}-{port:02}"))
}

#[derive(Serialize)]
struct MarkedPort {
    #[serde(flatten)]
    end: Endpoint,
    mark: String,
}

fn marked(model: &Model, end: Endpoint) -> MarkedPort {
    MarkedPort { end, mark: port_mark(model, end) }
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum CableKind {
    PatchCord,
    Permanent,
    Direct,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum CableStatus {
    Routed,
    Unrouted,
}

#[derive(Serialize)]
pub struct CableRow {
    line: Id,
    mark: String,
    kind: CableKind,
    ends: [MarkedPort; 2],
    cable: Option<String>,
    wire_type: Option<String>,
    length_mm: Option<f64>,
    status: CableStatus,
}

#[derive(Default)]
struct Measured<'a> {
    length: Option<f64>,
    marks: BTreeSet<&'a str>,
    cables: BTreeSet<&'a str>,
    types: BTreeSet<&'a str>,
}

pub fn journal(model: &Model) -> Result<Vec<CableRow>, String> {
    let links = sks::links(model);
    if links.len() > MAX_POINTS {
        return Err(bad(JOURNAL, "too many connections for a single report"));
    }

    let mut routes = BTreeMap::<Guid, Measured<'_>>::new();
    let mut line_routes = BTreeMap::new();
    for link in &links {
        let Some(Element::ElectricalLine(line)) = model.elements.get(link.id) else { continue };
        let heads: BTreeSet<_> = line.segments.iter().map(|&wire| super::lines::route_head(model, wire)).collect();
        for &head in &heads {
            routes.entry(head).or_default();
        }
        line_routes.insert(link.id, heads);
    }
    for (_, guid, element) in model.elements.with_guids() {
        let Element::Wire(wire) = element else { continue };
        let owner = wire.feeder.as_ref().map_or(guid, |f| f.wire);
        let head = super::lines::route_head(model, owner);
        let Some(info) = routes.get_mut(&head) else { continue };
        if let Some(geometry) = model.run_geom(element) {
            *info.length.get_or_insert(0.0) += geometry.length();
        }
        if wire.feeder.is_none() {
            info.marks.extend(mark(&wire.params));
            if !wire.cable.trim().is_empty() {
                info.cables.insert(wire.cable.trim());
            }
            if !wire.type_name.trim().is_empty() {
                info.types.insert(wire.type_name.trim());
            }
        }
    }
    for (&head, info) in &mut routes {
        if let Some(length) = &mut info.length
            && let Some(Element::Wire(wire)) = model.elements.get(head)
        {
            *length *= 1.0 + wire.reserve / 100.0;
        }
    }
    let joined = |set: BTreeSet<&str>| (!set.is_empty()).then(|| set.into_iter().collect::<Vec<_>>().join(" / "));
    Ok(links
        .into_iter()
        .map(|link| {
            let kind = if link.ends.iter().any(|e| e.side == PortSide::Front) {
                CableKind::PatchCord
            } else if link.ends.iter().any(|e| e.side == PortSide::Rear) {
                CableKind::Permanent
            } else {
                CableKind::Direct
            };
            let mut info = Measured::default();
            for head in line_routes.remove(&link.id).into_iter().flatten() {
                if let Some(route) = routes.get(&head) {
                    if let Some(length) = route.length {
                        *info.length.get_or_insert(0.0) += length;
                    }
                    info.marks.extend(&route.marks);
                    info.cables.extend(&route.cables);
                    info.types.extend(&route.types);
                }
            }
            CableRow {
                line: link.id,
                mark: joined(info.marks).unwrap_or_else(|| format!("СКС-{}", link.id)),
                kind,
                ends: link.ends.map(|end| marked(model, end)),
                cable: joined(info.cables),
                wire_type: joined(info.types),
                length_mm: info.length.map(hundredth),
                status: if info.length.is_some() { CableStatus::Routed } else { CableStatus::Unrouted },
            }
        })
        .collect())
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum ChannelStatus {
    Connected,
    MissingFront,
    MissingRear,
    Direct,
}

#[derive(Serialize)]
pub struct ChannelRow {
    panel: Option<MarkedPort>,
    switch: Option<MarkedPort>,
    target: Option<MarkedPort>,
    front_line: Option<Id>,
    rear_line: Option<Id>,
    front_routed: bool,
    rear_routed: bool,
    cord_length_mm: Option<u32>,
    status: ChannelStatus,
    trace: Endpoint,
}

pub fn commutation(model: &Model, cabinet: Id) -> Result<Vec<ChannelRow>, String> {
    let host = rack::component(model, cabinet)?;
    if rack::grid(model, host).is_none_or(|g| g.kind != RackKind::Rack) {
        return Err(bad(COMMUTATION, "select a 19-inch rack"));
    }
    let devices: BTreeSet<_> = rack::members(model, model.guid(cabinet)).map(|member| member.0).collect();
    let belongs = |end: Endpoint| devices.contains(&end.device);
    // Build complete channels before filtering by cabinet, including links to a remote panel face.
    let links = sks::links(model);
    let lengths: BTreeMap<_, _> =
        sks::cords(model, &links).into_iter().filter(|cord| cord.connected).map(|cord| ((cord.panel, cord.port), cord.length_mm)).collect();
    let mut rows = Vec::new();
    for mut row in sks::rows(&links) {
        if ![row.patch, row.switch, row.outlet].into_iter().flatten().any(belongs) {
            continue;
        }
        if rows.len() == MAX_POINTS {
            return Err(bad(COMMUTATION, "too many channels for a single report"));
        }
        if row.patch.is_none() && !row.switch.is_some_and(belongs) && row.outlet.is_some_and(belongs) {
            std::mem::swap(&mut row.switch, &mut row.outlet);
        }
        let (status, trace) = if let Some(panel) = row.patch {
            if row.front_line.is_none() {
                (ChannelStatus::MissingFront, Endpoint { side: PortSide::Rear, ..panel })
            } else if row.rear_line.is_none() {
                (ChannelStatus::MissingRear, panel)
            } else {
                (ChannelStatus::Connected, panel)
            }
        } else if let Some(switch) = row.switch {
            (ChannelStatus::Direct, switch)
        } else {
            continue;
        };
        rows.push(ChannelRow {
            panel: row.patch.map(|end| marked(model, end)),
            switch: row.switch.map(|end| marked(model, end)),
            target: row.outlet.map(|end| marked(model, end)),
            front_line: row.front_line,
            rear_line: row.rear_line,
            front_routed: row.front_routed,
            rear_routed: row.rear_routed,
            cord_length_mm: row.patch.and_then(|p| lengths.get(&(p.device, p.port)).copied()),
            status,
            trace,
        });
    }
    Ok(rows)
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum Report {
    Journal(Vec<CableRow>),
    Commutation(Vec<ChannelRow>),
}

fn words(ru: bool, label: (&'static str, &'static str)) -> &'static str {
    if ru { label.1 } else { label.0 }
}

impl Report {
    pub fn table(&self, ru: bool) -> Table {
        type Headings = &'static [(&'static str, &'static str)];
        let (headings, kinds, rows): (Headings, &[Kind], Vec<Vec<Value>>) = match self {
            Self::Journal(rows) => (
                &[
                    ("Cable mark", "Марка кабеля"),
                    ("Line ID", "№ линии"),
                    ("Section", "Участок"),
                    ("Cable / wire type", "Кабель / тип провода"),
                    ("From port", "Порт от"),
                    ("To port", "Порт до"),
                    ("Route length (mm)", "Длина трассы (мм)"),
                    ("Status", "Статус"),
                ],
                &[Kind::Text, Kind::Number, Kind::Text, Kind::Text, Kind::Text, Kind::Text, Kind::Number, Kind::Text],
                rows.iter()
                    .map(|row| {
                        let kind = match row.kind {
                            CableKind::PatchCord => ("Patch cord", "Патч-корд"),
                            CableKind::Permanent => ("Permanent cable", "Стационарный кабель"),
                            CableKind::Direct => ("Direct link", "Прямая линия"),
                        };
                        let status = match row.status {
                            CableStatus::Routed => ("Routed", "Проложено"),
                            CableStatus::Unrouted => ("Not routed", "Без трассы"),
                        };
                        let model = match (row.cable.as_ref(), row.wire_type.as_ref()) {
                            (Some(cable), Some(ty)) if cable != ty => Some(format!("{cable} · {ty}")),
                            (Some(cable), _) | (_, Some(cable)) => Some(cable.clone()),
                            _ => None,
                        };
                        let port = |p: &MarkedPort| {
                            let face = match p.end.side {
                                PortSide::Front => Some(words(ru, ("front", "лицо"))),
                                PortSide::Rear => Some(words(ru, ("rear", "тыл"))),
                                _ => None,
                            };
                            face.map_or_else(|| p.mark.clone(), |face| format!("{} · {face}", p.mark))
                        };
                        vec![
                            json!(row.mark),
                            json!(row.line),
                            json!(words(ru, kind)),
                            json!(model),
                            json!(port(&row.ends[0])),
                            json!(port(&row.ends[1])),
                            json!(row.length_mm),
                            json!(words(ru, status)),
                        ]
                    })
                    .collect(),
            ),
            Self::Commutation(rows) => (
                &[
                    ("Patch-panel port", "Порт панели"),
                    ("Switch port", "Порт коммутатора"),
                    ("End device / switch", "Абонент / коммутатор"),
                    ("Front / direct line", "Лицевая / прямая линия"),
                    ("Rear line", "Тыльная линия"),
                    ("Patch cord (m)", "Патч-корд (м)"),
                    ("Channel status", "Статус канала"),
                ],
                &[Kind::Text, Kind::Text, Kind::Text, Kind::Text, Kind::Text, Kind::Number, Kind::Text],
                rows.iter()
                    .map(|row| {
                        let status = match row.status {
                            ChannelStatus::Connected => ("Connected", "Подключён"),
                            ChannelStatus::MissingFront => ("Missing patch cord", "Нет шнура спереди"),
                            ChannelStatus::MissingRear => ("Missing rear cable", "Нет кабеля сзади"),
                            ChannelStatus::Direct => ("Direct", "Напрямую"),
                        };
                        let port = |p: &Option<MarkedPort>| json!(p.as_ref().map(|p| &p.mark));
                        let line = |id: Option<Id>, routed| {
                            json!(id.map(|id| if routed {
                                format!("№{id}")
                            } else {
                                format!("№{id} · {}", words(ru, ("not routed", "без трассы")))
                            }))
                        };
                        vec![
                            port(&row.panel),
                            port(&row.switch),
                            port(&row.target),
                            line(row.front_line, row.front_routed),
                            line(row.rear_line, row.rear_routed),
                            json!(row.cord_length_mm.map(|mm| f64::from(mm) / 1000.0)),
                            json!(words(ru, status)),
                        ]
                    })
                    .collect(),
            ),
        };
        Table {
            columns: headings.iter().zip(kinds).map(|(&label, &kind)| Column { heading: words(ru, label).into(), kind }).collect(),
            rows,
            ids: Vec::new(),
            totals: None,
        }
    }

    pub fn trace_port(&self, row: usize, col: usize) -> Option<Endpoint> {
        match self {
            Self::Journal(rows) => rows.get(row)?.ends.get(col.checked_sub(4)?).map(|p| p.end),
            Self::Commutation(rows) => {
                let row = rows.get(row)?;
                match col {
                    0 if row.panel.is_some() => Some(row.trace),
                    1 => row.switch.as_ref().map(|p| p.end),
                    2 => row.target.as_ref().map(|p| p.end),
                    _ => None,
                }
            }
        }
    }
}

fn export(command: &str, s: &Session, p: &Value, report: &Report, title: (&'static str, &'static str)) -> Result<(), String> {
    let ru = match string(command, p, "lang")?.as_deref() {
        None => s.model.language == Language::Russian,
        Some("ru") => true,
        Some("en") => false,
        Some(_) => return Err(bad(command, "lang must be en or ru")),
    };
    if let Some(path) = string(command, p, "path")? {
        let extension = path.to_ascii_lowercase();
        if !extension.ends_with(".csv") && !extension.ends_with(".xlsx") {
            return Err(bad(command, "path must end in .csv or .xlsx"));
        }
        super::ods::export_report_table_with_xlsx(command, &report.table(ru), &path, words(ru, title), |table, title| {
            let (headings, rows) = crate::schedule::cells(table);
            crate::xlsx::fitted_workbook(title, &headings, &rows, ru.then_some("ISOCPEUR"))
        })?;
    }
    Ok(())
}

fn journal_command(s: &mut Session, p: &Value) -> R {
    only(JOURNAL, p, &["path", "lang"])?;
    let report = Report::Journal(journal(&s.model)?);
    export(JOURNAL, s, p, &report, ("SKS cable journal", "Кабельный журнал СКС"))?;
    Ok(json!({"rows":report}))
}

fn commutation_command(s: &mut Session, p: &Value) -> R {
    only(COMMUTATION, p, &["cabinet", "path", "lang"])?;
    let cabinet = element_id(COMMUTATION, &s.model, &p["cabinet"])?;
    let report = Report::Commutation(commutation(&s.model, cabinet)?);
    export(COMMUTATION, s, p, &report, ("Rack patching table", "Таблица коммутации"))?;
    Ok(json!({"cabinet":cabinet,"rows":report}))
}
