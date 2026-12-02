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
