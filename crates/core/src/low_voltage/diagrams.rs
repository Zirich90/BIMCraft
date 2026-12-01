use super::systems::{DiagramPaper, System};
use crate::commands::*;
use crate::engine::{Command, Files, Session};
use crate::model::{Element, Model};
use crate::pdf;
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn electrical_line_diagram(s: &mut Session, p: &Value) -> R {
    let c = "electrical_line_diagram";
    if !p.is_object() {
        return Err(bad(c, "parameters must be an object"));
    }
    only(c, p, &["id", "system", "mode", "path", "paper"])?;
    let m = &s.model;
    let selected = id_opt(c, p, "id")?.map(|guid| element_id(c, m, &json!(guid))).transpose()?;
    let system = string(c, p, "system")?;
    let mode = string(c, p, "mode")?.unwrap_or_else(|| "overview".into());
    if !matches!(mode.as_str(), "overview" | "full" | "simplified" | "grouped") {
        return Err(bad(c, "mode must be overview, full, simplified or grouped"));
    }
    let requested = p
        .get("paper")
        .map(|paper| serde_json::from_value::<DiagramPaper>(paper.clone()))
        .transpose()
        .map_err(|_| bad(c, "paper must be a4 or a3"))?;
    let paper = if mode == "overview" {
        requested.unwrap_or(m.low_voltage_graphics.paper)
    } else {
        if requested == Some(DiagramPaper::A4) {
            return Err(bad(c, "A4 is available in overview mode"));
        }
        DiagramPaper::A3
    };
    let path = string(c, p, "path")?;
    if path.as_ref().is_some_and(|p| !p.to_lowercase().ends_with(".pdf")) {
        return Err(bad(c, "path must end in .pdf"));
    }
    let diagram = super::diagram_layout::build(m, selected, system.as_deref(), None).map_err(|e| bad(c, e))?;
    let (pages, segments) = diagram_pages(m, selected, system.as_deref(), &mode, paper).map_err(|e| bad(c, e))?;
    if let Some(path) = path {
        if pages.is_empty() {
            return Err(bad(c, "no lines match the PDF selection"));
        }
        let refs: Vec<_> = pages.iter().map(|page| (page, paper.size())).collect();
        let bytes = pdf::pdf(&refs);
        if bytes.len() as u64 > MAX_FILE {
            return Err(bad(c, "PDF exceeds the file size limit"));
        }
        crate::autosave::atomic_write_bytes(std::path::Path::new(&path), &bytes).map_err(|e| bad(c, e))?;
    }
    let rings: Vec<_> = diagram
        .heads
        .iter()
        .flat_map(|head| &head.lines)
        .filter_map(|&line| {
            let (from, to) = ring(m, line)?;
            Some(json!({"line":line,"from":from,"to":to}))
        })
        .collect();
    let notes: BTreeSet<_> = pages.iter().flat_map(|page| page.notes.iter().cloned()).collect();
    Ok(json!({"mode":mode,"diagram":diagram,"segments":segments,"rings":rings,"pages":pages.len(),
        "paper_mm":paper.size(),"diagnostics":notes}))
}

pub(crate) const ELECTRICAL_LINE_DIAGRAM: Command = other_files(
    "electrical_line_diagram",
    "Electrical Line Structural Diagram",
    "{id?:line id|GUID, system?:string, mode?:overview|full|simplified|grouped, paper?:a4|a3, path?:PDF} structural diagram by explicit line and floor. Overview is default and shows floor bands, source symbols, risers, grouped devices and the SPDS title block; full uses detailed pages by floor; simplified keeps first/last of identical consecutive devices and counts omitted devices, without crossing floors, forks or locked marks. Grouped lists types and quantities per floor/line. Uses family symbols and shows explicit branch and ring links. Returns inventory, segment identities, page count and diagnostics; optional atomic PDF (A4 or A3 for overview). At most 10000 member occurrences and 64 pages; project unchanged",
    electrical_line_diagram,
    Files::Conditional,
);

/// The drawings shown by the desktop, in the same order and colours as the standalone PDF.
pub fn electrical_diagram_preview(model: &Model) -> Result<Vec<crate::render::Drawing>, String> {
    diagram_pages(model, None, None, "overview", model.low_voltage_graphics.paper).map(|(pages, _)| pages)
}

pub(super) fn ring(m: &Model, id: crate::ids::Id) -> Option<(crate::ids::Id, crate::ids::Id)> {
    let Element::ElectricalLine(line) = m.elements.get(id)? else { return None };
    let (from, to) = line.ring()?;
    Some((m.elements.id(from)?, m.elements.id(to)?))
}

type DiagramPages = (Vec<crate::render::Drawing>, Vec<super::diagram_devices::Segment>);

fn diagram_pages(
    m: &Model,
    selected: Option<crate::ids::Id>,
    system: Option<&str>,
    mode: &str,
    paper: DiagramPaper,
) -> Result<DiagramPages, String> {
    let sections = if selected.is_some() {
        vec![None]
    } else {
        let mut sections = BTreeSet::new();
        for element in m.elements.values() {
            match element {
                Element::ElectricalLine(line)
                    if system.is_none_or(|name| {
                        name == line.system || System::named(name).is_some_and(|profile| line.system_profile() == Some(profile))
                    }) =>
                {
                    sections.insert(Some(line.section()));
                }
                Element::Component(c) if c.is_placed() && mode == "overview" => {
                    sections.extend(
                        c.systems
                            .iter()
                            .filter(|profile| system.is_none_or(|name| super::systems::matches_name(**profile, name)))
                            .map(|profile| Some(profile.section())),
                    );
                }
                _ => {}
            }
        }
        sections.into_iter().collect()
    };
    let mut pages = Vec::new();
    let mut segments = Vec::new();
    for section in sections {
        let (drawings, members) = section_pages_with_paper(m, selected, system, section, mode, paper)?;
        if pages.len() + drawings.len() > 64 {
            return Err("diagram needs more than 64 pages; filter by system".into());
        }
        pages.extend(drawings);
        segments.extend(members);
    }
    Ok((pages, segments))
}

pub(super) fn section_pages(
    m: &Model,
    selected: Option<crate::ids::Id>,
    system: Option<&str>,
    section: Option<&str>,
    mode: &str,
) -> Result<(Vec<crate::render::Drawing>, Vec<super::diagram_devices::Segment>), String> {
    section_pages_with_paper(
        m,
        selected,
        system,
        section,
        mode,
        if mode == "overview" { m.low_voltage_graphics.paper } else { DiagramPaper::A3 },
    )
}

fn section_pages_with_paper(
    m: &Model,
    selected: Option<crate::ids::Id>,
    system: Option<&str>,
    section: Option<&str>,
    mode: &str,
    paper: DiagramPaper,
) -> Result<DiagramPages, String> {
    let diagram = super::diagram_layout::build(m, selected, system, section)?;
    if mode == "grouped" {
        return Ok((super::diagram_layout::draw(m, &diagram)?, Vec::new()));
    }
    let simplified = mode == "simplified";
    let segments = super::diagram_devices::segments(m, selected, system, section, simplified)?;
    let pages = if mode == "overview" {
        super::diagram_overview::draw(m, &diagram, paper)?
    } else {
        super::diagram_layout::draw_devices(m, &diagram, &segments, simplified)?
    };
    Ok((pages, segments))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{Prim, Rgb};

    #[test]
    fn overview_style_refuses_unusable_layouts() {
        for groups in [0, 8] {
            assert!(serde_json::from_value::<super::super::systems::OverviewStyle>(json!({"groups_per_block":groups})).is_err());
        }
        assert!(
            serde_json::from_value::<super::super::systems::OverviewStyle>(json!({"groups_per_block":3,"inline_terminal":false})).is_ok()
        );
    }

    #[test]
    fn preview_draws_custom_line_colours_and_family_marks_from_the_current_model() {
        let mut session = Session::new();
        let created = session
            .script(
                r#"
                family {"name":"Site detector","category":"equipment","types":{"A":{}},"symbols":[{"dot":{"centre":[0,0],"radius":2}}]}
                @head = component {"family":"Fire Alarm Panel","at":[0,0]}
                @device = component {"family":"Site detector","at":[500,0]}
                @line = electrical_line {"source":"@head","devices":["@device"],"diagram_color":[157,58,136]}
                "#,
            )
            .unwrap();
        let line = created[3]["id"].as_u64().unwrap();
        let has_color = |session: &Session, color| {
            electrical_diagram_preview(&session.model)
                .unwrap()
                .iter()
                .flat_map(|page| &page.prims)
                .any(|prim| matches!(prim, Prim::Fill { color: fill, .. } if *fill == color))
        };
        assert!(has_color(&session, Rgb(157, 58, 136)));
        assert!(session.execute("electrical_line_edit", &json!({"id":line,"diagram_color":[300,0,0]})).is_err());
        session.execute("electrical_line_edit", &json!({"id":line,"diagram_color":[0,88,121]})).unwrap();
        assert!(has_color(&session, Rgb(0, 88, 121)));
        session.execute("undo", &json!({})).unwrap();
        assert!(has_color(&session, Rgb(157, 58, 136)));
    }
}

#[cfg(test)]
mod topology_tests {
    use super::*;
    use crate::render::{Prim, Rgb};

    #[test]
    fn overview_pairs_explicit_ring_and_branch_connections_across_floors() {
        let mut s = Session::new();
        let r = s
            .script(
                r#"
                level {"name":"Upper","elevation":3300}
                @head = component {"family":"Fire Alarm Panel","at":[0,0]}
                @a = component {"family":"Smoke Detector","at":[1000,0]}
                @b = component {"family":"Smoke Detector","level":"Upper","at":[2000,0]}
                @c = component {"family":"Heat Detector","level":"Upper","at":[2000,1000]}
                @line = electrical_line {"source":"@head","devices":["@a","@b"],"branches":[{"from":"@a","devices":["@c"]}],"profile":"sps"}
                "#,
            )
            .unwrap();
        let line = r[5]["id"].clone();
        let open_primitive_count = electrical_diagram_preview(&s.model).unwrap()[0].prims.len();
        let open = s.execute("electrical_line_diagram", &json!({"id":line,"mode":"overview"})).unwrap();
        assert!(open["rings"].as_array().unwrap().is_empty());
        assert!(open["segments"].as_array().unwrap().iter().any(|seg| seg["branch"] == true && seg["from"] == r[2]["id"]));
        assert!(s.execute("electrical_line_edit", &json!({"id":line,"ring_to":r[4]["id"]})).is_err());
        s.execute("electrical_line_edit", &json!({"id":line,"ring_to":r[1]["id"]})).unwrap();
        let closed = s.execute("electrical_line_diagram", &json!({"id":line,"mode":"overview"})).unwrap();
        assert_eq!(closed["rings"], json!([{"line":line,"from":r[3]["id"],"to":r[1]["id"]}]));
        assert_eq!(closed["pages"], 1);
        let drawn = electrical_diagram_preview(&s.model).unwrap();
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].prims.len(), open_primitive_count);
        assert!(drawn[0].prims.iter().any(|prim| matches!(prim, Prim::Line { color: Rgb(196, 25, 34), .. })));
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(s.execute("electrical_line_diagram", &json!({"id":line,"mode":"overview"})).unwrap(), open);
    }
}
