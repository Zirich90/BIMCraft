use super::group::*;
use crate::{
    engine::Session,
    low_voltage::{network::directory::directory, systems::System},
    model::{Element, Model},
};
use serde_json::json;

#[test]
fn group_edit_round_trip_and_one_undo_keep_routes_and_primary_accounting() {
    let mut s = Session::new();
    let r = s
        .script(
            r#"
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[1000,0]}
modify {"id":"@a","systems":["sps","ots"]}
@tray = cable_carrier {"points":[[0,500],[4000,500]]}
@wire = wire {"in_carrier":"@tray.ids.0","system":"sps","cable":"A"}
wire {"in_carrier":"@tray.ids.0","system":"soue_light","cable":"B"}
electrical_line {"source":"@a","devices":["@b"],"profile":"sps","segments":["@wire.ids.0"]}
"#,
        )
        .unwrap();
    let a = r[0]["id"].as_u64().unwrap();
    let w = r[4]["ids"][0].as_u64().unwrap();
    let before = s.model.clone();
    let group = Group::new(&before, &directory(&before).ids().into_iter().chain([a, w]).collect::<Vec<_>>());
    assert_eq!((group.devices.len(), group.cables.len(), group.skipped), (2, 2, 1));
    let mut edit = Changes { note: Some("Check".into()), primary: Some(System::Sps), reserve: Some(12.), ..Default::default() };
    edit.system = Some(System::Ots);
    assert!(group.preview(&before, &edit).unwrap_err().contains(&format!("#{w}")));
    edit.system = None;
    let commands = group.preview(&before, &edit).unwrap().commands;
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
    let steps = s.history().len();
    s.transaction("Group", |s| {
        for (cmd, p) in commands {
            s.execute(cmd, &p)?;
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(s.history().len(), steps + 1);
    let opened = Model::from_json(&s.model.to_json().unwrap()).unwrap();
    assert_eq!(directory(&opened), directory(&s.model));
    assert!(matches!(opened.elements.get(a),Some(Element::Component(c)) if c.systems==[System::Sps,System::Ots]));
    for id in group.devices.iter().chain(&group.segments) {
        assert_eq!(opened.elements.get(*id).unwrap().params().unwrap()[NOTE], "Check");
        assert_eq!(opened.guid(*id), before.guid(*id));
    }
    for id in group.cables {
        assert!(
            matches!((opened.elements.get(id),before.elements.get(id)),(Some(Element::Wire(n)),Some(Element::Wire(o))) if n.reserve==12. && n.cable==o.cable && n.system==o.system && n.carrier==o.carrier)
        );
    }
    for (system, count) in [("sps", 1), ("ots", 0)] {
        let spec = s.execute("electrical_specification", &json!({"system":system})).unwrap();
        let ids = spec["elements"].as_array().unwrap().iter().flat_map(|row| row.as_array().unwrap());
        assert_eq!(ids.filter(|id| id.as_u64() == Some(a)).count(), count);
    }
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.model.to_json().unwrap(), before.to_json().unwrap());
}

#[test]
fn group_edit_checks_remote_terminal_when_only_last_segment_is_selected() {
    let mut s = Session::new();
    let r = s
        .script(
            r#"
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@out = electrical_terminal {"device":"@a","name":"OUT","system":"sps","purpose":"als","output":true}
wire {"points":[[0,0],[2500,0],[2500,1000]],"system":"sps","offset":0,"start_connection":{"device":"@a","terminal":"@out","point":[0,0,0]}}
"#,
        )
        .unwrap();
    let group = Group::new(&s.model, &[r[2]["ids"][1].as_u64().unwrap()]);
    assert_eq!((group.cables.len(), group.segments.len()), (1, 2));
    let err = group.preview(&s.model, &Changes { system: Some(System::Ots), ..Default::default() }).unwrap_err();
    assert!(err.contains("OUT") && err.contains('#'), "{err}");
    assert!(group.preview(&s.model, &Changes { reserve: Some(101.), ..Default::default() }).is_err());
}
