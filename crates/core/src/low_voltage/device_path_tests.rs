use crate::engine::Session;
use crate::model::Element;
use serde_json::{Value, json};

fn run(s: &mut Session, name: &str, params: Value) -> Value {
    s.execute(name, &params).unwrap_or_else(|error| panic!("{name}: {error}"))
}

#[test]
fn fire_wire_runs_across_ceiling_down_to_the_wall_and_then_to_the_panel() {
    let mut s = Session::new();
    run(&mut s, "wall", json!({"points":[[0,0],[8000,0],[8000,6000],[0,6000],[0,0]]}));
    run(&mut s, "ceiling", json!({"boundary":[[100,100],[7900,100],[7900,5900],[100,5900]],"offset":3000}));
    let detector = run(&mut s, "component", json!({"family":"Smoke Detector","at":[6000,3500]}))["id"].clone();
    let panel = run(&mut s, "component", json!({"family":"Fire Alarm Panel","at":[1200,200]}))["id"].clone();
    let report =
        run(&mut s, "wire_devices", json!({"from":detector,"to":panel,"height":2400,"from_point":[0,0,3000],"to_point":[0,0,1500]}));
    let points: Vec<[f64; 3]> = serde_json::from_value(report["points"].clone()).unwrap();
    assert!(points.windows(2).any(|p| p[0][0] == 6000.0 && p[0][2] > 2900.0 && (p[1][2] - 2400.0).abs() < 0.01 && p[0][..2] == p[1][..2]));
    assert!(points.windows(2).any(|p| (p[0][0] - p[1][0]).abs() > 4000.0 && p[0][1] == p[1][1] && p[0][2] == 2400.0 && p[1][2] == 2400.0));
    let back = run(&mut s, "wire_devices", json!({"from":panel,"to":detector,"height":2400,"from_point":[0,0,1500],"to_point":[0,0,3000]}));
    let mut backwards = back["points"].as_array().unwrap().clone();
    backwards.reverse();
    assert_eq!(backwards, *report["points"].as_array().unwrap());
    assert_eq!(s.model.check(), Ok(()));
}

#[test]
fn wall_wire_follows_rotated_wall_axes_and_can_be_split_into_a_bend() {
    let mut s = Session::new();
    run(&mut s, "wall", json!({"points":[[0,0],[6400,4800],[2800,9600],[-3600,4800],[0,0]]}));
    let a = run(&mut s, "component", json!({"family":"Motion Detector","at":[1480,1360]}))["id"].clone();
    let b = run(&mut s, "component", json!({"family":"Motion Detector","at":[4680,3760]}))["id"].clone();
    let report = run(&mut s, "wire_devices", json!({"from":a,"to":b,"height":2200,"from_point":[0,0,2200],"to_point":[0,0,2200]}));
    let points: Vec<[f64; 3]> = serde_json::from_value(report["points"].clone()).unwrap();
    assert!(points.iter().all(|p| p[2] == 2200.0));
    let along = |x: f64, y: f64| (0.8 * y - 0.6 * x).abs() < 0.01;
    let across = |x: f64, y: f64| (0.8 * x + 0.6 * y).abs() < 0.01;
    assert!(points.windows(2).all(|p| {
        let dx = p[1][0] - p[0][0];
        let dy = p[1][1] - p[0][1];
        along(dx, dy) || across(dx, dy)
    }));
    let ids = report["ids"].as_array().unwrap();
    let id = ids[1].as_u64().unwrap();
    let head = super::lines::route_head(&s.model, s.model.guid(id));
    let g = s.model.run_geom(s.model.elements.get(id).unwrap()).unwrap();
    let at = [(g.a[0] + g.b[0]) / 2.0 - 50.0, (g.a[1] + g.b[1]) / 2.0 + 50.0];
    let split = run(&mut s, "split", json!({"id":id,"fraction":0.5,"to":at}));
    let new = split["ids"][1].as_u64().unwrap();
    assert_eq!(super::lines::route_head(&s.model, s.model.guid(new)), head);
    assert_eq!(s.model.check(), Ok(()));
}

#[test]
fn split_keeps_a_standalone_segment_with_its_new_bend() {
    let mut s = Session::new();
    let id = run(&mut s, "wire", json!({"points":[[0,0],[4000,0]]}))["ids"][0].as_u64().unwrap();
    let root = s.model.guid(id);
    let new = run(&mut s, "split", json!({"id":id,"fraction":0.5,"to":[2000,900]}))["ids"][1].as_u64().unwrap();
    assert_eq!(super::lines::route_members(&s.model, root).len(), 2);
    assert!(matches!(s.model.elements.get(new),Some(Element::Wire(wire)) if wire.route==Some(root)));
}

#[test]
fn a_ceiling_path_stays_inside_the_concave_room() {
    let mut s = Session::new();
    run(&mut s, "wall", json!({"points":[[0,0],[8000,0],[8000,2600],[5200,2600],[5200,6200],[0,6200],[0,0]]}));
    let a = run(&mut s, "component", json!({"family":"Smoke Detector","at":[6900,1600]}))["id"].clone();
    let b = run(&mut s, "component", json!({"family":"Smoke Detector","at":[2700,5000]}))["id"].clone();
    let plan = run(&mut s, "wire_devices", json!({"from":a,"to":b,"from_point":[0,0,3000],"to_point":[0,0,3000]}));
    let points: Vec<[f64; 3]> = serde_json::from_value(plan["points"].clone()).unwrap();
    assert!(points.len() >= 3);
    for leg in points.windows(2) {
        assert_eq!(leg[0][2], 3000.0);
        assert_eq!(leg[1][2], 3000.0);
        assert!((leg[0][0] - leg[1][0]).abs() < 0.01 || (leg[0][1] - leg[1][1]).abs() < 0.01);
        for f in [0.25, 0.5, 0.75] {
            let x = leg[0][0] + f * (leg[1][0] - leg[0][0]);
            let y = leg[0][1] + f * (leg[1][1] - leg[0][1]);
            assert!(x < 5200.0 || y < 2600.0);
        }
    }
}

#[test]
fn a_device_chain_routes_in_input_order_and_undoes_as_one_edit() {
    let mut s = Session::new();
    let a = run(&mut s, "component", json!({"family":"Motion Detector","at":[1000,1000]}))["id"].clone();
    let b = run(&mut s, "component", json!({"family":"Motion Detector","at":[5000,3000]}))["id"].clone();
    let c = run(&mut s, "component", json!({"family":"Motion Detector","at":[3000,2000]}))["id"].clone();
    let check = |s: &Session| s.model.elements.values().filter(|e| matches!(e, Element::Wire(_))).count();
    assert!(s.execute("wire_devices", &json!({"devices":[a,c,b],"connection_points":[[0,0,0],[0,0,0],[0,0,"bad"]]})).is_err());
    assert_eq!(check(&s), 0, "a failed pair leaves the entire chain untouched");
    let result = run(&mut s, "wire_devices", json!({"devices":[a,c,b],"height":2200}));
    let routes = result["routes"].as_array().unwrap();
    assert_eq!(routes.len(), 2);
    for (route, [from, to]) in routes.iter().zip([[&a, &c], [&c, &b]]) {
        let actual = route["ids"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|id| {
                let Some(Element::Wire(wire)) = s.model.elements.get(id.as_u64().unwrap()) else { panic!("expected a wire") };
                wire.connections.iter().map(|connection| connection.device)
            })
            .collect::<Vec<_>>();
        assert_eq!(actual, [from, to].map(|id| s.model.guid(id.as_u64().unwrap())));
    }
    assert_eq!(s.model.check(), Ok(()));
    run(&mut s, "undo", json!({}));
    assert_eq!(check(&s), 0);
}

#[test]
fn classified_chains_feed_the_reports_for_every_low_voltage_profile() {
    use super::systems::System;
    let mut s = Session::new();
    run(&mut s, "wall", json!({"points":[[0,0],[8000,0],[8000,6000],[0,6000]],"closed":true}));
    let temp = tempfile::tempdir().unwrap();
    for profile in System::ALL {
        let (source_family, device_family) = match super::equipment::families(profile) {
            [source, device, ..] => (*source, *device),
            _ => ("Fire Alarm Panel", "Manual Call Point"),
        };
        for family in [source_family, device_family] {
            if let Some(definition) = super::equipment::definition(s.model.language, family) {
                run(&mut s, "family", definition);
            }
        }
        let source = run(&mut s, "component", json!({"family":source_family,"at":[1200,300]}))["id"].clone();
        let first = run(&mut s, "component", json!({"family":device_family,"at":[3200,300]}))["id"].clone();
        let last = run(&mut s, "component", json!({"family":device_family,"at":[5600,300]}))["id"].clone();
        let before = s.model.clone();
        let route = run(
            &mut s,
            "wire_devices",
            json!({"devices":[source, first, last],"profile":profile,"height":2360,
            "connection_points":[[0,0,1200],[0,0,2300],[0,0,2300]]}),
        );
        let id = &route["line"];
        let line = run(&mut s, "electrical_line_inspect", json!({"id":id}));
        assert_eq!(line["ordered_devices"], json!([source, first, last]));
        assert_eq!(line["profile"], profile.code());
        assert_eq!(line["requires_okl"], profile.requires_okl());
        assert_eq!(line["segments"].as_array().unwrap().len(), route["ids"].as_array().unwrap().len());
        assert_eq!(route["routes"].as_array().unwrap().len(), 2);
        let journal = run(&mut s, "cable_journal", json!({"id":id,"mode":"line"}));
        assert!(journal["rows"][0]["length"].as_f64().unwrap() > 0.0);
        let path = temp.path().join(format!("{}.pdf", profile.code()));
        let diagram = run(&mut s, "electrical_line_diagram", json!({"id":id,"path":path}));
        assert_eq!(diagram["pages"], 1);
        assert!(std::fs::read(path).unwrap().starts_with(b"%PDF"));
        let path = temp.path().join(format!("{}.ods", profile.code()));
        run(&mut s, "spec_export", json!({"path":path}));
        assert!(std::fs::read(path).unwrap().starts_with(b"PK"));
        run(&mut s, "undo", json!({}));
        assert_eq!(s.model.elements.len(), before.elements.len());
    }
}

#[test]
fn moving_main_segment_keeps_the_join_to_the_riser_and_undo_restores_the_route() {
    let mut s = Session::new();
    run(&mut s, "open", json!({"path":concat!(env!("CARGO_MANIFEST_DIR"),"/../../samples/route-field-audit/СПС-до-КНС.bimc")}));
    let before = s.model.clone();
    run(&mut s, "move", json!({"ids":[100023],"by":[0,250]}));
    let axis = |id| s.model.run_geom(s.model.elements.get(id).unwrap()).unwrap();
    assert_eq!(axis(100021).b, axis(100023).a);
    assert_eq!(axis(100023).b, axis(100024).a);
    assert_eq!(axis(100024).b, axis(100025).a);
    run(&mut s, "undo", json!({}));
    assert_eq!(s.model.to_json().unwrap(), before.to_json().unwrap());
    assert!(s.execute("move", &json!({"ids":[100022],"by":[0,250]})).is_err());
}

#[test]
fn tee_reuses_the_box_and_deletes_it_only_with_the_last_branch() {
    let mut s = Session::new();
    let main = run(&mut s, "wire", json!({"system":"sps","points":[[0,0],[4000,0]]}))["ids"][0].clone();
    let a = run(&mut s, "wire", json!({"system":"sps","points":[[1200,-900],[1200,-100]]}))["ids"][0].clone();
    let b = run(&mut s, "wire", json!({"system":"sps","points":[[1200,900],[1200,0]]}))["ids"][0].clone();
    let tee = run(&mut s, "wire_tee", json!({"main":main,"branch":a}));
    let box_id = tee["box"].as_u64().unwrap();
    assert_eq!(run(&mut s, "wire_tee", json!({"main":main,"branch":b}))["box"], box_id);
    run(&mut s, "delete", json!({"ids":[a]}));
    assert!(s.model.elements.get(box_id).is_some());
    run(&mut s, "delete", json!({"ids":[b]}));
    assert!(s.model.elements.get(box_id).is_none());
    run(&mut s, "undo", json!({}));
    assert!(s.model.elements.get(box_id).is_some());
    s.model.check().unwrap();
}

#[test]
fn route_carrier_preview_covers_both_legs_and_leaves_the_neighbour_free() {
    let mut s = Session::new();
    let main = run(&mut s, "wire", json!({"points":[[0,0],[4000,0]]}))["ids"][0].clone();
    let end = run(&mut s, "split", json!({"id":main,"fraction":0.5,"to":[2000,1000]}))["ids"][1].clone();
    let other = run(&mut s, "wire", json!({"points":[[0,100],[2000,1100]]}))["ids"][0].as_u64().unwrap();
    let before = s.model.to_json().unwrap();
    let preview = run(&mut s, "carrier_layout", json!({"route":end,"kind":"tray"}));
    assert_eq!(preview["status"], "ready");
    assert_eq!(preview["corridors"].as_array().unwrap().len(), 2);
    assert_eq!(s.model.to_json().unwrap(), before);
    let applied = run(&mut s, "carrier_layout", json!({"route":end,"kind":"tray","apply":true,"expected":preview}));
    assert_eq!(applied["ids"].as_array().unwrap().len(), 2);
    assert!(s.model.elements.get(other).unwrap().run().unwrap().carrier.is_none());
    run(&mut s, "undo", json!({}));
    assert_eq!(s.model.to_json().unwrap(), before);
}

#[test]
fn only_a_single_known_system_can_form_a_tee() {
    for system in ["ots", "", "sps", "СПС"] {
        let mut s = Session::new();
        let main = run(&mut s, "wire", json!({"system":"sps","points":[[0,0],[4000,0]]}))["ids"][0].clone();
        let branch = run(&mut s, "wire", json!({"system":system,"points":[[1000,1500],[1000,0]]}))["ids"][0].clone();
        let before = s.model.to_json().unwrap();
        let result = s.execute("wire_tee", &json!({"main":main,"branch":branch}));
        assert_eq!(result.is_ok(), matches!(system, "sps" | "СПС"), "{system}");
        if result.is_err() {
            assert_eq!(s.model.to_json().unwrap(), before);
        }
    }
}

#[test]
fn a_drawn_tee_inherits_the_trunk_system_and_refuses_an_incompatible_continuation() {
    let mut s = Session::new();
    let main = run(&mut s, "wire", json!({"points":[[0,0],[4000,0]],"system":"sps"}))["ids"][0].clone();
    let before = s.model.to_json().unwrap();
    for key in ["route", "end_tee"] {
        let result = s.execute("wire", &json!({"points":[[1000,1000],[1000,0]],key:main,"system":"ots"}));
        assert!(result.is_err());
        assert_eq!(s.model.to_json().unwrap(), before);
    }
    let branch = run(&mut s, "wire", json!({"points":[[1000,1000],[1000,0]],"end_tee":main}))["ids"][0].as_u64().unwrap();
    assert_eq!(s.model.elements.get(branch).unwrap().run().unwrap().system, "sps");
    assert!(s.execute("modify", &json!({"id":branch,"system":"ots"})).is_err());
}

#[test]
fn automatic_carriers_group_only_identical_assigned_systems() {
    let mut s = Session::new();
    let mut wires = Vec::new();
    for (i, system) in ["sps", "СПС", "ots", "", ""].into_iter().enumerate() {
        let y = 10 * i;
        wires.push(run(&mut s, "wire", json!({"points":[[0,y],[5000,y]],"system":system}))["ids"][0].as_u64().unwrap());
    }
    let preview = run(&mut s, "carrier_layout", json!({"kind":"tray"}));
    assert_eq!(preview["corridors"].as_array().unwrap().len(), 4);
    run(&mut s, "cable_carrier", json!({"from_wires":{},"type":"Tray 200 x 50"}));
    let carriers: Vec<_> = wires.iter().map(|id| s.model.elements.get(*id).unwrap().run().unwrap().carrier.unwrap()).collect();
    assert_eq!(carriers[0], carriers[1]);
    assert_eq!(carriers.iter().collect::<std::collections::BTreeSet<_>>().len(), 4);
}

#[test]
fn orthogonal_edit_bypasses_column_and_keeps_one_cable_and_undo() {
    use crate::geom::P2;
    let mut s = Session::new();
    run(&mut s, "column", json!({"at":[3000,2000],"type":"Round 300"}));
    let w = run(&mut s, "wire", json!({"points":[[1000,1000],[5000,1000]],"offset":1500,"system":"sps"}))["ids"][0].as_u64().unwrap();
    let before = s.model.clone();
    let path = super::orthogonal::plan(&s.model, &[w], P2(0., 1000.), None, Some(100.)).unwrap();
    assert_eq!(s.model, before);
    assert_eq!(path[&w].len(), 6);
    assert_eq!(path[&w][1].1, 2000.);
    assert_eq!(path[&w][4].1, 2000.);
    assert!((path[&w][4].0 - 3000.).abs() < 300.);
    let ids = run(&mut s, "wire_edit", json!({"ids":[w],"by":[0,1000],"clearance":100,"expected":path}))["ids"].clone();
    let pieces = ids.as_array().unwrap();
    assert_eq!(pieces.len() + 1, path[&w].len());
    for (leg, points) in pieces.iter().zip(path[&w].windows(2)) {
        let r = s.model.run_of(leg.as_u64().unwrap()).unwrap();
        assert_eq!([r.start, r.end], points);
        assert!(r.start.0 == r.end.0 || r.start.1 == r.end.1);
        assert!(crate::geom::dist_to_segment(P2(3000., 2000.), r.start, r.end) >= 250.);
        assert_eq!(r.route, Some(before.guid(w)));
        assert_eq!(r.system, "sps");
    }
    s.model.check().unwrap();
    run(&mut s, "undo", json!({}));
    assert_eq!(s.model, before);
    assert!(s.execute("wire_edit", &json!({"ids":[w],"by":[2000,1000],"clearance":50})).is_err());
    assert_eq!(s.model, before);
}

#[test]
fn orthogonal_group_adjusts_only_connected_neighbours_and_rejects_stale_preview() {
    let mut s = Session::new();
    let ids = run(&mut s, "wire", json!({"points":[[0,0],[3000,0],[3000,3000],[6000,3000]],"offset":1500,"system":"sps"}))["ids"].clone();
    let other = run(&mut s, "wire", json!({"points":[[3000,3000],[3000,5000]],"offset":1500,"system":"ots"}))["ids"][0].as_u64().unwrap();
    let before = s.model.clone();
    let mut p = json!({"ids":[ids[0],ids[1]],"by":[500,500],"expected":{}});
    assert!(s.execute("wire_edit", &p).is_err());
    assert_eq!(s.model, before);
    p.as_object_mut().unwrap().remove("expected");
    let result = run(&mut s, "wire_edit", p);
    let mut last = None;
    for id in result["ids"].as_array().unwrap() {
        let r = s.model.run_of(id.as_u64().unwrap()).unwrap();
        assert!(r.start.0 == r.end.0 || r.start.1 == r.end.1);
        if let Some(pt) = last {
            assert_eq!(r.start, pt)
        }
        last = Some(r.end);
    }
    assert_eq!(last, Some(crate::geom::P2(6000., 3000.)));
    assert_eq!(s.model.run_of(other), before.run_of(other));
    run(&mut s, "undo", json!({}));
    assert_eq!(s.model, before);
}

#[test]
fn orthogonal_wall_detour_respects_height_and_end_grip() {
    use crate::geom::P2;
    let mut s = Session::new();
    run(&mut s, "wall", json!({"points":[[3000,1000],[3000,3000]],"height":2000}));
    for z in [1000, 2600] {
        let id = run(&mut s, "wire", json!({"points":[[0,2000],[5000,2000]],"offset":z}))["ids"][0].as_u64().unwrap();
        let path = super::orthogonal::plan(&s.model, &[id], P2(0., 0.), None, Some(50.)).unwrap();
        assert_eq!(path[&id].len() > 2, z == 1000);
        run(&mut s, "wire_edit", json!({"ids":[id],"by":[0,500],"end":"end"}));
        let r = s.model.run_of(id).unwrap();
        assert_eq!(r.start, P2(0., 2000.));
        assert!(r.end.0 == 0. || r.end.1 == 2000.);
    }
}

#[test]
fn orthogonal_detour_preserves_both_connected_devices_and_line() {
    let mut s = Session::new();
    let a = run(&mut s, "component", json!({"family":"Fire Alarm Panel","at":[500,2000]}))["id"].clone();
    let b = run(&mut s, "component", json!({"family":"Smoke Detector","at":[6000,2000]}))["id"].clone();
    run(&mut s, "column", json!({"at":[3000,2000]}));
    let w = run(&mut s, "wire", json!({"points":[[500,2000],[6000,2000]],"offset":2000,"system":"sps"}))["ids"][0].clone();
    for (end, device) in [(0, &a), (1, &b)] {
        run(&mut s, "wire_connect", json!({"wire":w,"device":device,"end":end,"point":[0,0,0]}));
    }
    let line = run(&mut s, "electrical_line", json!({"source":a,"devices":[b],"segments":[w],"system":"sps"}))["id"].as_u64().unwrap();
    let before = s.model.clone();
    let reply = run(&mut s, "wire_edit", json!({"ids":[w],"by":[0,0],"clearance":50}));
    let ids = reply["ids"].as_array().unwrap();
    let Some(Element::ElectricalLine(l)) = s.model.elements.get(line) else { panic!() };
    assert_eq!(l.segments, ids.iter().map(|v| s.model.guid(v.as_u64().unwrap())).collect::<Vec<_>>());
    let first = s.model.run_of(w.as_u64().unwrap()).unwrap();
    let last = s.model.run_of(ids.last().unwrap().as_u64().unwrap()).unwrap();
    assert_eq!(first.connections[0].device, s.model.guid(a.as_u64().unwrap()));
    assert_eq!(last.connections[0].device, s.model.guid(b.as_u64().unwrap()));
    s.model.check().unwrap();
    run(&mut s, "undo", json!({}));
    assert_eq!(s.model, before);
}

#[test]
fn carrier_edit_keeps_two_routes_and_partial_reverse_span_through_bend() {
    let mut s = Session::new();
    let h =
        run(&mut s, "cable_carrier", json!({"points":[[0,0],[6000,0]],"offset":2400,"type":"Tray 100 x 50"}))["ids"][0].as_u64().unwrap();
    let mut heads = Vec::new();
    for (a, b) in [(0, 6000), (5000, 1000)] {
        let w = run(&mut s, "wire", json!({"in_carrier":h,"entry":a,"exit":b,"system":"sps"}))["ids"][0].as_u64().unwrap();
        heads.push(s.model.guid(w));
    }
    let before = s.model.clone();
    let peak = before.carrier_sections()[&before.guid(h)];
    let result = run(&mut s, "carrier_edit", json!({"ids":[h],"by":[-3000,3000],"end":"end","type":"Tray 50 x 50"}));
    assert_eq!(result["ids"].as_array().unwrap().len(), 2);
    assert_eq!(result["parts"][0]["kind"], "bend");
    for id in result["ids"].as_array().unwrap() {
        let g = s.model.guid(id.as_u64().unwrap());
        assert_eq!(s.model.carrier_sections()[&g], peak);
        for &head in &heads {
            assert_eq!(
                s.model.elements.values().filter(|e| matches!(e,Element::Wire(r) if r.carrier==Some(g) && r.route==Some(head))).count(),
                1
            );
        }
    }
    let reverse = s.model.run_of(s.model.elements.id(heads[1]).unwrap()).unwrap();
    assert!((reverse.start.dist(reverse.end) - 2000.).abs() < 0.01);
    s.model.check().unwrap();
    run(&mut s, "undo", json!({}));
    assert_eq!(s.model, before);
}

#[test]
fn carrier_parts_ignore_crossings_and_follow_tee_and_resize() {
    let mut s = Session::new();
    let mut tray = |p: Value, z: i32| run(&mut s, "cable_carrier", json!({"points":p,"offset":z,"type":"Tray 100 x 50"}))["ids"][0].clone();
    let main = tray(json!([[0, 0], [6000, 0]]), 2400);
    tray(json!([[1000, -500], [1000, 500]]), 2400);
    tray(json!([[2000, 0], [2000, 500]]), 2600);
    tray(json!([[3000, 0], [3000, 1500]]), 2400);
    let next = tray(json!([[6000, 0], [8000, 0]]), 2400);
    let parts = run(&mut s, "carrier_parts", json!({}));
    assert_eq!(parts["parts"].as_array().unwrap().len(), 1);
    assert_eq!(parts["parts"][0]["kind"], "tee");
    run(&mut s, "modify", json!({"id":next,"type":"Tray 50 x 50"}));
    let parts = run(&mut s, "carrier_parts", json!({}));
    assert_eq!(parts["parts"].as_array().unwrap().len(), 2);
    assert!(parts["parts"].as_array().unwrap().iter().any(|p| p["kind"] == "reducer"));
    let before = s.model.clone();
    assert!(s.execute("carrier_edit", &json!({"ids":[main],"by":[0,200],"type":"missing"})).is_err());
    assert_eq!(s.model, before);
    let edit = run(&mut s, "carrier_edit", json!({"ids":[main],"by":[0,200]}));
    assert!(edit["parts"].as_array().unwrap().iter().any(|p| p["kind"] == "tee" && p["at"][1] == 200.0));
    run(&mut s, "undo", json!({}));
    assert_eq!(s.model, before);
}

#[test]
fn carrier_edit_follows_free_tail_and_refuses_overfill_atomically() {
    let mut s = Session::new();
    let h =
        run(&mut s, "cable_carrier", json!({"points":[[0,0],[6000,0]],"type":"Tray 100 x 50","offset":2400}))["ids"][0].as_u64().unwrap();
    let w = run(&mut s, "wire", json!({"in_carrier":h,"type":"Wire 2.5"}))["ids"][0].clone();
    let tail = run(&mut s, "wire", json!({"points":[[6000,0],[6000,3000]],"offset":2400,"route":w}))["ids"][0].as_u64().unwrap();
    run(&mut s, "cable_carrier_check", json!({"configure":true,"mode":"warn","fill_percent":0.4}));
    let before = s.model.clone();
    assert!(s.execute("carrier_edit", &json!({"ids":[h],"by":[0,500],"type":"Tray 50 x 50"})).is_err());
    assert_eq!(s.model, before);
    let result = run(&mut s, "carrier_edit", json!({"ids":[h],"by":[0,500]}));
    assert!(result["fill"][0]["capacity_used_percent"].as_f64().unwrap() > 60.);
    assert_eq!(s.model.run_of(tail).unwrap().start, crate::geom::P2(6000., 500.));
    run(&mut s, "undo", json!({}));
    assert_eq!(s.model, before);
}

#[test]
fn carrier_hardware_is_shared_by_scene_and_spec_and_follows_undo() {
    let mut s = Session::new();
    let tray = run(&mut s, "cable_carrier", json!({"points":[[0,0],[6000,0],[6000,3000]],"offset":2400,"type":"Tray 100 x 50"}));
    let h = tray["ids"][0].as_u64().unwrap();
    run(&mut s, "cable_carrier", json!({"points":[[3000,0],[3000,2000]],"offset":2400,"type":"Tray 50 x 50"}));
    let before = s.model.clone();
    let report = run(&mut s, "carrier_parts", json!({}));
    let rows = report["accessories"].as_array().unwrap();
    for kind in ["bend", "tee", "reducer"] {
        assert_eq!(rows.iter().filter(|v| v["kind"] == kind).map(|v| v["quantity"].as_u64().unwrap()).sum::<u64>(), 1);
    }
    let spec = run(&mut s, "electrical_specification", json!({}));
    for row in rows {
        assert!(spec["items"].as_array().unwrap().iter().any(|i| i["name"] == row["name"] && i["quantity"] == row["quantity"]));
    }
    let count = |m: &crate::model::Model| crate::view3d::solids(m).iter().filter(|v| v.owner() == h).flat_map(|v| v.triangles()).count();
    let old = count(&s.model);
    assert!(old > 100);
    assert!(s.execute("modify", &json!({"id":h,"supports":{"pitch":0,"drop":300}})).is_err());
    assert_eq!(s.model, before);
    run(&mut s, "modify", json!({"id":h,"supports":{"pitch":700,"drop":450}}));
    assert!(count(&s.model) > old);
    run(&mut s, "undo", json!({}));
    assert_eq!(s.model, before);
    assert_eq!(report, run(&mut s, "carrier_parts", json!({})));
}

#[test]
fn carrier_hardware_uses_matching_bend_product_in_specification() {
    let mut s = Session::new();
    let ids = run(&mut s, "cable_carrier", json!({"points":[[0,0],[2000,0],[2000,2000],[4000,2000]],"type":"Tray 100 x 50"}))["ids"]
        .as_array()
        .unwrap()
        .clone();
    for name in ["Артикул угла 90", "Изготовитель угла 90"] {
        run(&mut s, "parameter", json!({"name":name,"kind":"text","categories":["cablecarrier"]}));
    }
    let product = json!({"Артикул угла 90":"36002K","Изготовитель угла 90":"DKC"});
    run(&mut s, "modify", json!({"ids":&ids[..2],"params":product}));
    let spec = run(&mut s, "electrical_specification", json!({}));
    let bends: Vec<_> = spec["items"].as_array().unwrap().iter().filter(|row| row["kind"] == "bend").collect();
    assert_eq!(bends.len(), 2);
    assert!(bends.iter().any(|row| row["article"] == "36002K" && row["manufacturer"] == "DKC" && row["quantity"] == 1));
    assert!(bends.iter().any(|row| row["article"].is_null() && row["quantity"] == 1));
}

#[test]
fn carrier_hardware_vertical_and_round_are_finite_and_counted_once() {
    let mut s = Session::new();
    let id = run(&mut s, "cable_carrier", json!({"points":[[0,0],[0,0]],"offset":100,"end_offset":3100,"type":"Steel 25"}))["ids"][0]
        .as_u64()
        .unwrap();
    let tris: Vec<_> = crate::view3d::solids(&s.model).into_iter().filter(|v| v.owner() == id).flat_map(|v| v.triangles()).collect();
    assert!(tris.iter().flatten().flatten().all(|x| x.is_finite()));
    let rows = run(&mut s, "carrier_parts", json!({}));
    assert!(rows["accessories"].as_array().unwrap().iter().any(|v| v["kind"] == "clamp" && v["quantity"] == 3));
}

#[test]
fn carrier_clashes_locate_support_without_moving_project_and_recheck_after_undo() {
    let mut s = Session::new();
    let id = run(&mut s, "cable_carrier", json!({"points":[[0,0],[4000,0]],"offset":2400,"type":"Tray 100 x 50"}))["ids"][0].clone();
    run(&mut s, "wall", json!({"points":[[160,-1000],[160,1000]],"base_offset":2550,"height":500}));
    let before = s.model.clone();
    let report = run(&mut s, "carrier_clashes", json!({"ids":[id]}));
    assert_eq!(report["hits"][0]["kind"], "support");
    assert_eq!(s.model, before);
    run(&mut s, "modify", json!({"id":id,"supports":{"pitch":1500,"drop":100}}));
    assert_eq!(run(&mut s, "carrier_clashes", json!({}))["hits"], json!([]));
    run(&mut s, "undo", json!({}));
    assert_eq!(report, run(&mut s, "carrier_clashes", json!({})));
}

#[test]
fn carrier_clashes_find_bend_and_ignore_overhead_and_passing_wires() {
    let mut s = Session::new();
    let ids =
        run(&mut s, "cable_carrier", json!({"points":[[0,0],[4000,0],[4000,2000]],"offset":1800,"type":"Tray 100 x 50"}))["ids"].clone();
    run(&mut s, "wire", json!({"in_carrier":ids[0]}));
    run(&mut s, "wall", json!({"points":[[2000,-1000],[2000,1000]],"height":1200}));
    assert_eq!(run(&mut s, "carrier_clashes", json!({}))["hits"], json!([]));
    let col = run(&mut s, "column", json!({"at":[3970,30],"type":"Round 300"}))["id"].clone();
    let report = run(&mut s, "carrier_clashes", json!({"ids":[ids[1]]}));
    assert!(report["hits"].as_array().unwrap().iter().any(|h| h["kind"] == "bend" && h["obstacle"] == col));
    assert!(s.execute("carrier_clashes", &json!({"ids":[col]})).is_err());
}

#[test]
fn carrier_hardware_round_conduit_suspension_is_explicit_and_resettable() {
    let mut s = Session::new();
    let id = run(&mut s, "cable_carrier", json!({"points":[[0,0],[3000,0]],"offset":2400,"type":"PVC 25"}))["ids"][0].clone();
    for cfg in [json!(null), json!({"pitch":1500,"drop":300}), json!(null)] {
        if !cfg.is_null() || s.model.run_of(id.as_u64().unwrap()).unwrap().supports.is_some() {
            run(&mut s, "modify", json!({"id":id,"supports":cfg}));
        }
        let report = run(&mut s, "carrier_parts", json!({}));
        assert_eq!(report["accessories"].as_array().unwrap().is_empty(), cfg.is_null());
        assert_eq!(crate::view3d::solids(&s.model).iter().filter(|v| v.owner() == id.as_u64().unwrap()).count() == 1, cfg.is_null());
    }
}

#[test]
fn smart_carrier_mount_follows_slab_wall_and_missing_bases() {
    let mut s = Session::new();
    let id = run(&mut s, "cable_carrier", json!({"points":[[0,0],[3000,0]],"offset":2400,"type":"Tray 100 x 50"}))["ids"][0].clone();
    run(&mut s, "modify", json!({"id":id,"supports":{"mode":"auto","pitch":1500,"drop":300}}));
    let report = run(&mut s, "carrier_parts", json!({}));
    assert_eq!(report["unsupported"].as_array().unwrap().len(), 3);
    assert!(report["accessories"].as_array().unwrap().is_empty());
    run(&mut s, "wall", json!({"points":[[-500,500],[4000,500]]}));
    let wall = run(&mut s, "carrier_parts", json!({}));
    let qty = |v: &serde_json::Value, k: &str| {
        v["accessories"].as_array().unwrap().iter().filter(|r| r["kind"] == k).map(|r| r["quantity"].as_u64().unwrap()).sum::<u64>()
    };
    assert_eq!(qty(&wall, "console"), 3);
    assert_eq!(qty(&wall, "anchor"), 6);
    assert_eq!(run(&mut s, "carrier_clashes", json!({}))["hits"], json!([]));
    let slab = run(&mut s, "floor", json!({"boundary":[[-500,-500],[4000,-500],[4000,1000],[-500,1000]],"offset":3200}))["id"].clone();
    let first = run(&mut s, "carrier_parts", json!({}));
    assert_eq!(qty(&first, "rod"), 6);
    assert_eq!(qty(&first, "console"), 0);
    assert_eq!(run(&mut s, "carrier_clashes", json!({}))["hits"], json!([]));
    run(&mut s, "modify", json!({"id":slab,"offset":3400}));
    let second = run(&mut s, "carrier_parts", json!({}));
    assert_ne!(first["accessories"], second["accessories"]);
    run(&mut s, "modify", json!({"id":id,"supports":{"mode":"wall","pitch":1500,"drop":300}}));
    assert_eq!(wall, run(&mut s, "carrier_parts", json!({})));
    run(&mut s, "undo", json!({}));
    assert_eq!(second, run(&mut s, "carrier_parts", json!({})));
}

#[test]
fn smart_carrier_bypass_preserves_endpoints_and_cable() {
    let mut s = Session::new();
    let h =
        run(&mut s, "cable_carrier", json!({"points":[[0,0],[6000,0]],"offset":1800,"type":"Tray 100 x 50"}))["ids"][0].as_u64().unwrap();
    run(&mut s, "wire", json!({"in_carrier":h,"system":"sps"}));
    let w = run(&mut s, "wire", json!({"in_carrier":h,"system":"sps","entry":5400,"exit":600}))["ids"][0].as_u64().unwrap();
    let head = s.model.guid(w);
    run(&mut s, "column", json!({"at":[3000,0],"type":"Round 300"}));
    let before = s.model.clone();
    let reply = run(&mut s, "carrier_edit", json!({"ids":[h],"by":[0,0],"clearance":150,"bypass":true}));
    let ids = reply["ids"].as_array().unwrap();
    assert!(ids.len() >= 3);
    assert_eq!(s.model.run_of(h).unwrap().start, before.run_of(h).unwrap().start);
    assert_eq!(s.model.run_of(ids.last().unwrap().as_u64().unwrap()).unwrap().end, before.run_of(h).unwrap().end);
    assert!(reply["fill"].as_array().unwrap().iter().all(|r| r["peak_mm2"].as_f64().unwrap() > 0.));
    assert_eq!(run(&mut s, "carrier_clashes", json!({}))["hits"], json!([]));
    for end in [5400., 600.] {
        assert!(s.model.elements.values().any(
            |e| matches!(e,Element::Wire(w) if w.route==Some(head) && [w.start,w.end].iter().any(|p|p.dist(crate::geom::P2(end,0.))<0.01))
        ));
    }
    run(&mut s, "undo", json!({}));
    assert_eq!(s.model, before);
}

#[test]
fn smart_carrier_rod_caps_follow_inclined_soffit() {
    let mut s = Session::new();
    let h = run(&mut s, "cable_carrier", json!({"points":[[0,0],[3000,0]],"offset":2400,"type":"Tray 200 x 50"}))["ids"][0].clone();
    run(
        &mut s,
        "floor",
        json!({"boundary":[[-500,-1800],[6500,-1800],[6500,1000],[-500,1000]],"offset":3400,"slope":4,"arrow":[[0,-1800],[0,1000]]}),
    );
    run(&mut s, "modify", json!({"id":h,"supports":{"mode":"auto","pitch":1500,"drop":300}}));
    let report = run(&mut s, "carrier_parts", json!({}));
    assert_eq!(report["accessories"].as_array().unwrap().iter().filter(|r| r["kind"] == "rod").count(), 2);
    assert_eq!(run(&mut s, "carrier_clashes", json!({}))["hits"], json!([]));
}

#[test]
fn vertical_bypass_moves_loaded_carrier_and_restores_once() {
    for (direction, base, height) in [("up", 0, 2000), ("down", 1600, 1500), ("auto", 0, 2000)] {
        let mut s = Session::new();
        let h = run(&mut s, "cable_carrier", json!({"points":[[0,0],[6000,0]],"offset":1800,"type":"Tray 100 x 50"}))["ids"][0]
            .as_u64()
            .unwrap();
        run(&mut s, "wire", json!({"in_carrier":h,"system":"sps"}));
        run(&mut s, "wire", json!({"in_carrier":h,"entry":5400,"exit":600,"system":"sps"}));
        run(&mut s, "wall", json!({"points":[[3000,-1500],[3000,1500]],"height":height,"base_offset":base}));
        let before = s.model.clone();
        let reply = run(&mut s, "carrier_vertical", json!({"ids":[h],"direction":direction,"clearance":150}));
        assert_eq!(reply["ids"].as_array().unwrap().len(), 5);
        assert_eq!(reply["parts"].as_array().unwrap().len(), 4);
        assert_eq!(reply["dz"].as_f64().unwrap() > 0., direction != "down");
        assert_eq!(reply["fill"].as_array().unwrap().len(), 5);
        assert!(reply["fill"].as_array().unwrap().iter().all(|r| r["peak_mm2"].as_f64().unwrap() > 20.));
        assert_eq!(run(&mut s, "carrier_clashes", json!({}))["hits"], json!([]));
        run(&mut s, "undo", json!({}));
        assert_eq!(s.model, before);
    }
}

#[test]
fn support_catalogue_checks_missing_mass_partial_cables_capacity_and_export() {
    let mut s = Session::new();
    let h =
        run(&mut s, "cable_carrier", json!({"points":[[0,0],[3000,0]],"offset":1800,"type":"Tray 100 x 50"}))["ids"][0].as_u64().unwrap();
    let w = run(&mut s, "wire", json!({"in_carrier":h,"entry":2000,"exit":1000,"system":"sps"}))["ids"][0].as_u64().unwrap();
    run(&mut s, "wall", json!({"points":[[-500,220],[4000,220]]}));
    run(&mut s, "modify", json!({"id":h,"supports":{"mode":"wall","pitch":1500,"drop":300}}));
    assert_eq!(run(&mut s, "carrier_parts", json!({}))["loads"][0]["status"], "missing_mass");
    run(&mut s, "carrier_catalogue", json!({"masses":[{"id":h,"kg_m":2.},{"id":w,"kg_m":1.}]}));
    let report = run(&mut s, "carrier_parts", json!({}));
    let loads = report["loads"].as_array().unwrap();
    assert_eq!(loads.len(), 3);
    assert!((loads.iter().map(|r| r["mass_kg"].as_f64().unwrap()).sum::<f64>() - 7.).abs() < 0.001);
    assert_eq!(loads[1]["article"], "BBL3020");
    assert!(
        run(&mut s, "electrical_specification", json!({}))["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["article"] == "BBL3020" && v["quantity"] == 3)
    );
    run(&mut s, "carrier_catalogue", json!({"masses":[{"id":w,"kg_m":500.}]}));
    assert_eq!(run(&mut s, "carrier_parts", json!({}))["loads"][1]["status"], "overload");
    run(&mut s, "undo", json!({}));
    assert_eq!(run(&mut s, "carrier_parts", json!({})), report);
}

#[test]
fn vertical_bypass_rejects_blocked_route_without_leaving_split_segments() {
    let mut s = Session::new();
    let h = run(&mut s, "cable_carrier", json!({"points":[[0,0],[6000,0]],"offset":1800,"type":"Tray 100 x 50"}))["ids"][0].clone();
    run(&mut s, "wire", json!({"in_carrier":h}));
    run(&mut s, "wall", json!({"points":[[3000,-1500],[3000,1500]],"height":2000}));
    run(&mut s, "floor", json!({"boundary":[[0,-500],[6000,-500],[6000,500],[0,500]],"offset":2300}));
    let before = s.model.clone();
    assert!(s.execute("carrier_vertical", &json!({"ids":[h],"direction":"up","clearance":150})).is_err());
    assert_eq!(before, s.model);
}

#[test]
fn support_catalogue_uses_project_ratings_only_and_rejects_duplicates() {
    let mut s = Session::new();
    let h = run(&mut s, "cable_carrier", json!({"points":[[0,0],[3000,0]],"offset":1800,"type":"Tray 100 x 50"}))["ids"][0].clone();
    let part = json!({"kind":"rail","manufacturer":"Example","article":"T-200","length_mm":200,"capacity_kn":0.5});
    let before = s.model.clone();
    assert!(s.execute("carrier_catalogue", &json!({"products":[part,part]})).is_err());
    assert_eq!(before, s.model);
    run(&mut s, "carrier_catalogue", json!({"products":[part],"masses":[{"id":h,"kg_m":2}]}));
    let report = run(&mut s, "carrier_parts", json!({}));
    assert!(report["loads"].as_array().unwrap().iter().all(|r| r["article"] == "T-200"));
    let (loaded, omitted) = crate::model::Model::read(&s.model.to_json().unwrap()).unwrap();
    assert!(omitted.is_empty());
    assert_eq!(loaded.support_products, s.model.support_products);
    run(&mut s, "carrier_catalogue", json!({"masses":[{"id":h,"kg_m":null}]}));
    assert_eq!(run(&mut s, "carrier_parts", json!({}))["loads"][0]["status"], "missing_mass");
}

#[test]
fn port_route_uses_only_the_projected_tray_span_and_undo_restores_both_ports() {
    let mut s = Session::new();
    let a = run(&mut s, "component", json!({"family":"Fire Alarm Panel","at":[5000,1000]}))["id"].clone();
    let b = run(&mut s, "component", json!({"family":"Smoke Detector","at":[1000,3200]}))["id"].clone();
    let p = run(&mut s, "electrical_terminal", json!({"device":a,"name":"A","system":"sps"}))["id"].clone();
    let q = run(&mut s, "electrical_terminal", json!({"device":b,"name":"B","system":"sps"}))["id"].clone();
    let tray =
        run(&mut s, "cable_carrier", json!({"points":[[0,2000],[6500,2000]],"offset":2400,"type":"Tray 100 x 50"}))["ids"][0].clone();
    let bad = run(&mut s, "cable_carrier", json!({"points":[[0,2100],[6500,2100]],"offset":2400,"system":"sot"}))["ids"][0].clone();
    let args = json!({"from":a,"to":b,"from_terminal":p,"to_terminal":q,"via_carrier":tray,"dynamic":true});
    let before = s.model.clone();
    let mut wrong = args.clone();
    wrong["via_carrier"] = bad;
    assert!(s.execute("wire_devices", &wrong).is_err());
    assert_eq!(before, s.model);
    let result = run(&mut s, "wire_devices", args.clone());
    let wires: Vec<_> = result["ids"].as_array().unwrap().iter().map(|id| s.model.run_of(id.as_u64().unwrap()).unwrap()).collect();
    assert!(wires.iter().all(|w| w.system == "sps"));
    let carried: Vec<_> = wires.iter().filter(|w| w.carrier.is_some()).collect();
    assert_eq!(carried.len(), 1);
    assert_eq!(carried[0].carrier, Some(s.model.guid(tray.as_u64().unwrap())));
    assert_eq!(carried[0].start.0, 5000.);
    assert_eq!(carried[0].end.0, 1000.);
    assert_eq!(
        wires.iter().flat_map(|w| &w.connections).map(|c| c.terminal).collect::<Vec<_>>(),
        [p, q].map(|v| Some(s.model.guid(v.as_u64().unwrap())))
    );
    assert!(s.execute("wire_devices", &args).is_err());
    run(&mut s, "undo", json!({}));
    assert_eq!(before, s.model);
}

fn tray_span(s: &mut Session, a: [i32; 3], b: [i32; 3]) -> u64 {
    run(s, "cable_carrier", json!({"type":"Tray 100 x 50","points":[[a[0],a[1]],[b[0],b[1]]],"offset":a[2],"end_offset":b[2]}))["ids"][0]
        .as_u64()
        .unwrap()
}
fn network_pair(s: &mut Session, a: [i32; 2], b: [i32; 2]) -> Value {
    let mut device = |at| run(s, "component", json!({"family":"Motion Detector","at":at}))["id"].clone();
    json!({"from":device(a),"to":device(b),"from_point":[0,0,2400],"to_point":[0,0,3000],"via_carrier":"auto","type":"Wire 2.5"})
}

#[test]
fn network_routes_through_tee_riser_and_bend_both_ways() {
    let mut s = Session::new();
    let p = network_pair(&mut s, [500, -200], [5500, 3300]);
    let main = tray_span(&mut s, [0, 0, 2400], [6000, 0, 2400]);
    let branch = tray_span(&mut s, [2500, 0, 2400], [2500, 3000, 2400]);
    let lift = tray_span(&mut s, [2500, 3000, 3000], [2500, 3000, 2400]);
    let last = tray_span(&mut s, [2500, 3000, 3000], [6000, 3000, 3000]);
    let before = s.model.clone();
    let result = run(&mut s, "wire_devices", p.clone());
    assert_eq!(result["carriers"], json!([main, branch, lift, last]));
    let ids = result["ids"].as_array().unwrap();
    assert_eq!(ids.len(), 6);
    for (i, host) in [None, Some(main), Some(branch), Some(lift), Some(last), None].into_iter().enumerate() {
        let w = s.model.run_of(ids[i].as_u64().unwrap()).unwrap();
        assert_eq!(w.carrier, host.map(|id| s.model.guid(id)));
        assert_eq!(w.route, Some(s.model.guid(ids[0].as_u64().unwrap())));
    }
    s.model.check().unwrap();
    run(&mut s, "undo", json!({}));
    assert_eq!(before, s.model);
    let reverse = run(
        &mut s,
        "wire_devices",
        json!({"from":p["to"],"to":p["from"],"from_point":p["to_point"],"to_point":p["from_point"],"via_carrier":"auto"}),
    );
    assert_eq!(reverse["carriers"], json!([last, lift, branch, main]));
}

#[test]
fn network_does_not_transfer_at_a_crossing_a_gap_or_a_disabled_join() {
    for (y, z, join) in [(-1000, 2400, true), (0, 2500, true), (0, 2400, false)] {
        let mut s = Session::new();
        let p = network_pair(&mut s, [500, -200], [3150, 2800]);
        tray_span(&mut s, [0, 0, 2400], [6000, 0, 2400]);
        let side = tray_span(&mut s, [3000, y, z], [3000, 3000, z]);
        if !join {
            run(&mut s, "modify", json!({"id":side,"join":false}));
        }
        let r = run(&mut s, "wire_devices", p);
        assert_eq!(r["carriers"].as_array().unwrap().len(), 1);
    }
}

#[test]
fn network_chooses_shorter_parallel_path_and_retries_after_overfill() {
    let mut s = Session::new();
    let p = network_pair(&mut s, [0, -200], [6000, 200]);
    let short = tray_span(&mut s, [0, 0, 2400], [6000, 0, 2400]);
    let a = tray_span(&mut s, [0, 0, 2400], [0, 1000, 2400]);
    let b = tray_span(&mut s, [0, 1000, 2400], [6000, 1000, 2400]);
    let c = tray_span(&mut s, [6000, 1000, 2400], [6000, 0, 2400]);
    let r = run(&mut s, "wire_devices", p.clone());
    assert_eq!(r["carriers"], json!([short, c]));
    run(&mut s, "undo", json!({}));
    run(&mut s, "wire", json!({"in_carrier":short,"type":"Wire 2.5"}));
    run(&mut s, "cable_carrier_check", json!({"configure":true,"mode":"warn","fill_percent":0.4}));
    let before = s.model.clone();
    let r = run(&mut s, "wire_devices", p);
    assert_eq!(r["carriers"], json!([a, b, c]));
    run(&mut s, "undo", json!({}));
    assert_eq!(before, s.model);
}

#[test]
fn no_alternate_tray_reports_the_rejected_span_and_leaves_no_trial_wires() {
    let mut s = Session::new();
    let p = network_pair(&mut s, [1000, -200], [5500, 200]);
    let short = tray_span(&mut s, [0, 0, 2400], [6000, 0, 2400]);
    run(&mut s, "wire", json!({"in_carrier":short,"type":"Wire 2.5"}));
    run(&mut s, "cable_carrier_check", json!({"configure":true,"mode":"warn","fill_percent":0.4}));
    let before = s.model.clone();
    let err = s.execute("wire_devices", &p).unwrap_err();
    assert!(err.contains(&format!("#{short}")) && err.contains("available section"), "{err}");
    assert_eq!(before, s.model);
}

#[test]
fn minimum_leads_and_minimum_length_select_different_carriers() {
    let mut s = Session::new();
    let mut p = network_pair(&mut s, [0, -200], [6000, -200]);
    let a = tray_span(&mut s, [0, 0, 2400], [0, 2500, 2400]);
    let b = tray_span(&mut s, [0, 2500, 2400], [6000, 2500, 2400]);
    let c = tray_span(&mut s, [6000, 2500, 2400], [6000, 0, 2400]);
    let direct = tray_span(&mut s, [300, 500, 2400], [5700, 500, 2400]);
    let before = s.model.clone();
    assert_eq!(run(&mut s, "wire_devices", p.clone())["carriers"], json!([a, b, c]));
    run(&mut s, "undo", json!({}));
    p["via_carrier"] = json!("shortest");
    let preview = super::preview_device_wire(&s.model, &p).unwrap();
    assert_eq!(before, s.model);
    let placed = run(&mut s, "wire_devices", p);
    assert_eq!(placed["carriers"], json!([direct]));
    assert_eq!(placed["points"], json!(preview));
}

#[test]
fn named_ports_keep_the_same_side_of_a_wall_when_picked_in_reverse() {
    let mut s = Session::new();
    run(&mut s, "wall", json!({"points":[[0,-1000],[0,7000]]}));
    let mut device = |at: [i32; 2]| {
        let d = run(&mut s, "component", json!({"family":"Motion Detector","at":at}))["id"].clone();
        let port = run(&mut s, "electrical_terminal", json!({"device":d,"name":"DC","system":"dc"}))["id"].clone();
        (d, port)
    };
    let (a, p) = device([0, 5000]);
    let (b, q) = device([2000, 0]);
    let direct = json!({"from":a,"to":b,"from_terminal":p,"to_terminal":q,"dynamic":true});
    let reverse = json!({"from":b,"to":a,"from_terminal":q,"to_terminal":p,"dynamic":true});
    let forward = run(&mut s, "wire_devices", direct);
    run(&mut s, "undo", json!({}));
    let back = run(&mut s, "wire_devices", reverse);
    let mut reversed = back["points"].as_array().unwrap().clone();
    reversed.reverse();
    assert_eq!(forward["points"], json!(reversed));
    let first = s.model.run_of(back["ids"][0].as_u64().unwrap()).unwrap();
    assert_eq!(first.connections[0].terminal, Some(s.model.guid(q.as_u64().unwrap())));
}

#[test]
fn automatic_cable_detours_at_its_height_and_keeps_preview_atomic() {
    let mut s = Session::new();
    let mut p = network_pair(&mut s, [0, 0], [6000, 0]);
    p.as_object_mut().unwrap().remove("via_carrier");
    p["avoid_obstacles"] = json!(true);
    run(&mut s, "column", json!({"at":[3000,0],"type":"Round 300"}));
    let before = s.model.clone();
    let preview = super::preview_device_wire(&s.model, &p).unwrap();
    assert_eq!(before, s.model);
    let r = run(&mut s, "wire_devices", p);
    assert_eq!(r["points"], json!(preview));
    assert!(preview.iter().any(|v| v[1].abs() > 150.));
    let ids: Vec<u64> = serde_json::from_value(r["ids"].clone()).unwrap();
    assert!(crate::low_voltage::carrier_clashes::check_runs(&s.model, &ids).unwrap().is_empty());
    run(&mut s, "undo", json!({}));
    assert_eq!(before, s.model);
}

#[test]
fn automatic_carrier_retries_blocked_span_and_respects_passage_systems() {
    let mut s = Session::new();
    let mut p = network_pair(&mut s, [500, -200], [5500, -200]);
    p["system"] = json!("sps");
    let wall = run(&mut s, "wall", json!({"points":[[3000,-1000],[3000,1000]],"height":3200}))["ids"][0].clone();
    let direct = tray_span(&mut s, [0, 0, 2400], [6000, 0, 2400]);
    let spare = tray_span(&mut s, [0, 1800, 2400], [6000, 1800, 2400]);
    let attempt = run(&mut s, "wire_devices", p.clone());
    assert_eq!(attempt["carriers"], json!([spare]));
    assert_eq!(attempt["skipped"][0]["id"], direct);
    run(&mut s, "undo", json!({}));
    run(&mut s, "wire", json!({"system":"sps","in_carrier":direct}));
    let opening = run(&mut s, "passage", json!({"host":wall,"route":direct,"width":450,"height":300,"allowed":["sps"]}));
    let before = s.model.clone();
    let placed = run(&mut s, "wire_devices", p.clone());
    assert_eq!(placed["carriers"], json!([direct]));
    assert_eq!(placed["passages"], json!([opening["mark"]]));
    assert_eq!(s.model.passages[0].routes.len(), 1);
    run(&mut s, "undo", json!({}));
    assert_eq!(before, s.model);
    p["system"] = json!("soue_light");
    assert_eq!(run(&mut s, "wire_devices", p)["carriers"], json!([spare]));
}

#[test]
fn automatic_free_cable_reuses_offset_opening_and_undo_releases_it() {
    let mut s = Session::new();
    let mut p = network_pair(&mut s, [0, 0], [6000, 0]);
    p.as_object_mut().unwrap().remove("via_carrier");
    p["avoid_obstacles"] = json!(true);
    p["system"] = json!("sps");
    let wall = run(&mut s, "wall", json!({"points":[[3000,-3000],[3000,3000]],"height":3200}))["ids"][0].clone();
    let w = run(&mut s, "wire", json!({"points":[[1000,600],[5000,600]],"system":"sps","offset":2400}))["ids"][0].clone();
    let opening = run(&mut s, "passage", json!({"host":wall,"route":w,"width":450,"height":300,"allowed":["sps"]}));
    let before = s.model.clone();
    let placed = run(&mut s, "wire_devices", p.clone());
    assert_eq!(placed["passages"], json!([opening["mark"]]));
    assert_eq!(s.model.passages[0].routes.len(), 2);
    assert!(s.model.passages[0].issue(&s.model).is_none());
    run(&mut s, "undo", json!({}));
    assert_eq!(before, s.model);
    p["system"] = json!("sot");
    let other = run(&mut s, "wire_devices", p);
    assert_eq!(other["passages"], json!([]));
    assert!(other["points"].as_array().unwrap().iter().any(|q| q[1].as_f64().unwrap().abs() > 3000.));
    run(&mut s, "undo", json!({}));
    let mut aligned = network_pair(&mut s, [100, 600], [5900, 600]);
    aligned.as_object_mut().unwrap().remove("via_carrier");
    aligned["avoid_obstacles"] = json!(true);
    aligned["system"] = json!("sps");
    let shared = run(&mut s, "wire_devices", aligned);
    assert_eq!(shared["passages"], json!([opening["mark"]]));
    assert!(s.model.passages[0].issue(&s.model).is_none());
}

#[test]
fn automatic_routing_never_cuts_a_closed_room_and_rolls_back() {
    let mut s = Session::new();
    let mut p = network_pair(&mut s, [0, 0], [6000, 0]);
    run(&mut s, "wall", json!({"points":[[-2000,-2000],[2000,-2000],[2000,2000],[-2000,2000]],"closed":true,"height":3400}));
    let tray = tray_span(&mut s, [-1000, 300, 2400], [7000, 300, 2400]);
    let before = s.model.clone();
    let err = s.execute("wire_devices", &p).unwrap_err();
    assert!(err.contains(&format!("#{tray}")) && err.contains("проходк"), "{err}");
    p.as_object_mut().unwrap().remove("via_carrier");
    p["avoid_obstacles"] = json!(true);
    assert!(s.execute("wire_devices", &p).is_err());
    assert_eq!(s.model, before);
}

#[test]
fn auto_keeps_voice_separate_even_in_an_unassigned_tray() {
    let mut s = Session::new();
    let mut p = network_pair(&mut s, [0, 0], [6000, 0]);
    let voice = tray_span(&mut s, [0, 200, 2400], [6000, 200, 2400]);
    let other = tray_span(&mut s, [0, 1500, 2400], [6000, 1500, 2400]);
    run(&mut s, "wire", json!({"in_carrier":voice,"system":"soue_voice"}));
    p["system"] = json!("sps");
    assert_eq!(run(&mut s, "wire_devices", p.clone())["carriers"], json!([other]));
    run(&mut s, "undo", json!({}));
    p["system"] = json!("soue_voice");
    assert_eq!(run(&mut s, "wire_devices", p)["carriers"], json!([voice]));
}

#[test]
fn passage_requests_preview_multiple_walls_assign_album_and_undo() {
    let mut s = Session::new();
    let mut p = network_pair(&mut s, [0, 0], [6000, 0]);
    p.as_object_mut().unwrap().remove("via_carrier");
    p["request_passages"] = json!(true);
    for x in [2000, 4000] {
        run(&mut s, "wall", json!({"points":[[x,-3000],[x,3000]],"height":3200}));
    }
    let before = s.model.clone();
    let preview = super::preview_device_wire(&s.model, &p).unwrap();
    assert_eq!(before, s.model);
    for album in ["АР", "КР"] {
        if album != "АР" {
            p["passage_album"] = json!(album);
        }
        let result = run(&mut s, "wire_devices", p.clone());
        assert_eq!(result["points"], json!(preview));
        assert_eq!(result["passage_requests"], json!(["ПР-01", "ПР-02"]));
        assert_eq!(result["passages"], json!([]));
        assert_eq!(s.model.passages.len(), 2);
        for row in &s.model.passages {
            assert_eq!(row.status, "requested");
            assert_eq!(row.album, album);
            assert_eq!(row.installer, "ИОС5");
            assert!(row.opening.is_none() && row.issue(&s.model).is_none());
            assert!(s.model.hosted_voids(s.model.elements.id(row.host).unwrap()).is_empty());
        }
        s.model.check().unwrap();
        run(&mut s, "undo", json!({}));
        assert_eq!(s.model, before);
    }
    p["passage_album"] = json!(" ");
    assert!(s.execute("wire_devices", &p).is_err());
    assert_eq!(before, s.model);
}

#[test]
fn shared_tray_keeps_one_pending_request_and_never_overrides_a_prohibition() {
    let mut s = Session::new();
    let mut p = network_pair(&mut s, [0, 0], [6000, 0]);
    p["system"] = json!("sps");
    p["request_passages"] = json!(true);
    let wall = run(&mut s, "wall", json!({"points":[[3000,-2500],[3000,2500]],"height":3200}))["ids"][0].clone();
    let tray = tray_span(&mut s, [-1000, 400, 2400], [7000, 400, 2400]);
    let before = s.model.clone();
    let r = run(&mut s, "wire_devices", p.clone());
    assert_eq!(r["passage_requests"], json!(["ПР-01"]));
    assert_eq!(s.model.passages[0].routes, vec![s.model.guid(tray)]);
    let mut second = network_pair(&mut s, [100, -300], [5900, -300]);
    second["system"] = json!("sps");
    second["request_passages"] = json!(true);
    second["passage_album"] = json!("КР");
    let again = run(&mut s, "wire_devices", second);
    assert_eq!(again["passage_requests"], json!(["ПР-01"]));
    assert_eq!(s.model.passages.len(), 1);
    assert_eq!(s.model.passages[0].album, "АР");
    // Two placements and the two devices of the second pair.
    for _ in 0..4 {
        run(&mut s, "undo", json!({}));
    }
    assert_eq!(before, s.model);
    run(&mut s, "passage", json!({"host":wall,"route":tray,"action":"block"}));
    let blocked = s.model.clone();
    assert!(s.execute("wire_devices", &p).unwrap_err().contains("Запрещено"));
    assert_eq!(s.model, blocked);
}
