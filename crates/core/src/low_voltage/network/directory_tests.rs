use super::directory::{Kind, directory};
use crate::engine::Session;
use serde_json::json;

#[test]
fn network_directory_keeps_line_identity_and_counts_shared_objects_once() {
    let mut s = Session::new();
    let r=s.script(r#"
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[2500,0]}
@c = component {"family":"Smoke Detector","at":[4000,0]}
modify {"id":"@a","systems":["sps","soue_light","ots"]}
@tray = cable_carrier {"points":[[0,500],[4000,500]]}
@wire = wire {"in_carrier":"@tray.ids.0","system":"sps"}
@other = wire {"in_carrier":"@tray.ids.0","system":"soue_light"}
@free = wire {"points":[[0,500],[4000,500]]}
electrical_line {"source":"@a","devices":["@b"],"branches":[{"from":"@b","devices":["@c"]}],"profile":"sps","ring_to":"@a","segments":["@wire.ids.0"]}
electrical_line {"source":"@a","devices":["@c"],"profile":"soue_light","segments":["@other.ids.0"]}
"#).unwrap();
    let id = |i: usize| r[i]["id"].as_u64().unwrap();
    let run = |i: usize| r[i]["ids"][0].as_u64().unwrap();
    let tree = directory(&s.model);
    assert_eq!(tree.ids().len(), 7);
    let system = |name: &str| tree.children.iter().find(|n| n.kind == Kind::System(name.into())).unwrap();
    let ring = &system("sps").children[0];
    assert_eq!(ring.ids(), [id(0), id(1), id(2), run(4), run(5)].into());
    assert_eq!(ring.children.iter().find(|n| matches!(n.kind, Kind::Branch(_))).unwrap().ids(), [id(1), id(2)].into());
    assert_eq!(system("soue_light").ids(), [id(0), id(2), run(4), run(6)].into());
    assert_eq!(system("ots").ids(), [id(0)].into());
    assert_eq!(system("").ids(), [run(7)].into());
    s.execute("electrical_line_edit", &json!({"id":id(9),"devices":[id(1)]})).unwrap();
    assert_ne!(directory(&s.model), tree);
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(directory(&s.model), tree);
}

#[test]
fn network_directory_follows_automatic_port_lines_and_multisegment_routes() {
    let mut s = Session::new();
    let r=s.script(r#"
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[2500,1000]}
@out = electrical_terminal {"device":"@a","name":"АЛС","system":"sps","purpose":"als","output":true}
@in = electrical_terminal {"device":"@b","name":"IN","system":"sps","purpose":"als","output":false}
wire {"points":[[0,0],[2500,0],[2500,1000]],"offset":0,"start_connection":{"device":"@a","terminal":"@out","point":[0,0,0]},"end_connection":{"device":"@b","terminal":"@in","point":[0,0,0]}}
"#).unwrap();
    let tree = directory(&s.model);
    let line = &tree.children[0].children[0];
    assert!(matches!(line.kind, Kind::Line(_)));
    assert_eq!(line.ids().len(), 4);
    s.execute("delete", &json!({"ids":r[4]["ids"]})).unwrap();
    assert_eq!(directory(&s.model).ids().len(), 2);
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(directory(&s.model), tree);
}

#[test]
fn camera_data_line_appears_in_both_systems_until_disconnected() {
    let mut s = Session::new();
    let r = s
        .script(
            r#"
@cam = component {"family":"Camera","at":[0,0]}
@sw = component {"family":"Network Switch","at":[2000,0]}
modify {"id":"@cam","systems":["sot"]}
sks_connect {"from":{"device":"@cam"},"to":{"device":"@sw","port":4}}
"#,
        )
        .unwrap();
    let line = r[3]["id"].as_u64().unwrap();
    let tree = directory(&s.model);
    for key in ["sot", "sks"] {
        let system = tree.children.iter().find(|n| n.kind == Kind::System(key.into())).unwrap();
        assert_eq!(system.children[0].kind, Kind::Line(line));
        assert!(!system.children.iter().any(|n| n.kind == Kind::Unlinked && n.ids().contains(&r[0]["id"].as_u64().unwrap())));
    }
    s.execute("delete", &json!({"id":line})).unwrap();
    assert!(directory(&s.model).children.iter().any(|n| n.kind == Kind::System("sot".into()) && n.children[0].kind == Kind::Unlinked));
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(directory(&s.model), tree);
}
