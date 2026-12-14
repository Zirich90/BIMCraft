use super::*;

fn run(s: &mut Session, cmd: &str, p: Value) -> Value {
    s.execute(cmd, &p).unwrap_or_else(|err| panic!("{cmd}: {err}"))
}

fn device(s: &mut Session, family: &str, x: u32) -> Id {
    serde_json::from_value(run(s, "component", json!({"family":family,"at":[x,0]}))["id"].clone()).unwrap()
}

fn line(s: &mut Session, params: Value) -> Id {
    serde_json::from_value(run(s, "electrical_line", params)["id"].clone()).unwrap()
}

#[test]
fn sps_address_capacity_and_traversal() {
    let mut s = Session::new();
    let head = device(&mut s, "Fire Alarm Panel", 0);
    let a = device(&mut s, "Smoke Detector", 1000);
    let b = device(&mut s, "Heat Detector", 2000);
    let spur = device(&mut s, "Manual Call Point", 3000);
    let line = line(
        &mut s,
        json!({"profile":"sps","source":head,"devices":[a,b],"ring_to":head,
        "branches":[{"from":a,"devices":[spur]}]}),
    );
    let isolated = device(&mut s, "Smoke Detector", 4000);
    let isolated = s.model.guid(isolated);
    if let Some(Element::ElectricalLine(line)) = s.model_mut().elements.get_mut(line) {
        line.isolators.push(isolated);
    }
    let before = s.model.clone();
    let mut req = json!({"id":line,"settings":{"first":1,"last":8,"reserved":[[2,2],[4,5]],"locks":[{"device":b,"address":1}]}});
    let report = run(&mut s, COMMAND_ID, req.clone());
    assert_eq!(report["rows"].as_array().unwrap().iter().map(|r| &r["id"]).collect::<Vec<_>>(), vec![&json!(a), &json!(spur), &json!(b)]);
    assert_eq!(report["rows"][0]["after"], 3);
    assert_eq!(report["rows"][1]["after"], 6);
    assert_eq!(report["rows"][2]["after"], 1);
    assert_eq!(report["capacity"], json!({"used":3,"free":2,"reserved":3,"deficit":0}));
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
    req["apply"] = true.into();
    assert_eq!(run(&mut s, COMMAND_ID, req), report);
    let mut short = json!({"id":line,"settings":{"first":1,"last":4,"reserved":[[2,3]]}});
    let report = run(&mut s, COMMAND_ID, short.clone());
    assert_eq!(report["capacity"], json!({"used":2,"free":0,"reserved":2,"deficit":1}));
    assert!(report["rows"][2]["after"].is_null());
    short["apply"] = true.into();
    let assigned = s.model.clone();
    assert!(s.execute(COMMAND_ID, &short).unwrap_err().contains("1 more"));
    for settings in [
        json!({"first":0}),
        json!({"last":MAX_ADDRESS+1}),
        json!({"first":2,"last":1}),
        json!({"first":1,"last":10,"reserved":[[4,7],[7,8]]}),
        json!({"first":1,"last":10,"reserved":[[0,3]]}),
        json!({"first":1,"last":10,"reserved":[[2,5]],"locks":[{"device":a,"address":3}]}),
        json!({"locks":[{"device":a,"address":1},{"device":b,"address":1}]}),
        json!({"locks":[{"device":head,"address":1}]}),
    ] {
        assert!(s.execute(COMMAND_ID, &json!({"id":line,"settings":settings,"apply":true})).is_err());
    }
    assert!(std::sync::Arc::ptr_eq(&assigned, &s.model));
    run(&mut s, "undo", json!({}));
    assert_eq!(s.model.as_ref(), before.as_ref());
    let max = run(&mut s, COMMAND_ID, json!({"id":line,"settings":{"last":MAX_ADDRESS,"reserved":[[1,MAX_ADDRESS-2]]}}));
    assert_eq!(max["rows"][0]["after"], MAX_ADDRESS - 1);
    assert_eq!(max["rows"][1]["after"], MAX_ADDRESS);
    assert_eq!(max["capacity"]["deficit"], 1);
}

#[test]
fn sps_address_primary_line_marking_reopen_and_disconnect() {
    let mut s = Session::new();
    let h = device(&mut s, "Fire Alarm Panel", 0);
    let a = device(&mut s, "Smoke Detector", 1000);
    let b = device(&mut s, "Smoke Detector", 2000);
    let x = line(&mut s, json!({"profile":"sps","source":h,"devices":[a,b]}));
    let y = line(&mut s, json!({"profile":"sps","source":h,"devices":[b,a]}));
    let unassigned = run(&mut s, "equipment_marking", json!({"ids":[a],"address":null,"mark":"{addr:03}"}));
    assert_eq!(unassigned["rows"][0]["network"]["line"], x);
    assert_eq!(unassigned["rows"][0]["mark"]["skipped"], "no_line_address");
    let guid = s.model.guid(a);
    run(&mut s, COMMAND_ID, json!({"id":x,"apply":true,"settings":{"first":10,"primary":[a]}}));
    run(&mut s, COMMAND_ID, json!({"id":y,"apply":true,"settings":{"first":20,"primary":[guid],"locks":[{"device":b,"address":20}]}}));
    let scoped = |line| json!({"order":"network","route":{"source":h,"line":line},"mode":"replace","address":null,"mark":"L{line}-{addr}"});
    let other = run(&mut s, "equipment_marking", scoped(x));
    assert_eq!(other["rows"][1]["primary"], y);
    assert!(other["rows"][1]["mark"]["after"].is_null());
    let main = run(&mut s, "equipment_marking", scoped(y));
    assert_eq!(main["rows"][1]["locked_address"], 20);
    assert_eq!(main["rows"][2]["mark"]["after"], format!("L{y}-21"));
    let report = run(&mut s, COMMAND_ID, json!({"id":x}));
    assert!(!report["rows"][0]["primary"].as_bool().unwrap());
    let marking = json!({"ids":[a],"address":null,"mark":"L{line}-{pos:02}-{addr:03}"});
    let mark = run(&mut s, "equipment_marking", marking.clone());
    assert_eq!(mark["rows"][0]["mark"]["after"], format!("L{y}-03-021"));
    assert_eq!(mark["rows"][0]["network"]["line"], y);
    assert_eq!(mark["rows"][0]["network"]["position"], 3);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("addresses.bimc");
    run(&mut s, "save", json!({"path":path}));
    let mut reopened = Session::new();
    run(&mut reopened, "open", json!({"path":path}));
    assert_eq!(run(&mut reopened, "equipment_marking", marking.clone()), mark);
    run(&mut reopened, "electrical_line_edit", json!({"id":y,"devices":[b]}));
    let fallback = run(&mut reopened, "equipment_marking", marking.clone());
    assert_eq!(fallback["rows"][0]["mark"]["after"], format!("L{x}-02-010"));
    run(&mut reopened, "delete", json!({"id":x}));
    let missing = run(&mut reopened, "equipment_marking", marking);
    assert_eq!(missing["rows"][0]["mark"]["skipped"], "no_network");
    run(&mut reopened, "delete", json!({"id":b}));
    let empty = run(&mut reopened, COMMAND_ID, json!({"id":y}));
    assert_eq!(empty["rows"], json!([]));
    assert_eq!(empty["settings"], json!({"first":20,"last":127}));
    assert!(super::line(&reopened.model, y).unwrap().addressing.as_ref().unwrap().assigned.is_empty());
}
