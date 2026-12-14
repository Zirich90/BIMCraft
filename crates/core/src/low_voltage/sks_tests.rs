use crate::engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.execute(command, &params).unwrap_or_else(|err| panic!("{command}: {err}"))
}

fn pair(s: &mut Session) -> (Value, Value, Value) {
    let switch = run(s, "component", json!({"family":"Network Switch","type":"24 ports","at":[2000,1000]}))["id"].clone();
    let patch = run(s, "component", json!({"family":"Patch Panel","type":"24 ports","at":[2500,1000]}))["id"].clone();
    let outlet = run(s, "component", json!({"family":"Data Outlet","at":[6000,2500]}))["id"].clone();
    (switch, patch, outlet)
}

#[test]
fn connects_opposite_patch_faces_into_one_channel_and_reopens_the_same_links() {
    let mut s = Session::new();
    let (switch, patch, outlet) = pair(&mut s);
    let patchcord = run(&mut s, "sks_connect", json!({"from":{"device":switch,"port":8},"to":{"device":patch,"port":3},"route":true}));
    let horizontal = run(&mut s, "sks_connect", json!({"from":{"device":patch,"port":3},"to":{"device":outlet,"port":2},"route":true}));
    assert!(!patchcord["segments"].as_array().unwrap().is_empty());
    assert!(!horizontal["segments"].as_array().unwrap().is_empty());
    let report = run(&mut s, "sks_network", json!({}));
    assert_eq!(report["rows"].as_array().unwrap().len(), 1);
    let row = &report["rows"][0];
    assert_eq!(row["switch"]["port"], 8);
    assert_eq!(row["patch"]["port"], 3);
    assert_eq!(row["outlet"]["port"], 2);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("network.bimc");
    let pdf = dir.path().join("network.pdf");
    run(&mut s, "sks_network", json!({"path":pdf}));
    assert!(std::fs::read(pdf).unwrap().starts_with(b"%PDF-"));
    run(&mut s, "save", json!({"path":path}));
    let mut loaded = Session::new();
    run(&mut loaded, "open", json!({"path":path}));
    assert_eq!(run(&mut loaded, "sks_network", json!({})), report);
    assert_eq!(loaded.model.check(), Ok(()));
}

#[test]
fn refuses_to_reuse_the_same_face_and_deleting_a_link_frees_only_its_face() {
    let mut s = Session::new();
    let (switch, patch, outlet) = pair(&mut s);
    let first = run(&mut s, "sks_connect", json!({"from":{"device":switch,"port":1},"to":{"device":patch,"port":1}}));
    let rear = run(&mut s, "sks_connect", json!({"from":{"device":patch,"port":1},"to":{"device":outlet,"port":1}}));
    let before = s.model.clone();
    assert!(s.execute("sks_connect", &json!({"from":{"device":switch,"port":2},"to":{"device":patch,"port":1}})).is_err());
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
    assert_eq!(run(&mut s, "sks_connect", json!({"from":{"device":patch,"port":1},"to":{"device":switch,"port":1}}))["id"], first["id"]);
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
    run(&mut s, "delete", json!({"id":first["id"]}));
    let report = run(&mut s, "sks_network", json!({}));
    assert_eq!(report["rows"][0]["front_line"], Value::Null);
    assert_eq!(report["rows"][0]["rear_line"], rear["id"]);
    run(&mut s, "sks_connect", json!({"from":{"device":switch,"port":2},"to":{"device":patch,"port":1}}));
    run(&mut s, "delete", json!({"id":outlet}));
    let report = run(&mut s, "sks_network", json!({}));
    assert_eq!(report["rows"][0]["rear_line"], Value::Null);
    assert_eq!(s.model.check(), Ok(()));
}

#[test]
fn deleting_physical_wire_keeps_the_port_link_for_rerouting() {
    let mut s = Session::new();
    let (switch, patch, _) = pair(&mut s);
    let request = json!({"from":{"device":switch,"port":8},"to":{"device":patch,"port":3},"route":true});
    let cable = run(&mut s, "sks_connect", request.clone());
    let wires = cable["segments"].as_array().unwrap();
    run(&mut s, "delete", json!({"id":wires[0]}));
    assert_eq!(run(&mut s, "sks_network", json!({}))["rows"][0]["front_routed"], false);
    let reroute = run(&mut s, "sks_connect", request);
    assert_eq!(reroute["id"], cable["id"]);
    assert_eq!(reroute["terminals"], cable["terminals"]);
    assert!(!reroute["segments"].as_array().unwrap().is_empty());
}

#[test]
fn patch_cords_count_channels_once_and_use_panel_default_until_routed() {
    let mut s = Session::new();
    let (switch, panel, outlet) = pair(&mut s);
    let report = |s: &mut Session| run(s, "sks_network", json!({}))["patch_cords"].clone();
    assert_eq!(report(&mut s), json!([]));
    run(&mut s, "sks_connect", json!({"from":{"device":panel,"port":3},"to":{"device":outlet,"port":1}}));
    assert_eq!(report(&mut s)[0]["length_mm"], 1000);
    run(&mut s, "patch_cord_length", json!({"panel":panel,"length_mm":1500}));
    assert!(s.execute("patch_cord_length", &json!({"panel":switch,"length_mm":1000})).is_err());
    assert_eq!(report(&mut s)[0]["length_mm"], 1500);
    run(&mut s, "sks_connect", json!({"from":{"device":switch,"port":1},"to":{"device":panel,"port":3},"route":true}));
    run(&mut s, "sks_connect", json!({"from":{"device":panel,"port":5},"to":{"device":outlet,"port":2}}));
    let list = report(&mut s);
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert_eq!(list[0]["connected"], true);
    assert_eq!(list[1]["connected"], false);
    let r = run(&mut s, "electrical_specification", json!({}));
    assert_eq!(
        r["items"].as_array().unwrap().iter().filter(|i| i["kind"] == "patch_cord").map(|i| i["quantity"].as_u64().unwrap()).sum::<u64>(),
        2
    );
    assert!(!r["items"].as_array().unwrap().iter().any(|i| i["length_mm"].is_number()));
}

fn trace(s: &mut Session, device: &Value, port: usize) -> Value {
    run(s, "sks_trace", json!({"device":device,"port":port}))
}

#[test]
fn sks_trace_keeps_one_channel_and_refreshes_after_edits_and_undo() {
    let mut s = Session::new();
    let (switch, patch, outlet) = pair(&mut s);
    let front = run(&mut s, "sks_connect", json!({"from":{"device":switch,"port":8},"to":{"device":patch,"port":3},"route":true}));
    let rear = run(&mut s, "sks_connect", json!({"from":{"device":patch,"port":3},"to":{"device":outlet,"port":2},"route":true}));
    let other = run(&mut s, "sks_connect", json!({"from":{"device":patch,"port":4},"to":{"device":outlet,"port":1}}));
    let end = |device: &Value, port: usize, side: &str| json!({"device":device,"port":port,"side":side});
    let from_outlet = trace(&mut s, &outlet, 2);
    assert_eq!(from_outlet["start"], end(&outlet, 2, "outlet"));
    assert_eq!(from_outlet["issue"], Value::Null);
    let steps = from_outlet["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 3);
    assert_eq!(
        steps[0],
        json!({"kind":"cable","line":rear["id"],"routed":true,"segments":rear["segments"],"from":end(&outlet, 2, "outlet"),"to":end(&patch, 3, "rear")})
    );
    assert_eq!(steps[1], json!({"kind":"patch","from":end(&patch, 3, "rear"),"to":end(&patch, 3, "front")}));
    assert_eq!(
        steps[2],
        json!({"kind":"cable","line":front["id"],"routed":true,"segments":front["segments"],"from":end(&patch, 3, "front"),"to":end(&switch, 8, "switch")})
    );

    let switch_trace = trace(&mut s, &switch, 8);
    assert_eq!(switch_trace["steps"][0]["from"], end(&switch, 8, "switch"));
    assert_eq!(switch_trace["steps"][2]["to"], end(&outlet, 2, "outlet"));
    let reverse = run(&mut s, "sks_trace", json!({"device":patch,"port":3,"side":"rear"}));
    assert_eq!(reverse["start"], end(&patch, 3, "rear"));
    assert_eq!(reverse["steps"], from_outlet["steps"]);
    let neighbour = trace(&mut s, &outlet, 1);
    assert_eq!(neighbour["issue"], "missing_front");
    assert_eq!(neighbour["steps"][0]["line"], other["id"]);
    assert_eq!(neighbour["steps"].as_array().unwrap().len(), 2);
    assert_eq!(neighbour["steps"][1]["to"], end(&patch, 4, "front"));

    run(&mut s, "delete", json!({"id":front["segments"][0]}));
    let lost_route = trace(&mut s, &outlet, 2);
    assert_eq!(lost_route["issue"], Value::Null);
    assert_eq!(lost_route["steps"][2]["routed"], false);
    assert_eq!(lost_route["steps"][2]["segments"], json!([]));
    run(&mut s, "undo", json!({}));
    assert_eq!(trace(&mut s, &outlet, 2), from_outlet);

    run(&mut s, "delete", json!({"id":front["id"]}));
    let broken = trace(&mut s, &outlet, 2);
    assert_eq!(broken["issue"], "missing_front");
    assert_eq!(broken["steps"].as_array().unwrap().len(), 2);
    assert_eq!(trace(&mut s, &patch, 3)["issue"], "missing_front");
    run(&mut s, "undo", json!({}));
    assert_eq!(trace(&mut s, &outlet, 2), from_outlet);
    run(&mut s, "delete", json!({"id":rear["id"]}));
    let broken = trace(&mut s, &switch, 8);
    assert_eq!(broken["issue"], "missing_rear");
    assert_eq!(broken["steps"].as_array().unwrap().len(), 2);
    run(&mut s, "undo", json!({}));
    assert_eq!(trace(&mut s, &switch, 8), switch_trace);
    run(&mut s, "delete", json!({"id":front["id"]}));
    run(&mut s, "sks_connect", json!({"from":{"device":switch,"port":5},"to":{"device":patch,"port":3}}));
    assert_eq!(trace(&mut s, &outlet, 2)["steps"][2]["to"]["port"], 5);
    assert_eq!(trace(&mut s, &switch, 8)["issue"], "free_port");
}

#[test]
fn sks_trace_direct_inter_switch_free_and_strict_input() {
    let mut s = Session::new();
    let (switch, patch, outlet) = pair(&mut s);
    let peer = run(&mut s, "component", json!({"family":"Network Switch","type":"8 ports","at":[2000,1700]}))["id"].clone();
    let direct_link = run(&mut s, "sks_connect", json!({"from":{"device":switch,"port":1},"to":{"device":outlet,"port":2}}));
    let uplink = run(&mut s, "sks_connect", json!({"from":{"device":switch,"port":3},"to":{"device":peer,"port":6}}));
    let direct = trace(&mut s, &outlet, 2)["steps"][0].clone();
    assert_eq!(direct["kind"], "cable");
    assert_eq!(direct["line"], direct_link["id"]);
    assert_eq!(direct["to"]["device"], switch);
    assert_eq!(direct["routed"], false);
    let report = trace(&mut s, &peer, 6);
    assert_eq!(report["issue"], Value::Null);
    assert_eq!(report["steps"].as_array().unwrap().len(), 1);
    assert_eq!(report["steps"][0]["line"], uplink["id"]);
    assert_eq!(report["steps"][0]["to"]["port"], 3);
    assert_eq!(trace(&mut s, &outlet, 1)["issue"], "free_port");
    assert_eq!(trace(&mut s, &patch, 9)["steps"], json!([]));
    assert_eq!(trace(&mut s, &patch, 9)["issue"], "free_port");
    let camera = run(&mut s, "component", json!({"family":"Camera","at":[3200,1400]}));
    let model = s.model.clone();
    let guid = model.guid(camera["id"].as_u64().unwrap());
    assert_eq!(run(&mut s, "sks_trace", json!({"device":guid}))["start"]["port"], 1);
    assert!(std::sync::Arc::ptr_eq(&s.model, &model));
    for invalid in [
        json!({"device":outlet}),
        json!({"device":outlet,"port":0}),
        json!({"device":outlet,"port":3}),
        json!({"device":outlet,"port":1.5}),
        json!({"device":switch,"port":3,"side":"rear"}),
        json!({"device":patch,"port":9,"side":"outlet"}),
        json!({"device":patch,"port":9,"side":"back"}),
        json!({"device":patch,"port":9,"foo":true}),
    ] {
        assert!(s.execute("sks_trace", &invalid).is_err(), "{invalid}");
    }
}

#[test]
fn sks_journal_uses_numbered_faces_real_cables_and_model_lengths() {
    let mut s = Session::new();
    let (switch, panel, outlet) = pair(&mut s);
    run(&mut s, "parameter", json!({"name":"Mark","kind":"text","categories":["component","wire"]}));
    run(&mut s, "modify", json!({"id":panel,"params":{"Mark":"PP-01"}}));
    let front = run(&mut s, "sks_connect", json!({"from":{"device":switch,"port":8},"to":{"device":panel,"port":3}}));
    let rear = run(&mut s, "sks_connect", json!({"from":{"device":panel,"port":3},"to":{"device":outlet,"port":2},"route":true}));
    run(&mut s, "modify", json!({"id":rear["segments"][0],"params":{"Mark":"К-123"},"cable":"Cat 6","reserve":15}));
    let length = run(&mut s, "cable_journal", json!({"id":rear["id"],"mode":"line"}))["rows"][0]["length"].clone();
    let model = s.model.clone();
    let journal = run(&mut s, "sks_journal", json!({}));
    assert!(std::sync::Arc::ptr_eq(&model, &s.model));
    assert_eq!(journal["rows"].as_array().unwrap().len(), 2);
    let cord = &journal["rows"][0];
    let fixed = &journal["rows"][1];
    assert_eq!(cord["line"], front["id"]);
    assert_eq!(cord["kind"], "patch_cord");
    assert_eq!(cord["status"], "unrouted");
    assert_eq!(cord["length_mm"], Value::Null);
    assert_eq!(cord["ends"][1]["mark"], "PP-01-03");
    assert_eq!(cord["ends"][0]["mark"], format!("№{}-08", switch.as_u64().unwrap()));
    assert_eq!(fixed["ends"][0]["mark"], cord["ends"][1]["mark"]);
    assert_eq!(fixed["ends"][0]["side"], "rear");
    assert_eq!(fixed["line"], rear["id"]);
    assert_eq!(fixed["kind"], "permanent");
    assert_eq!(fixed["status"], "routed");
    assert_eq!(fixed["mark"], "К-123");
    assert_eq!(fixed["cable"], "Cat 6");
    assert!(fixed["wire_type"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(fixed["length_mm"], length);

    let dir = tempfile::tempdir().unwrap();
    let csv = dir.path().join("journal.csv");
    let xlsx = dir.path().join("journal.xlsx");
    assert_eq!(run(&mut s, "sks_journal", json!({"path":csv,"lang":"ru"})), journal);
    let csv = std::fs::read_to_string(csv).unwrap();
    assert!(csv.contains("Длина трассы, мм") || csv.contains("Длина трассы (мм)"));
    assert!(csv.contains("К-123") && csv.contains("PP-01-03") && csv.contains("Без трассы"));
    run(&mut s, "sks_journal", json!({"path":xlsx}));
    assert!(std::fs::read(xlsx).unwrap().starts_with(b"PK"));
    assert!(s.execute("sks_journal", &json!({"cabinet":switch})).is_err());
}

#[test]
fn sks_commutation_keeps_full_cross_rack_channels_breaks_and_direct_links() {
    let mut s = Session::new();
    let (switch, panel, outlet) = pair(&mut s);
    let rack = run(&mut s, "component", json!({"family":"Rack","at":[2000,1000]}))["id"].clone();
    run(&mut s, "rack_layout", json!({"cabinet":rack,"device":switch,"slot":8}));
    let front = run(&mut s, "sks_connect", json!({"from":{"device":switch,"port":8},"to":{"device":panel,"port":3}}));
    let rear = run(&mut s, "sks_connect", json!({"from":{"device":panel,"port":3},"to":{"device":outlet,"port":2}}));
    let direct = run(&mut s, "sks_connect", json!({"from":{"device":switch,"port":7},"to":{"device":outlet,"port":1}}));
    let report = |s: &mut Session| run(s, "sks_commutation", json!({"cabinet":rack}));
    let original = report(&mut s);
    assert_eq!(original["rows"].as_array().unwrap().len(), 2);
    let row = &original["rows"][0];
    assert_eq!(row["status"], "connected");
    assert_eq!(row["panel"]["device"], panel);
    assert_eq!(row["switch"]["port"], 8);
    assert_eq!(row["target"]["device"], outlet);
    assert_eq!(row["front_line"], front["id"]);
    assert_eq!(row["rear_line"], rear["id"]);
    assert_eq!(row["cord_length_mm"], 1000);
    assert_eq!(original["rows"][1]["status"], "direct");
    assert_eq!(original["rows"][1]["front_line"], direct["id"]);
    assert_eq!(original["rows"][1]["panel"], Value::Null);
    assert_eq!(original["rows"][1]["cord_length_mm"], Value::Null);
    run(&mut s, "patch_cord_length", json!({"panel":panel,"length_mm":1500}));
    assert_eq!(report(&mut s)["rows"][0]["cord_length_mm"], 1500);
    run(&mut s, "undo", json!({}));
    assert_eq!(report(&mut s), original);

    run(&mut s, "rack_layout", json!({"cabinet":rack,"device":panel,"slot":10}));
    assert_eq!(report(&mut s), original);
    run(&mut s, "delete", json!({"id":rear["id"]}));
    assert_eq!(report(&mut s)["rows"][0]["status"], "missing_rear");
    run(&mut s, "undo", json!({}));
    assert_eq!(report(&mut s), original);
    run(&mut s, "delete", json!({"id":front["id"]}));
    let open = report(&mut s);
    assert_eq!(open["rows"][0]["status"], "missing_front");
    assert_eq!(open["rows"][0]["cord_length_mm"], Value::Null);
    assert_eq!(open["rows"][0]["trace"]["side"], "rear");
    run(&mut s, "sks_connect", json!({"from":{"device":panel,"port":3},"to":{"device":switch,"port":5}}));
    assert_eq!(report(&mut s)["rows"][0]["switch"]["port"], 5);
    assert!(s.execute("sks_commutation", &json!({"cabinet":switch})).is_err());
}

#[test]
fn camera_ethernet_terminal_and_numbered_outlet_share_occupancy() {
    use super::ports::free_terminals;
    let mut s = Session::new();
    let r = s
        .script(
            r#"
@c = component {"family":"Camera","at":[0,0]}
@sw = component {"family":"Network Switch","at":[2000,0]}
@eth = electrical_terminal {"device":"@c","name":"Ethernet","purpose":"data","system":"sot"}
@dc = electrical_terminal {"device":"@c","name":"DC","purpose":"dc","system":"dc"}
sks_connect {"from":{"device":"@c"},"to":{"device":"@sw","port":4}}
"#,
        )
        .unwrap();
    let id = |i: usize| r[i]["id"].as_u64().unwrap();
    let camera = s.model.guid(id(0));
    let free = |s: &Session| free_terminals(&s.model, camera, None, None).unwrap().unwrap();
    assert_eq!(free(&s), vec![s.model.guid(id(3))]);
    s.execute("undo", &json!({})).unwrap();
    assert!(free(&s).contains(&s.model.guid(id(2))));
    run(&mut s, "wire", json!({"points":[[0,0],[1000,0]],"start_connection":{"device":id(0),"terminal":id(2),"point":[0,0,0]}}));
    assert!(s.execute("sks_connect", &json!({"from":{"device":id(0)},"to":{"device":id(1),"port":4}})).is_err());
}
