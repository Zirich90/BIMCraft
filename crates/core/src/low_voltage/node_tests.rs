use crate::{engine::Session, model::Element, render};
use serde_json::json;

#[test]
fn node_places_one_plan_symbol_and_opens_live_connections_without_moving_equipment() {
    let mut s = Session::new();
    let result = s
        .script(
            r#"
        family {"name":"Device","category":"equipment","types":{"A":{}},"symbols":[{"line":[[-100,0],[100,0]]}]}
        @a = component {"family":"Device","at":[0,0]}
        @b = component {"family":"Device","at":[1500,0]}
        @c = component {"family":"Device","at":[2600,500]}
        @wire = wire {"points":[[0,0],[400,500],[1500,0]]}
        @line = electrical_line {"source":"@a","devices":["@b","@c"],"segments":["@wire.ids.0"],"mark_prefix":"АЛС"}
        electrical_node {"name":"Щит ПС","devices":["@a","@b"]}
    "#,
        )
        .unwrap();
    let id = |n: usize| result[n]["id"].as_u64().unwrap();
    let (a, b, c, line, node) = (id(1), id(2), id(3), id(5), id(6));
    let level = s.model.levels()[0].0;
    let before = s.model.clone();
    assert!(s.model.anchor(node).is_none());
    let graph = s.execute("electrical_node_diagram", &json!({"id":node})).unwrap();
    assert_eq!(graph["connections"].as_array().unwrap().len(), 2);
    assert_eq!(graph["connections"][1]["to"]["id"], c);
    s.execute("electrical_node", &json!({"id":node,"view":level,"at":[800,700]})).unwrap();
    assert_eq!(s.model.anchor(node), Some(crate::geom::P2(800.0, 700.0)));
    for equipment in [a, b, c, result[4]["ids"][0].as_u64().unwrap(), line] {
        assert_eq!(before.elements.get(equipment), s.model.elements.get(equipment));
    }
    let drawing = render::plan(&s.model, level, 800, 600);
    assert!(drawing.owners.contains(&Some(node)));
    assert!(!drawing.owners.contains(&Some(a)));
    assert!(!drawing.owners.contains(&Some(b)));
    assert!(drawing.owners.contains(&Some(c)));
    assert!(drawing.owners.contains(&Some(result[4]["ids"][0].as_u64().unwrap())));
    assert_eq!(super::nodes::preview(&s.model, node).unwrap().len(), 1);
    s.execute("electrical_line_edit", &json!({"id":line,"devices":[b]})).unwrap();
    assert_eq!(s.execute("electrical_node_diagram", &json!({"id":node})).unwrap()["connections"].as_array().unwrap().len(), 1);
    s.execute("undo", &json!({})).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("node.bimc");
    s.execute("save", &json!({"path":path})).unwrap();
    let mut loaded = Session::new();
    loaded.execute("open", &json!({"path":path})).unwrap();
    assert_eq!(loaded.model.elements.get(node), s.model.elements.get(node));
    loaded.execute("delete", &json!({"ids":[b]})).unwrap();
    assert!(matches!(loaded.model.elements.get(node),Some(Element::ElectricalNode(n)) if n.devices == [loaded.model.guid(a)]));
}

#[test]
fn compact_node_places_devices_in_two_columns_with_connections_on_the_same_sheet() {
    let mut s = Session::new();
    let ids = s
        .script(
            r#"
        family {"name":"Detector","category":"equipment","types":{"A":{}},"symbols":[{"dot":{"centre":[0,0],"radius":2}}]}
        @a = component {"family":"Detector","at":[0,0]}
        @b = component {"family":"Detector","at":[500,0]}
        @c = component {"family":"Detector","at":[1000,0]}
        electrical_line {"source":"@a","devices":["@b","@c"],"mark_prefix":"P1","diagram_color":[15,100,40]}
        electrical_node {"name":"Панель","devices":["@a","@b","@c"]}
        "#,
        )
        .unwrap();
    let pages = super::nodes::preview(&s.model, ids[5]["id"].as_u64().unwrap()).unwrap();
    assert_eq!(pages.len(), 1);
    let px = |index: usize| {
        let owner = ids[index]["id"].as_u64();
        pages[0]
            .prims
            .iter()
            .zip(&pages[0].owners)
            .find_map(|(prim, id)| match prim {
                render::Prim::Fill { rings, color: render::PAPER } if *id == owner => Some(rings[0][0].0),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(px(1), px(2));
    assert!(px(3) > px(2));
    assert!(pages[0].prims.iter().any(|p| matches!(p, render::Prim::Line { color: render::Rgb(15, 100, 40), .. })));
}

#[test]
fn overview_uses_a3_spds_frame_and_places_floor_bands_on_one_sheet() {
    let mut s = Session::new();
    s.script(
        r#"
        @upper = level {"name":"Upper","elevation":3300}
        @a = component {"family":"Fire Alarm Panel","at":[0,0]}
        @b = component {"family":"Smoke Detector","at":[1500,0]}
        @c = component {"family":"Smoke Detector","level":"@upper","at":[2600,500]}
        electrical_line {"source":"@a","devices":["@b","@c"],"mark_prefix":"АЛС","diagram_color":[196,25,34]}
    "#,
    )
    .unwrap();
    let pages = crate::low_voltage::electrical_diagram_preview(&s.model).unwrap();
    assert_eq!(pages.len(), 1);
    let has = |first, end| {
        pages[0].prims.iter().any(|prim| matches!(prim,render::Prim::Line {pts,..} if pts.first()==Some(&first) && pts.contains(&end)))
    };
    assert!(has((100.0, 25.0), (2075.0, 1460.0)));
    assert!(has((1150.0, 1185.0), (2075.0, 1460.0)));
    // Both floors have one equipment group, so the wire terminates at its centre.
    let endpoints: Vec<_> = pages[0]
        .prims
        .iter()
        .filter_map(|prim| match prim {
            render::Prim::Line { pts, color: render::Rgb(196, 25, 34), .. }
                if pts.len() == 2 && pts[0].0 == 670.0 && pts[0].1 == pts[1].1 =>
            {
                Some(pts[1].0)
            }
            _ => None,
        })
        .collect();
    assert_eq!(endpoints, [1000.0, 1000.0]);
}

#[test]
fn overview_continues_the_group_baseline_to_the_terminal_relay() {
    let mut s = Session::new();
    let ids = s.script(
        r#"
        @head = component {"family":"Fire Alarm Panel","at":[0,0]}
        @first = component {"family":"Smoke Detector","at":[500,0]}
        @last = component {"family":"Heat Detector","at":[1000,0]}
        @relay = component {"family":"Fire Alarm Panel","at":[1500,0]}
        @wire = wire {"points":[[1500,0],[2000,0]]}
        electrical_line {"source":"@relay","devices":[],"segments":["@wire.ids.0"],"mark_prefix":"C1"}
        electrical_line {"source":"@head","devices":["@first","@last"],"branches":[{"from":"@first","devices":["@relay"]}],"diagram_color":[196,25,34]}
        "#,
    ).unwrap();
    let incoming = ids[6]["id"].as_u64();
    let pages = super::electrical_diagram_preview(&s.model).unwrap();
    let page = &pages[0];
    assert!(page.prims.iter().zip(&page.owners).any(|(p, owner)| {
        *owner == incoming
            && matches!(p, render::Prim::Line {pts, color: render::Rgb(196,25,34), .. }
            if pts.len() == 2 && pts[0].0 == 1165.0 && pts[1].0 == 1450.0 && pts[0].1 == pts[1].1)
    }));
}

#[test]
fn diagram_symbol_masks_the_wire_with_its_outline() {
    let mut s = Session::new();
    let ids = s
        .script(
            r#"
        family {"name":"Triangle","category":"equipment","types":{"A":{}},"symbols":[{"line":[[-100,-100],[100,-100],[0,100],[-100,-100]]}]}
        @head = component {"family":"Triangle","at":[0,0]}
        @device = component {"family":"Triangle","at":[1000,0]}
        @outside = component {"family":"Triangle","at":[2000,0]}
        electrical_line {"source":"@head","devices":["@device","@outside"],"diagram_color":[196,25,34]}
        electrical_node {"name":"Panel","devices":["@head","@device"]}
        "#,
        )
        .unwrap();
    let device = ids[2]["id"].as_u64().unwrap();
    let node = ids[5]["id"].as_u64().unwrap();
    let overview = super::electrical_diagram_preview(&s.model).unwrap();
    let detail = super::nodes::preview(&s.model, node).unwrap();
    for page in [&overview[0], &detail[0]] {
        let mask = page.owners.iter().position(|owner| *owner == Some(device)).unwrap();
        assert!(matches!(&page.prims[mask], render::Prim::Fill { rings, color: render::Rgb(255, 255, 255) }
            if rings.len() == 1 && rings[0].len() == 3));
        assert!(matches!(&page.prims[mask + 1], render::Prim::Line { .. }));
        assert!(
            page.prims[..mask].iter().any(|prim| matches!(prim, render::Prim::Line { color, .. } if *color == render::Rgb(196, 25, 34)))
        );
    }
}

#[test]
fn spds_lettering_uses_isocpeur_and_configurable_width() {
    let mut s = Session::new();
    let default = crate::text::types(crate::language::Language::Russian);
    assert_eq!(default["2.5mm"].font, "ISOCPEUR");
    assert_eq!(default["2.5mm"].width_factor, 0.85);
    let mut drawing = render::Drawing::new(crate::sheet::page(crate::geom::P2(420.0, 297.0)));
    super::spds::a3(&mut drawing, &s.model, "Структурная схема", 1, 1);
    let narrow = drawing.text_width("Щит ПС", 12.5);
    s.execute("text_type", &json!({"name":"СПДС","font":"ISOCPEUR","width_factor":1.0})).unwrap();
    super::spds::a3(&mut drawing, &s.model, "Структурная схема", 1, 1);
    assert!((narrow / drawing.text_width("Щит ПС", 12.5) - 0.85).abs() < 0.001);
}

#[test]
fn node_and_overview_draw_shared_equipment_once() {
    let mut s = Session::new();
    let r = s
        .script(
            r#"
        family {"name":"Address Detector","category":"equipment","types":{"A":{}},"symbols":[{"dot":{"centre":[0,0],"radius":2}}]}
        @a = component {"family":"Address Detector","at":[0,0]}
        @b = component {"family":"Address Detector","at":[1500,0]}
        @c = component {"family":"Address Detector","at":[2600,500]}
        electrical_line {"source":"@a","devices":["@b","@c"],"mark_prefix":"P1"}
        electrical_line {"source":"@a","devices":["@b"],"mark_prefix":"RL1"}
        electrical_node {"name":"Щит ПС","devices":["@a","@b"]}
    "#,
        )
        .unwrap();
    let id = |i: usize| r[i]["id"].as_u64().unwrap();
    for pages in [super::nodes::preview(&s.model, id(6)).unwrap(), crate::low_voltage::electrical_diagram_preview(&s.model).unwrap()] {
        for device in [id(1), id(2)] {
            assert_eq!(
                pages
                    .iter()
                    .flat_map(|p| p.prims.iter().zip(&p.owners))
                    .filter(|(prim, owner)| **owner == Some(device)
                        && matches!(prim, render::Prim::Fill { color, .. } if *color != render::PAPER))
                    .count(),
                1
            );
        }
    }
}
