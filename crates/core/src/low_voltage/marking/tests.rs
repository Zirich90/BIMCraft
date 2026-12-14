use super::*;
use crate::engine::Session;

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.execute(command, &params).unwrap_or_else(|err| panic!("{command}: {err}"))
}

fn device(s: &mut Session, family: &str, at: i32) -> Id {
    serde_json::from_value(run(s, "component", json!({"family": family, "at":[at,1000]}))["id"].clone()).unwrap()
}

fn parameter(s: &mut Session, name: &str, kind: &str) {
    run(s, "parameter", json!({"name":name,"kind":kind,"categories":["component"]}));
}

fn preview(s: &mut Session, params: Value) -> Value {
    run(s, COMMAND_ID, params)
}

#[test]
fn equipment_marking_preserves_manual_values_skips_occupied_and_is_undoable() {
    let mut s = Session::new();
    let a = device(&mut s, "Camera", 1000);
    let b = device(&mut s, "Camera", 2000);
    let c = device(&mut s, "Camera", 3000);
    let chair = device(&mut s, "Chair", 4000);
    parameter(&mut s, MARK, "text");
    run(&mut s, "modify", json!({"id":a,"params":{(MARK):"  cam-007 "}}));
    let t = run(&mut s, "electrical_terminal", json!({"device":b,"name":"Alarm","address":"07"}));
    let original = s.model.clone();
    let mut request = json!({"ids":[c,b],"mark":"{kind}-{n:03}","address":"{system}/{n}","start":7});
    let p = preview(&mut s, request.clone());
    assert!(std::sync::Arc::ptr_eq(&original, &s.model));
    assert_eq!(p["rows"][0]["id"], b);
    assert_eq!(p["rows"][0]["mark"]["after"], "CAM-008");
    assert_eq!(p["rows"][1]["mark"]["after"], "CAM-009");
    assert_eq!(p["rows"][0]["address"]["after"], "SOT/7");
    assert_eq!(preview(&mut s, json!({}))["rows"].as_array().unwrap().len(), 3);
    assert!(s.execute(COMMAND_ID, &json!({"ids":[chair],"apply":true})).is_err());
    request["apply"] = json!(true);
    assert_eq!(run(&mut s, COMMAND_ID, request.clone()), p);
    let saved = s.model.clone();
    assert_eq!(run(&mut s, COMMAND_ID, request)["changed"], 0);
    assert!(std::sync::Arc::ptr_eq(&saved, &s.model));
    let Some(Element::Component(c)) = s.model.elements.get(a) else { panic!("missing camera") };
    assert_eq!(c.params[MARK], "  cam-007 ");
    let terminal = serde_json::from_value::<Id>(t["id"].clone()).unwrap();
    assert!(matches!(s.model.elements.get(terminal),Some(Element::ElectricalTerminal(t)) if t.address=="07"));
    assert!(s.model.parameters.contains_key(ADDRESS));
    run(&mut s, "undo", json!({}));
    assert_eq!(s.model.as_ref(), original.as_ref());
}

#[test]
fn equipment_marking_flags_project_duplicates_repairs_only_selected_and_reopens() {
    let mut s = Session::new();
    let a = device(&mut s, "Camera", 1000);
    let b = device(&mut s, "Camera", 2000);
    let c = device(&mut s, "Camera", 3000);
    parameter(&mut s, MARK, "text");
    parameter(&mut s, ADDRESS, "text");
    run(&mut s, "modify", json!({"ids":[a,b,c],"params":{(MARK):"DUP-1",(ADDRESS):"A-1"}}));
    let checked = preview(&mut s, json!({"ids":[a,b],"address":null,"mark":"DUP-{n}"}));
    assert_eq!(checked["changed"], 0);
    assert_eq!(checked["duplicates"][0]["ids"], json!([a, b, c]));
    assert_eq!(checked["duplicates"][1]["ids"], json!([a, b, c]));
    let repaired = run(&mut s, COMMAND_ID, json!({"ids":[b,a],"address":null,"mark":"DUP-{n}","mode":"repair","apply":true}));
    assert_eq!(repaired["changed"], 2);
    assert_eq!(repaired["rows"][0]["mark"]["after"], "DUP-2");
    assert_eq!(repaired["rows"][1]["mark"]["after"], "DUP-3");
    assert_eq!(repaired["rows"][0]["address"]["after"], "A-1");
    assert_eq!(repaired["duplicates"][0]["remaining"], json!([a, b, c]));
    assert_eq!(repaired["duplicates"][1]["remaining"], json!([]));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("marks.bimc");
    run(&mut s, "save", json!({"path":path}));
    let mut reopened = Session::new();
    run(&mut reopened, "open", json!({"path":path}));
    let audit = preview(&mut reopened, json!({"ids":[a,b,c],"mode":"repair","address":null,"mark":"DUP-{n}"}));
    assert_eq!(audit["changed"], 0);
    assert_eq!(audit["rows"][2]["mark"]["before"], "DUP-1");
    assert_eq!(audit["duplicates"].as_array().unwrap().len(), 1);
}

#[test]
fn equipment_marking_rejects_invalid_templates_and_incompatible_fields_atomically() {
    let mut s = Session::new();
    device(&mut s, "Camera", 1000);
    parameter(&mut s, ADDRESS, "integer");
    let before = s.model.clone();
    for invalid in [
        json!({"mark":"fixed"}),
        json!({"mark":"{n}-{n}"}),
        json!({"mark":"{unknown}-{n}"}),
        json!({"mark":"{n:012}"}),
        json!({"mark":"{line}-{pos:00}"}),
        json!({"mark":"{n}}"}),
        json!({"start":0}),
        json!({"order":"creation"}),
        json!({"ids":[]}),
        json!({"mark":null,"address":null}),
        json!({}),
    ] {
        let mut p = invalid;
        p["apply"] = json!(true);
        assert!(s.execute(COMMAND_ID, &p).is_err(), "{p}");
        assert!(std::sync::Arc::ptr_eq(&before, &s.model));
    }
}

#[test]
fn equipment_marking_replace_is_repeatable_and_rejects_exhaustion_before_writing() {
    let mut s = Session::new();
    let a = device(&mut s, "Camera", 1000);
    let b = device(&mut s, "Camera", 2000);
    let set = |s: &mut Session, ids: &[Id], start| {
        s.execute(COMMAND_ID, &json!({"ids": ids, "mark":"{kind}-{n}", "address":null, "start":start, "mode":"replace","apply":true}))
    };
    let selected = [a, b];
    let before = s.model.clone();
    assert!(set(&mut s, &selected, MAX_START).is_err());
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
    assert_eq!(set(&mut s, &selected, 9).unwrap()["changed"], 2);
    let repeat = set(&mut s, &[b, a], 9).unwrap();
    assert_eq!(repeat["changed"], 0);
    assert_eq!(repeat["rows"][0]["mark"]["before"], "CAM-9");
    assert_eq!(repeat["rows"][1]["mark"]["before"], "CAM-10");
    assert!(!s.model.parameters.contains_key(ADDRESS));
    run(&mut s, "undo", json!({}));
    assert_eq!(s.model.as_ref(), before.as_ref());
}

#[test]
fn equipment_marking_follows_ring_branches_and_reconnection_without_changing_full_positions() {
    let mut s = Session::new();
    let last = device(&mut s, "Smoke Detector", 4000);
    let branch = device(&mut s, "Smoke Detector", 3000);
    let first = device(&mut s, "Smoke Detector", 2000);
    let source = device(&mut s, "Fire Alarm Panel", 1000);
    let offline = device(&mut s, "Smoke Detector", 5000);
    let line = run(
        &mut s,
        "electrical_line",
        json!({"source":source,"devices":[first,last],"branches":[{"from":first,"devices":[branch]}],"ring_to":source,"profile":"sps"}),
    )["id"]
        .clone();
    run(&mut s, "electrical_line", json!({"source":source,"devices":[last],"profile":"sps"}));
    let mut req = json!({"ids":[last,offline,branch,last],"order":"network","mark":"SD-{n}","address":"{line}-{pos}-{n}","start":7});
    let checked = preview(&mut s, req.clone());
    assert_eq!(checked["rows"][0]["id"], branch);
    assert_eq!(checked["rows"][1]["id"], last);
    assert_eq!(checked["rows"][2]["id"], offline);
    assert_eq!(checked["rows"][0]["mark"]["after"], "SD-7");
    assert_eq!(checked["rows"][0]["network"]["position"], 3);
    assert_eq!(checked["rows"][1]["network"]["position"], 4);
    assert_eq!(checked["rows"][1]["network"]["line"], line);
    assert_eq!(checked["rows"][2]["address"]["skipped"], "no_network");
    assert!(checked["rows"][2]["address"]["after"].is_null());
    req["apply"] = json!(true);
    assert_eq!(preview(&mut s, req.clone()), checked);
    run(&mut s, "undo", json!({}));
    req["apply"] = json!(false);
    assert_eq!(preview(&mut s, req.clone()), checked);
    run(&mut s, "electrical_line_edit", json!({"id":line,"devices":[last,first],"branches":[{"from":first,"devices":[branch]}]}));
    let changed = preview(&mut s, req.clone());
    assert_eq!(changed["rows"][0]["id"], last);
    assert_eq!(changed["rows"][0]["network"]["position"], 2);
    assert_eq!(changed["rows"][1]["network"]["position"], 4);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("topology.bimc");
    run(&mut s, "save", json!({"path":path}));
    let mut reopened = Session::new();
    run(&mut reopened, "open", json!({"path":path}));
    assert_eq!(preview(&mut reopened, req), changed);
}

#[test]
fn equipment_marking_orders_levels_numeric_rooms_and_connections_and_reserves_skipped_values() {
    let mut s = Session::new();
    let upper = run(&mut s, "level", json!({"name":"A-up","elevation":3000}))["id"].clone();
    let lower = run(&mut s, "level", json!({"name":"Z-down","elevation":-3000}))["id"].clone();
    let put = |s: &mut Session, x, level: &Value| run(s, "component", json!({"family":"Camera","at":[x,1000],"level":level}))["id"].clone();
    let above = put(&mut s, 1000, &upper);
    let ten = put(&mut s, 7400, &lower);
    let two_last = put(&mut s, 2300, &lower);
    let two_first = put(&mut s, 1800, &lower);
    let outside = put(&mut s, 15000, &lower);
    let unnumbered = put(&mut s, 11000, &lower);
    for (level, x, number) in [(&upper, 0, "2"), (&lower, 5000, "10"), (&lower, 0, "2"), (&lower, 10000, "")] {
        run(&mut s, "wall", json!({"level":level,"points":[[x,0],[x+4000,0],[x+4000,3000],[x,3000]],"closed":true}));
        run(&mut s, "room", json!({"level":level,"point":[x+500,500],"number":number,"name":"Office"}));
    }
    // Keep the unsupplied room value occupied even when Replace was requested.
    parameter(&mut s, MARK, "text");
    run(&mut s, "modify", json!({"id":outside,"params":{(MARK):"R2-1"}}));
    run(&mut s, "electrical_line", json!({"source":two_first,"devices":[two_last,ten]}));
    let p = preview(&mut s, json!({"order":"location","mode":"replace","mark":"R{room}-{n}","address":null}));
    let rows = p["rows"].as_array().unwrap();
    assert_eq!(rows.iter().map(|r| r["id"].clone()).collect::<Vec<_>>(), [two_first, two_last, ten, unnumbered, outside, above]);
    assert_eq!(rows[0]["room"]["number"], "2");
    assert_eq!(rows[0]["mark"]["after"], "R2-2");
    assert_eq!(rows[2]["mark"]["after"], "R10-1");
    assert_eq!(rows[3]["mark"]["skipped"], "room_without_number");
    assert_eq!(rows[4]["mark"]["after"], "R2-1");
    assert_eq!(rows[4]["mark"]["skipped"], "no_room");
    assert_eq!(rows[5]["level"], "A-up");
}

#[test]
fn equipment_marking_uses_switch_ports_for_sks_panel_and_direct_paths() {
    let mut s = Session::new();
    let far = device(&mut s, "Camera", 4000);
    let direct = device(&mut s, "Camera", 3000);
    let near = device(&mut s, "Camera", 2000);
    let panel = run(&mut s, "component", json!({"family":"Patch Panel","type":"24 ports","at":[0,0]}))["id"].clone();
    let switch = run(&mut s, "component", json!({"family":"Network Switch","type":"8 ports","at":[0,1000]}))["id"].clone();
    let connect = |s: &mut Session, a: Value, x, b: Value, y| {
        run(s, "sks_connect", json!({"from":{"device":a,"port":x},"to":{"device":b,"port":y}}))["id"].clone()
    };
    connect(&mut s, switch.clone(), 8, panel.clone(), 1);
    let far_line = connect(&mut s, panel.clone(), 1, json!(far), 1);
    let direct_line = connect(&mut s, switch.clone(), 3, json!(direct), 1);
    let near_line = connect(&mut s, panel.clone(), 6, json!(near), 1);
    let front = connect(&mut s, switch.clone(), 2, panel, 6);
    let req = json!({"ids":[far,near,direct],"order":"network","mark":"NET-{n}","address":"{line}-{pos}-{n}"});
    let checked = preview(&mut s, req.clone());
    let rows = checked["rows"].as_array().unwrap();
    assert_eq!(rows.iter().map(|r| r["id"].as_u64().unwrap()).collect::<Vec<_>>(), [near, direct, far]);
    for (row, line, port) in [(&rows[0], near_line, 2), (&rows[1], direct_line, 3), (&rows[2], far_line, 8)] {
        assert_eq!(row["network"]["source"], switch);
        assert_eq!(row["network"]["line"], line);
        assert_eq!(row["network"]["position"], port);
        assert_eq!(row["network"]["kind"], "port");
    }
    let reversed = preview(
        &mut s,
        json!({"order":"network","ids":[near,direct,far],"route":{"source":switch,"reverse":true},"mark":"P{pos}","address":null}),
    );
    assert_eq!(reversed["rows"][0]["id"], far);
    assert_eq!(reversed["rows"][0]["mark"]["after"], "P8");
    assert_eq!(reversed["rows"][2]["id"], near);
    run(&mut s, "delete", json!({"id":front}));
    let disconnected = preview(&mut s, req.clone());
    assert_eq!(disconnected["rows"][0]["id"], near);
    assert_eq!(disconnected["rows"][0]["network"]["position"], 6);
    assert_eq!(disconnected["rows"][0]["network"]["kind"], "patch_port");
    assert_ne!(disconnected["rows"][0]["network"]["source"], switch);
    run(&mut s, "undo", json!({}));
    assert_eq!(preview(&mut s, req), checked);
}

#[test]
fn equipment_marking_reads_workstation_templates_without_an_order() {
    let templates: Templates = serde_json::from_value(json!({"mark":"S-{n:02}","address":"{level}-{n}","start":7})).unwrap();
    assert_eq!(templates.order, Order::Id);
    assert_eq!(templates.start, 7);
    assert_eq!(templates.mark, "S-{n:02}");
}

#[test]
fn equipment_marking_uses_the_exact_position_with_or_without_padding_and_blocks_conflicts() {
    let mut s = Session::new();
    let tail = device(&mut s, "Smoke Detector", 3000);
    let first = device(&mut s, "Smoke Detector", 2000);
    let panel = device(&mut s, "Fire Alarm Panel", 1000);
    let other_panel = device(&mut s, "Fire Alarm Panel", 8000);
    let line = run(&mut s, "electrical_line", json!({"source":panel,"devices":[first,tail],"profile":"sps"}))["id"].clone();
    run(&mut s, "electrical_line", json!({"source":other_panel,"devices":[],"profile":"sps"}));
    let exact = json!({"ids":[tail],"mark":"L{line}-{pos:02}","address":"P{pos}","start":9,"order":"network"});
    let row = preview(&mut s, exact.clone())["rows"][0].clone();
    let occupied = format!("L{line}-03");
    assert_eq!(row["mark"]["after"], occupied);
    assert_eq!(row["address"]["after"], "P3");
    parameter(&mut s, MARK, "text");
    run(&mut s, "modify", json!({"id":first,"params":{(MARK):occupied.to_lowercase()}}));
    let before = s.model.clone();
    let mut request = exact;
    request["apply"] = json!(true);
    let error = s.execute(COMMAND_ID, &request).unwrap_err().to_string();
    assert!(error.contains(&occupied) && error.contains(&format!("#{tail}")) && error.contains(&format!("#{first}")), "{error}");
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
    let error =
        s.execute(COMMAND_ID, &json!({"ids":[panel,other_panel],"mark":"P{pos}","address":null,"apply":true})).unwrap_err().to_string();
    assert!(error.contains("P1") && error.contains(&format!("#{panel}")) && error.contains(&format!("#{other_panel}")), "{error}");
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
}

#[test]
fn equipment_marking_route_reverses_ring_at_source_preserves_locks_and_undo() {
    let mut s = Session::new();
    let a = device(&mut s, "Fire Alarm Panel", 0);
    let b = device(&mut s, "Smoke Detector", 1000);
    let c = device(&mut s, "Smoke Detector", 2000);
    let d = device(&mut s, "Smoke Detector", 3000);
    let line = run(
        &mut s,
        "electrical_line",
        json!({"source":a,"devices":[b,c],"branches":[{"from":b,"devices":[d]}],"ring_to":a,"profile":"sps"}),
    )["id"]
        .clone();
    run(&mut s, "electrical_line_mark", json!({"id":line,"device":b,"mark":"FIX"}));
    let before = s.model.to_json().unwrap();
    let mut req =
        json!({"route":{"source":a,"line":line,"reverse":true},"order":"network","mode":"replace","mark":"M{pos}","address":null});
    let plan = preview(&mut s, req.clone());
    assert_eq!(plan["rows"].as_array().unwrap().iter().map(|r| r["id"].as_u64().unwrap()).collect::<Vec<_>>(), [a, c, b, d]);
    assert_eq!(plan["rows"][1]["mark"]["after"], "M2");
    assert_eq!(plan["rows"][2]["locked_mark"], "FIX");
    assert!(plan["rows"][2]["mark"]["after"].is_null());
    assert_eq!(s.model.to_json().unwrap(), before);
    req["apply"] = json!(true);
    assert_eq!(preview(&mut s, req.clone()), plan);
    assert_eq!(preview(&mut s, req.clone())["changed"], 0);
    run(&mut s, "undo", json!({}));
    assert_eq!(s.model.to_json().unwrap(), before);
    req["route"]["source"] = json!(d);
    assert!(s.execute(COMMAND_ID, &req).is_err());
}
