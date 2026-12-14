use crate::engine::Session;
use crate::model::Element;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.execute(command, &params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

#[test]
fn routes_from_the_source_and_branch_root_at_a_level_relative_height() {
    let mut s = Session::new();
    let level = run(&mut s, "level", json!({"name":"Upper","elevation":3200}))["id"].clone();
    let mut device = |x, y| {
        run(
            &mut s,
            "component",
            json!({"family":"Fire Alarm Panel","type":"300 x 400",
            "level":level,"at":[x,y],"connection_sides":["top"]}),
        )["id"]
            .clone()
    };
    let (a, b, c, d) = (device(0, 0), device(4000, 0), device(8000, 0), device(4000, 4000));
    let line = run(
        &mut s,
        "electrical_line",
        json!({"source":a,"devices":[b,c],
        "branches":[{"from":b,"devices":[d]}],"profile":"sps"}),
    )["id"]
        .clone();
    let before = s.model.clone();
    let preview = run(&mut s, "electrical_line_route", json!({"id":line}));
    let pairs: Vec<_> =
        preview["legs"].as_array().unwrap().iter().map(|leg| (leg["from_device"].clone(), leg["to_device"].clone())).collect();
    assert_eq!(pairs, vec![(a, b.clone()), (b.clone(), c), (b, d)]);
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
    let changed = run(&mut s, "electrical_line_route", json!({"id":line,"apply":true,"height":2300,"expected":preview}));
    assert_eq!(changed["status"], "review_required");
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
    let applied = run(&mut s, "electrical_line_route", json!({"id":line,"apply":true,"expected":preview}));
    let ids = applied["ids"].as_array().unwrap();
    assert_eq!(ids.len(), 3);
    for id in ids {
        let e = s.model.elements.get(id.as_u64().unwrap()).unwrap();
        let geometry = s.model.run_geom(e).unwrap();
        assert_eq!((geometry.a[2], geometry.b[2]), (5600.0, 5600.0));
    }
    assert_eq!(run(&mut s, "electrical_line_route", json!({"id":line,"apply":true}))["ids"], json!([]));
    run(&mut s, "undo", json!({}));
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
}

#[test]
fn unnamed_wire_cannot_merge_distinct_named_systems() {
    let mut s = Session::new();
    for (y, system) in [(0, ""), (40, "sps"), (-40, "soue_sound")] {
        run(&mut s, "wire", json!({"points":[[0,y],[4000,y]],"offset":2400,"system":system}));
    }
    run(&mut s, "cable_carrier", json!({"from_wires":{},"type":"Tray 200 x 50"}));
    let carriers: Vec<_> = s
        .model
        .elements
        .values()
        .filter_map(|e| match e {
            Element::Wire(w) if !w.system.is_empty() => Some(w.carrier.unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(carriers.len(), 2);
    assert_ne!(carriers[0], carriers[1]);
}

#[test]
fn auto_share_reuses_existing_tray_before_grouping_unassigned_wires() {
    for batch in [false, true] {
        let mut s = Session::new();
        let tray = run(&mut s, "cable_carrier", json!({"points":[[0,0],[6000,0]],"type":"Tray 100 x 50","system":"skud"}))["ids"][0]
            .as_u64()
            .unwrap();
        let mut ids = Vec::new();
        for (a, b, y) in [(0, 6000, 0), (2000, 4000, 10)] {
            ids.push(run(&mut s, "wire", json!({"points":[[a,y],[b,y]],"system":"skud"}))["ids"][0].as_u64().unwrap());
        }
        if batch {
            run(&mut s, "cable_carrier", json!({"from_wires":{},"type":"Tray 100 x 50"}));
        } else {
            for id in &ids {
                run(&mut s, "cable_carrier", json!({"share_wire":id,"type":"Tray 100 x 50"}));
            }
        }
        assert_eq!(s.model.elements.values().filter(|e| matches!(e, Element::CableCarrier(_))).count(), 1);
        assert!(ids.iter().all(|id| s.model.elements.get(*id).unwrap().run().unwrap().carrier == Some(s.model.guid(tray))));
    }
}

#[test]
fn layout_splits_overlapping_spans_and_keeps_each_cable_route() {
    let mut s = Session::new();
    run(&mut s, "wire", json!({"points":[[0,0],[6000,0]],"offset":2400,"system":"skud"}));
    run(&mut s, "wire", json!({"points":[[2000,10],[4000,10]],"offset":2400,"system":"skud"}));
    let before = s.model.clone();
    let preview = run(&mut s, "carrier_layout", json!({"kind":"tray"}));
    assert_eq!(preview["corridors"][0]["sections"].as_array().unwrap().len(), 3);
    assert_eq!(preview["needs_type"], json!([]));
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
    let applied = run(&mut s, "carrier_layout", json!({"kind":"tray","apply":true,"expected":preview}));
    assert_eq!(applied["ids"].as_array().unwrap().len(), 3);
    let wires: Vec<_> = s
        .model
        .elements
        .values()
        .filter_map(|e| match e {
            Element::Wire(w) => Some(w),
            _ => None,
        })
        .collect();
    assert_eq!(wires.len(), 4);
    assert!(wires.iter().all(|wire| wire.carrier.is_some()));
    assert_eq!(s.model.check(), Ok(()));
    run(&mut s, "undo", json!({}));
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
}

#[test]
fn project_journal_and_specification_follow_each_network_profile() {
    let mut s = Session::new();
    let a = run(&mut s, "component", json!({"family":"Fire Alarm Panel","type":"300 x 400","at":[0,0]}))["id"].clone();
    let b = run(&mut s, "component", json!({"family":"Fire Alarm Panel","type":"300 x 400","at":[4000,0]}))["id"].clone();
    let levels = s.model.elements.iter().find(|(_, e)| matches!(e, Element::Level(_))).map(|(&id, _)| id).unwrap();
    let temp_dir = tempfile::tempdir().unwrap();
    let path = temp_dir.path().join("network-spec.ods");
    for (n, system) in ["sps", "soue_voice", "mgn", "sot", "skud", "ots"].into_iter().enumerate() {
        let y = 200 * n;
        let wire = run(&mut s, "wire", json!({"level":levels,"points":[[0,y],[4000,y]],"system":system}))["ids"][0].clone();
        run(&mut s, "cable_carrier", json!({"from_wire":wire,"type":"Tray 200 x 50"}));
        let line = run(&mut s, "electrical_line", json!({"source":a,"devices":[b],"segments":[wire],"profile":system}))["id"].clone();
        let legacy = run(&mut s, "cable_journal", json!({"id":line}));
        assert_eq!(run(&mut s, "cable_journal", json!({"id":line,"scope":"line"})), legacy);
    }
    let before = s.model.clone();
    let journal = run(&mut s, "cable_journal", json!({"scope":"level","id":levels}));
    assert_eq!(journal["rows"].as_array().unwrap().len(), 6);
    let okl = journal["rows"].as_array().unwrap().iter().filter(|row| row["section"] == "OKL").count();
    assert_eq!(okl, 3);
    assert!(journal["rows"].as_array().unwrap().iter().all(|row| row["carrier_paths"][0]["meters"] == 4.0));
    let spec = run(&mut s, "spec_export", json!({"scope":"level","level":levels,"path":path}));
    assert_eq!(spec["systems"], 6);
    let bytes = std::fs::read(&path).unwrap();
    let rows = crate::ods::read(&bytes).unwrap();
    assert_eq!(rows[0][0], "Поз.");
    assert_eq!(rows.iter().filter(|row| row.first().is_some_and(|cell| cell == "1")).count(), 1);
    let items = spec["materials"].as_array().unwrap();
    for kind in ["carrier", "wire"] {
        assert_eq!(items.iter().filter(|r| r["kind"] == kind).map(|r| r["length_mm"].as_f64().unwrap()).sum::<f64>(), 24000.);
    }
    assert_eq!(items.iter().filter(|r| r["kind"] == "equipment").map(|r| r["quantity"].as_f64().unwrap()).sum::<f64>(), 2.);
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
}

#[test]
fn route_refuses_unknown_connection_sides_without_placing_partial_routes() {
    let mut s = Session::new();
    let mut device = |x, sides| {
        run(
            &mut s,
            "component",
            json!({"family":"Fire Alarm Panel","type":"300 x 400",
            "at":[x,0],"connection_sides":sides}),
        )["id"]
            .clone()
    };
    let (a, b, c) = (device(0, json!(["top"])), device(4000, json!(["top"])), device(8000, json!([])));
    let line = run(&mut s, "electrical_line", json!({"source":a,"devices":[b,c]}))["id"].clone();
    let before = s.model.clone();
    let error = s.execute("electrical_line_route", &json!({"id":line,"apply":true})).unwrap_err();
    assert!(error.contains(&c.to_string()));
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
}

#[test]
fn layouts_keep_overlapping_outbound_and_return_paths_in_different_carriers() {
    let mut s = Session::new();
    let mut device = |x| {
        run(
            &mut s,
            "component",
            json!({"family":"Fire Alarm Panel","type":"300 x 400",
            "at":[x,0],"connection_sides":["top"]}),
        )["id"]
            .clone()
    };
    let (a, b, c) = (device(0), device(4000), device(8000));
    let line = run(&mut s, "electrical_line", json!({"source":a,"devices":[b,c],"profile":"sps"}))["id"].clone();
    let routed = run(&mut s, "electrical_line_route", json!({"id":line,"apply":true,"closed":true}));
    let departure = routed["ids"][0].as_u64().unwrap();
    let arrival = routed["ids"][2].as_u64().unwrap();
    let mut automatic = Session::new();
    automatic.model = s.model.clone();
    run(&mut automatic, "cable_carrier", json!({"from_wires":{},"type":"Tray 200 x 50"}));
    let carrier = |id| automatic.model.elements.get(id).unwrap().run().unwrap().carrier.unwrap();
    assert_ne!(carrier(departure), carrier(arrival));
    let shown = run(&mut s, "carrier_layout", json!({"kind":"tray"}));
    assert_eq!(shown["status"], "ready", "{shown}");
    let applied = run(&mut s, "carrier_layout", json!({"kind":"tray","apply":true,"expected":shown}));
    assert_eq!(applied["status"], "applied", "{applied}");
    let m = &s.model;
    let out = m.elements.get(departure).unwrap();
    let back = m.elements.get(arrival).unwrap();
    assert_ne!(out.run().unwrap().carrier, back.run().unwrap().carrier);
    let (out, back) = (m.run_geom(out).unwrap(), m.run_geom(back).unwrap());
    assert!((out.a[1] - back.a[1]).abs() > 100.0);
}

#[test]
fn logical_ring_without_physical_connections_requires_review_before_sharing() {
    let mut s = Session::new();
    let a = run(&mut s, "component", json!({"family":"Fire Alarm Panel","type":"300 x 400","at":[0,0]}))["id"].clone();
    let b = run(&mut s, "component", json!({"family":"Fire Alarm Panel","type":"300 x 400","at":[4000,0]}))["id"].clone();
    let x = run(&mut s, "wire", json!({"points":[[0,0],[6000,0]],"system":"sps"}))["ids"][0].clone();
    let y = run(&mut s, "wire", json!({"points":[[2000,10],[4000,10]],"system":"sps"}))["ids"][0].clone();
    let line = run(&mut s, "electrical_line", json!({"source":a,"devices":[b],"segments":[x,y],"ring_to":a,"profile":"sps"}))["id"].clone();
    let before = s.model.clone();
    let preview = run(&mut s, "carrier_layout", json!({"kind":"tray","apply":true}));
    assert_eq!(preview["status"], "blocked");
    assert_eq!(preview["blocked"][0]["lines"], json!([line]));
    assert_eq!(preview["blocked"][0]["wires"], json!([x, y]));
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
    let tray = run(&mut s, "cable_carrier", json!({"from_wire":x,"type":"Tray 100 x 50"}))["ids"][0].clone();
    let candidates = run(&mut s, "cable_carrier_candidates", json!({"carrier":tray}));
    assert_eq!(candidates["blocked"][0]["wire"], y);
}

#[test]
fn layout_reports_unavailable_types_without_splitting_or_editing_the_project() {
    let mut s = Session::new();
    run(&mut s, "wire", json!({"points":[[0,0],[4000,0]],"offset":2400}));
    let before = s.model.clone();
    let preview = run(&mut s, "carrier_layout", json!({"kind":"tray","fill":{"tray":0.00001}}));
    assert_eq!(preview["needs_type"].as_array().unwrap().len(), 1);
    let refused = run(&mut s, "carrier_layout", json!({"kind":"tray","fill":{"tray":0.00001},"apply":true,"expected":preview}));
    assert_eq!(refused, preview);
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
}

#[test]
fn cable_drawn_in_an_existing_tray_follows_the_reviewed_span_in_reverse() {
    let mut s = Session::new();
    let tray =
        run(&mut s, "cable_carrier", json!({"points":[[0,0],[3000,0]],"offset":200,"end_offset":4200,"type":"Tray 100 x 50"}))["ids"][0]
            .as_u64()
            .unwrap();
    let before = s.model.clone();
    assert!(s.execute("wire", &json!({"in_carrier":tray,"entry":-1})).is_err());
    let wire = run(&mut s, "wire", json!({"in_carrier":tray,"entry":4000,"exit":1000}))["ids"][0].as_u64().unwrap();
    let element = s.model.elements.get(wire).unwrap();
    assert_eq!(element.run().unwrap().carrier, Some(s.model.guid(tray)));
    let axis = s.model.run_geom(element).unwrap();
    assert!((axis.length() - 3000.0).abs() < 0.001);
    assert!((axis.a[2] - 3400.0).abs() < 0.001 && (axis.b[2] - 1000.0).abs() < 0.001);
    run(&mut s, "undo", json!({}));
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
}

#[test]
fn tray_continuation_preserves_cable_type_and_requires_a_free_end() {
    let mut s = Session::new();
    run(&mut s, "type", json!({"category":"wire","name":"Design cable","width":12,"depth":12}));
    let lead = run(&mut s, "wire", json!({"points":[[0,0],[1000,0],[2000,0]],"offset":2400,"type":"Design cable","reserve":15}));
    let tray = run(&mut s, "cable_carrier", json!({"points":[[1000,0],[2000,0],[2000,2000]],"offset":2400,"type":"Tray 100 x 50"}));
    let before = s.model.clone();
    assert!(s.execute("wire", &json!({"in_carrier":tray["ids"][0],"continue_at_entry":true})).is_err());
    assert!(std::sync::Arc::ptr_eq(&s.model, &before));
    let wire = run(&mut s, "wire", json!({"in_carrier":tray["ids"][1],"continue_at_entry":true}));
    let get = |value: &Value| s.model.elements.get(value.as_u64().unwrap()).unwrap().run().unwrap();
    let added = get(&wire["ids"][0]);
    let tail = get(&lead["ids"][1]);
    assert_eq!(added.route, tail.route);
    assert_eq!(added.type_name, tail.type_name);
    assert_eq!(added.reserve, tail.reserve);
}

#[test]
fn individual_carrier_checks_both_attachment_paths_before_changing_any_wire() {
    let mut s = Session::new();
    for (system, alias, other) in [("sks", "СКС", "sot"), ("sot", "СОТ", "skud"), ("skud", "СКУД", "ots"), ("ots", "ОТС", "sks")]
    {
        let points = json!([[0, 0], [3000, 0]]);
        let tray = run(&mut s, "cable_carrier", json!({"points":points,"system":alias,"type":"Tray 100 x 50"}))["ids"][0].clone();
        let a = run(&mut s, "wire", json!({"points":points,"system":system}))["ids"][0].clone();
        let b = run(&mut s, "wire", json!({"points":points,"system":other}))["ids"][0].clone();
        let before = s.model.clone();
        let choices = run(&mut s, "cable_carrier_candidates", json!({"carrier":tray}));
        assert!(choices["wires"].as_array().unwrap().contains(&a));
        assert!(choices["blocked"].as_array().unwrap().iter().any(|row| row["wire"] == b));
        assert!(s.execute("attach_carrier_wires", &json!({"carrier":tray,"ids":[a,b]})).is_err());
        assert!(s.execute("wire", &json!({"in_carrier":tray,"system":other})).is_err());
        assert!(std::sync::Arc::ptr_eq(&before, &s.model));
        run(&mut s, "attach_carrier_wires", json!({"carrier":tray,"ids":[a]}));
        run(&mut s, "wire", json!({"in_carrier":tray,"entry":2500,"exit":500}));
        run(&mut s, "undo", json!({"count":2}));
        assert!(std::sync::Arc::ptr_eq(&before, &s.model));
    }
}

#[test]
fn shared_carrier_keeps_four_networks_independent_and_counts_only_the_peak() {
    let mut s = Session::new();
    let tray = run(&mut s, "cable_carrier", json!({"points":[[0,0],[4000,0]],"type":"Tray 100 x 50"}))["ids"][0].as_u64().unwrap();
    let before = s.model.clone();
    for (system, entry, exit) in [("sks", 0, 2000), ("sot", 3000, 1000), ("skud", 2000, 4000), ("ots", 500, 3500)] {
        let id = run(&mut s, "wire", json!({"in_carrier":tray,"system":system,"entry":entry,"exit":exit,"type":"Wire 2.5"}))["ids"][0]
            .as_u64()
            .unwrap();
        let wire = s.model.run_of(id).unwrap();
        assert_eq!(wire.system, system);
        assert!(wire.route.is_none());
        assert_eq!(wire.carrier, Some(s.model.guid(tray)));
        let axis = s.model.run_geom(s.model.elements.get(id).unwrap()).unwrap();
        assert_eq!((axis.a[0], axis.b[0]), (f64::from(entry), f64::from(exit)));
    }
    let peak = s.model.carrier_sections()[&s.model.guid(tray)];
    assert!((peak - 3.0 * std::f64::consts::PI * 4.0).abs() < 1e-6);
    let loaded = s.model.clone();
    assert!(s.execute("wire", &json!({"in_carrier":tray,"system":"sps"})).is_err());
    assert!(std::sync::Arc::ptr_eq(&loaded, &s.model));
    run(&mut s, "undo", json!({"count":4}));
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
}

#[test]
fn attaching_a_batch_checks_joint_fill_and_can_be_undone_together() {
    let mut s = Session::new();
    run(&mut s, "type", json!({"category":"cablecarrier","name":"Small","width":10,"depth":10}));
    let a = run(&mut s, "wire", json!({"points":[[0,0],[2000,0]],"offset":2400}))["ids"][0].clone();
    let b = run(&mut s, "wire", json!({"points":[[0,1],[2000,1]],"offset":2400}))["ids"][0].clone();
    let tray = run(&mut s, "cable_carrier", json!({"points":[[0,0],[2000,0]],"offset":2400,"type":"Small"}))["ids"][0].clone();
    run(&mut s, "cable_carrier_check", json!({"mode":"warn","fill_percent":20,"configure":true}));
    let before = s.model.clone();
    let request = json!({"carrier":tray,"ids":[a,b]});
    assert!(s.execute("attach_carrier_wires", &request).is_err());
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
    run(&mut s, "cable_carrier_check", json!({"mode":"warn","fill_percent":100,"configure":true}));
    let before = s.model.clone();
    run(&mut s, "attach_carrier_wires", request);
    for id in [a, b] {
        assert_eq!(s.model.elements.get(id.as_u64().unwrap()).unwrap().run().unwrap().carrier, Some(s.model.guid(tray.as_u64().unwrap())));
    }
    run(&mut s, "undo", json!({}));
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
}

#[test]
fn distant_parallel_run_does_not_prevent_local_sharing() {
    let mut s = Session::new();
    let mut wires = Vec::new();
    for x in [0, 10000, 10012] {
        wires.push(run(&mut s, "wire", json!({"points":[[x,0],[x,3400]],"system":"ots"}))["ids"][0].as_u64().unwrap());
    }
    let result = run(&mut s, "cable_carrier", json!({"share_wire":wires[2],"type":"Tray 100 x 50"}));
    assert_eq!(result["ids"].as_array().unwrap().len(), 1);
    assert!(s.model.run_of(wires[0]).unwrap().carrier.is_none());
    assert_eq!(s.model.run_of(wires[1]).unwrap().carrier, s.model.run_of(wires[2]).unwrap().carrier);
}

#[test]
fn drawing_to_a_device_uses_a_free_typed_terminal_and_keeps_other_ports_independent() {
    let mut s = Session::new();
    let dev = run(&mut s, "component", json!({"family":"Fire Alarm Panel","at":[1000,0]}))["id"].clone();
    let als = run(&mut s, "electrical_terminal", json!({"device":dev,"name":"АЛС 1","system":"sps","limit_ma":20}))["id"].clone();
    let power = run(&mut s, "electrical_terminal", json!({"device":dev,"name":"L","system":"power"}))["id"].clone();
    let draw =
        |system: &str| json!({"system":system,"points":[[0,0],[1000,0]],"end_connection":{"device":dev,"point":[0,0,0],"free_port":true}});
    assert!(s.execute("wire", &draw("")).is_err());
    for (system, term) in [("sps", als), ("power", power)] {
        let id = run(&mut s, "wire", draw(system))["ids"][0].as_u64().unwrap();
        assert_eq!(s.model.run_of(id).unwrap().connections[0].terminal, Some(s.model.guid(term.as_u64().unwrap())));
        let before = s.model.clone();
        assert!(s.execute("wire", &draw(system)).is_err());
        assert!(std::sync::Arc::ptr_eq(&s.model, &before));
    }
}

#[test]
fn a_free_route_drawn_into_a_detector_inherits_its_system_around_a_bend() {
    let mut s = Session::new();
    let detector = run(&mut s, "component", json!({"family":"Smoke Detector","at":[1000,2000]}))["id"].clone();
    let first = run(&mut s, "wire", json!({"points":[[0,0],[1000,0]]}))["ids"][0].as_u64().unwrap();
    let last = run(
        &mut s,
        "wire",
        json!({"route":first,"points":[[1000,0],[1000,2000]],"end_connection":{"device":detector,"free_port":true,"point":[0,0,0]}}),
    )["ids"][0]
        .as_u64()
        .unwrap();
    for id in [first, last] {
        assert_eq!(s.model.run_of(id).unwrap().system, "sps");
    }
}

#[test]
fn network_tracks_port_cable_without_double_counting_or_replacing_manual_edits() {
    let mut s = Session::new();
    let ids=s.script(r#"
@panel = component {"family":"Fire Alarm Panel","at":[0,0]}
@det = component {"family":"Smoke Detector","at":[2500,0]}
@out = electrical_terminal {"device":"@panel","name":"АЛС 1","system":"sps","purpose":"als","limit_ma":100}
@input = electrical_terminal {"device":"@det","name":"IN","system":"sps","purpose":"als","load_ma":30}
wire {"points":[[0,0],[2500,0]],"offset":0,"start_connection":{"device":"@panel","terminal":"@out","point":[0,0,0]},"end_connection":{"device":"@det","terminal":"@input","point":[0,0,0]}}
"#).unwrap();
    let wire = ids[4]["ids"][0].clone();
    let before = s.model.clone();
    let report = run(&mut s, "electrical_network", json!({}));
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
    assert_eq!(report["rows"][0]["status"], "automatic");
    let line = report["rows"][0]["line"].clone();
    assert_eq!(run(&mut s, "cable_journal", json!({"scope":"project"}))["rows"][0]["length"], 2500.);
    assert_eq!(run(&mut s, "fire_line_load", json!({"id":line}))["limit_ma"], 100.);
    run(&mut s, "electrical_terminal", json!({"id":ids[3]["id"],"standby_ma":12,"fire_ma":35}));
    let modes = run(&mut s, "fire_line_load", json!({"id":line}));
    assert_eq!(modes["standby"]["total_ma"], 12.);
    assert_eq!(modes["fire"]["total_ma"], 35.);
    run(&mut s, "undo", json!({}));
    for name in ["sps", "СПС"] {
        let table = run(&mut s, "electrical_line_table", json!({"system":name}));
        assert!(!table["rows"].as_array().unwrap().is_empty());
        assert_eq!(run(&mut s, "electrical_line_diagram", json!({"system":name}))["pages"], 1);
    }
    run(&mut s, "delete", json!({"ids":[wire]}));
    assert!(s.model.rare("electricalline").is_empty());
    run(&mut s, "undo", json!({}));
    assert_eq!(report, run(&mut s, "electrical_network", json!({})));
    let manual = run(
        &mut s,
        "electrical_line",
        json!({"source":ids[0]["id"],"devices":[ids[1]["id"]],"segments":[wire],"mark_prefix":"L1","system":"СПС"}),
    );
    assert_eq!(manual["id"], line);
    assert_eq!(s.model.rare("electricalline").len(), 1);
    assert_eq!(run(&mut s, "electrical_network", json!({"apply":true}))["rows"][0]["status"], "manual");
    assert!(s.execute("electrical_network", &json!({"typo":true})).is_err());
}

#[test]
fn network_never_guesses_a_source_or_an_unfinished_cable() {
    let mut s = Session::new();
    s.script(r#"
@a = component {"family":"Smoke Detector","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[2000,0]}
@p = electrical_terminal {"device":"@a","name":"A","purpose":"data","system":"sot"}
@q = electrical_terminal {"device":"@b","name":"B","purpose":"data","system":"sot"}
wire {"points":[[0,0],[2000,0]],"start_connection":{"device":"@a","terminal":"@p","point":[0,0,0]},"end_connection":{"device":"@b","terminal":"@q","point":[0,0,0]}}
wire {"points":[[0,1000],[2000,1000]],"system":"sot"}
"#).unwrap();
    let r = run(&mut s, "electrical_network", json!({"apply":true}));
    assert_eq!(r["unassigned"], 2);
    assert_eq!(r["ready"], 0);
    assert!(s.model.rare("electricalline").is_empty());
    let port = r["rows"][0]["ports"][0]["id"].clone();
    run(&mut s, "electrical_terminal", json!({"id":port,"output":true}));
    assert_eq!(run(&mut s, "electrical_network", json!({}))["unassigned"], 1);
    run(&mut s, "electrical_terminal", json!({"id":port,"output":null}));
    assert!(s.model.rare("electricalline").is_empty());
}

#[test]
fn dynamic_load_tracks_geometry_modes_disconnect_and_undo() {
    use super::load::line_report;
    let mut s = Session::new();
    let ids = s.script(r#"
@panel = component {"family":"Fire Alarm Panel","at":[0,0]}
@det = component {"family":"Smoke Detector","at":[50000,0]}
@out = electrical_terminal {"device":"@panel","name":"DC","system":"sps","purpose":"dc","limit_ma":150}
@input = electrical_terminal {"device":"@det","name":"IN","system":"sps","purpose":"dc","load_ma":999,"standby_ma":20,"fire_ma":100}
wire {"points":[[0,0],[50000,0]],"offset":0,"start_connection":{"device":"@panel","terminal":"@out","point":[0,0,0]},"end_connection":{"device":"@det","terminal":"@input","point":[0,0,0]}}
"#).unwrap();
    let line = run(&mut s, "electrical_network", json!({}))["rows"][0]["line"].as_u64().unwrap();
    let read = |s: &Session| line_report(&s.model, line).unwrap();
    let voltage = |s: &Session| read(s).voltage(1, 24., 10., 23.85).unwrap()["segments"][0].clone();
    let before = read(&s);
    assert_eq!(before.source_ma, [Some(20.), Some(100.)]);
    assert_eq!(before.modes, run(&mut s, "fire_line_load", json!({"id":line})));
    assert_eq!(voltage(&s)["voltage_v"], 23.9);
    assert_eq!(voltage(&s)["below_minimum"], false);
    let battery = |s: &Session| read(s).battery(0.1, 80., 1., 5.).unwrap()["required_ah"].as_f64().unwrap();
    assert!((battery(&s) - 3.85).abs() < 1e-9);
    run(&mut s, "move", json!({"ids":[ids[1]["id"]],"by":[50000,0]}));
    assert_eq!(voltage(&s)["voltage_v"], 23.8);
    assert_eq!(voltage(&s)["below_minimum"], true);
    run(&mut s, "electrical_terminal", json!({"id":ids[3]["id"],"fire_ma":200}));
    assert_eq!(read(&s).modes["fire"]["over_limit"], true);
    assert!((battery(&s) - 3.975).abs() < 1e-9);
    run(&mut s, "electrical_terminal", json!({"id":ids[3]["id"],"fire_ma":null}));
    assert_eq!(read(&s).source_ma, [Some(20.), None]);
    assert!(voltage(&s).is_null());
    assert!(read(&s).battery(0.1, 80., 1., 5.).unwrap()["required_ah"].is_null());
    run(&mut s, "delete", json!({"ids":[ids[4]["ids"][0]]}));
    assert!(line_report(&s.model, line).is_none());
    for _ in 0..4 {
        run(&mut s, "undo", json!({}));
    }
    assert_eq!(read(&s).modes, before.modes);
    assert_eq!(voltage(&s)["voltage_v"], 23.9);
}

#[test]
fn dynamic_load_separates_source_from_line_and_rejects_ring_voltage() {
    let mut s = Session::new();
    let ids = s
        .script(
            r#"
@panel = component {"family":"Fire Alarm Panel","at":[0,0]}
@a = component {"family":"Smoke Detector","at":[5000,0]}
@b = component {"family":"Smoke Detector","at":[10000,0]}
@i = electrical_terminal {"device":"@a","name":"A","standby_ma":1,"fire_ma":5}
@j = electrical_terminal {"device":"@b","name":"B","standby_ma":2,"fire_ma":10}
electrical_line {"source":"@panel","devices":["@a"],"terminals":["@i"],"profile":"sps"}
electrical_line {"source":"@panel","devices":["@b"],"terminals":["@j"],"profile":"sps","ring_to":"@panel"}
"#,
        )
        .unwrap();
    let r = super::load::line_report(&s.model, ids[6]["id"].as_u64().unwrap()).unwrap();
    assert_eq!(r.source_ma, [Some(3.), Some(15.)]);
    assert_eq!(r.modes["fire"]["total_ma"], 10.);
    assert_eq!(r.topology, super::load::Topology::Ring);
    assert!(r.voltage(1, 24., 10., 20.).is_err());
}
