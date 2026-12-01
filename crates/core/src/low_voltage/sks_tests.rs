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
