use crate::engine::Session;
use serde_json::{Value, json};
fn run(s: &mut Session, c: &str, p: Value) -> Value {
    s.execute(c, &p).unwrap_or_else(|e| panic!("{c}: {e}"))
}
fn setup() -> (Session, Value, Value) {
    let mut s = Session::new();
    let wall = run(&mut s, "wall", json!({"points":[[0,0],[6000,0]],"height":3000}))["ids"][0].clone();
    let h =
        run(&mut s, "cable_carrier", json!({"points":[[3000,-2400],[3000,2400]],"offset":1800,"type":"Tray 100 x 50"}))["ids"][0].clone();
    run(&mut s, "wire", json!({"in_carrier":h,"system":"sps"}));
    (s, wall, h)
}
#[test]
fn passage_default_ar_reroute_materials_and_undo() {
    let (mut s, wall, h) = setup();
    let before = s.model.clone();
    let p = run(&mut s, "passage", json!({"route":h,"host":wall,"insert":"Гильза","seal":"Огнеза","width":500,"height":400}));
    assert_eq!(p["album"], "АР");
    assert_eq!(p["installer"], "ИОС5");
    assert_eq!(run(&mut s, "carrier_clashes", json!({}))["hits"], json!([]));
    let edit = run(&mut s, "carrier_edit", json!({"ids":[h],"by":[0,0],"clearance":50,"bypass":true}));
    assert_eq!(edit["ids"], json!([h]));
    let edited = run(&mut s, "passage", json!({"mark":p["mark"],"album":"КР"}));
    assert_eq!(edited["installer"], "ИОС5");
    assert_eq!(run(&mut s, "passage_schedule", json!({"album":"КР"}))["rows"].as_array().unwrap().len(), 1);
    let spec = run(&mut s, "electrical_specification", json!({}));
    assert_eq!(spec["items"].as_array().unwrap().iter().filter(|r| r["album"] == "ИОС5").count(), 2);
    let (loaded, omitted) = crate::model::Model::read(&s.model.to_json().unwrap()).unwrap();
    assert!(omitted.is_empty());
    assert_eq!(loaded.passages, s.model.passages);
    run(&mut s, "undo", json!({}));
    assert_eq!(s.model.passages[0].album, "АР");
    while !s.model.passages.is_empty() {
        run(&mut s, "undo", json!({}));
    }
    assert_eq!(before, s.model);
}
#[test]
fn passage_request_approval_share_and_denial() {
    let (mut s, wall, h) = setup();
    let p = run(
        &mut s,
        "passage",
        json!({"route":h,"host":wall,"action":"request","width":600,"height":400,"fire":true,"rating":"EI 60","seal":"Огнеза","allowed":["sps"]}),
    );
    assert!(!run(&mut s, "carrier_clashes", json!({}))["hits"].as_array().unwrap().is_empty());
    assert!(s.execute("passage", &json!({"mark":p["mark"],"action":"approve"})).is_err());
    run(&mut s, "passage", json!({"mark":p["mark"],"action":"approve","reference":"АР-17"}));
    let w = run(&mut s, "wire", json!({"points":[[3150,-2000],[3150,2000]],"offset":1800,"system":"sps"}))["ids"][0].clone();
    let shared = run(&mut s, "passage", json!({"mark":p["mark"],"action":"reuse","route":w}));
    assert_eq!(shared["routes"].as_array().unwrap().len(), 2);
    let other = run(&mut s, "wire", json!({"points":[[3200,-2000],[3200,2000]],"offset":1800,"system":"sot"}))["ids"][0].clone();
    let before = s.model.clone();
    assert!(s.execute("passage", &json!({"mark":p["mark"],"action":"reuse","route":other})).is_err());
    assert_eq!(s.model, before);
}
#[test]
fn passage_floor_round_and_blocked_wall() {
    let (mut s, wall, h) = setup();
    run(&mut s, "passage", json!({"route":h,"host":wall,"action":"block"}));
    assert!(s.execute("passage", &json!({"route":h,"host":wall})).is_err());
    let f = run(&mut s, "floor", json!({"boundary":[[0,0],[5000,0],[5000,5000],[0,5000]],"offset":3000,"structural":true}))["id"].clone();
    let w =
        run(&mut s, "wire", json!({"points":[[1000,1000],[1000,1000]],"offset":2000,"end_offset":4000,"system":"sps"}))["ids"][0].clone();
    assert!(s.execute("passage", &json!({"route":w,"host":f})).is_err());
    let cut = run(&mut s, "passage", json!({"route":w,"host":f,"shape":"round","width":160,"reference":"КР-12"}));
    assert_eq!(cut["width"], cut["height"]);
    assert_eq!(cut["status"], "approved");
}

#[test]
fn passage_reserve_and_unregistered_cut_are_checked_before_mutation() {
    let (mut s, wall, h) = setup();
    let before = s.model.clone();
    assert!(s.execute("passage", &json!({"route":h,"host":wall,"width":110,"height":60,"reserve":40})).is_err());
    assert_eq!(before, s.model);
    run(
        &mut s,
        "family",
        json!({"name":"Opening","category":"generic","types":{"A":{}},"options":{"work_plane_based":true,"always_vertical":false},"forms":[{"void":true,"profile":[[-250,-250],[250,-250],[250,250],[-250,250]],"from":-400,"to":10},{"profile":[[-270,250],[270,250],[270,265],[-270,265]],"to":20}]}),
    );
    run(&mut s, "component", json!({"family":"Opening","at":[3000,100,1800],"host":{"face":{"element":wall,"face":"exterior"}}}));
    let count = s.model.elements.len();
    assert!(s.execute("passage", &json!({"route":h,"host":wall})).is_err());
    let adopted = run(&mut s, "passage", json!({"action":"adopt","route":h,"host":wall}));
    assert_eq!(adopted["adopted"], true);
    run(&mut s, "passage", json!({"action":"remove","mark":adopted["mark"]}));
    assert_eq!(s.model.elements.len(), count);
    assert_eq!(run(&mut s, "carrier_clashes", json!({}))["hits"], json!([]));
}

fn product(article: &str, width: f64, ei: u32) -> Value {
    json!({"article":article,"insert":"Гильза","seal":"Состав","source":"Учебная карта 01","host":"wall","shape":"rect","width":width,"height":150,"clear_width":width-20.,"clear_height":100,"max_fill":40,"ei":ei,"systems":["СПС"],"min_depth":100,"max_depth":300})
}

#[test]
fn passage_auto_filters_and_keeps_selected_product() {
    let (mut s, wall, h) = setup();
    let mut bad = product("A", 160., 90);
    bad["systems"] = json!(["СКУД"]);
    run(
        &mut s,
        "passage_catalogue",
        json!({"products":[bad,product("B",160.,30),product("C",140.,90),product("D",200.,90),product("E",170.,60)]}),
    );
    let before = s.model.clone();
    let input = json!({"host":wall,"route":h,"rating":"EI 60","auto":true});
    assert!(s.execute("passage", &input).is_err());
    assert_eq!(s.model, before);
    let row = run(&mut s, "passage", json!({"host":wall,"route":h,"rating":"EI 60","auto":true,"action":"request"}));
    assert_eq!(row["product"]["article"], "E");
    assert_eq!(row["width"], 170.);
    assert_eq!(row["album"], "АР");
    assert_eq!(row["opening"], Value::Null);
    let mark = &row["mark"];
    run(&mut s, "passage", json!({"mark":mark,"action":"approve","reference":"АР-17"}));
    let report = run(&mut s, "passage_schedule", json!({}));
    assert!((report["rows"][0]["fill_percent"].as_f64().unwrap() - 100. / 3.).abs() < 0.01);
    assert_eq!(report["materials"][0]["album"], "ИОС5");
    assert!(s.execute("passage", &json!({"mark":mark,"reserve":75})).is_err());
    let (m, unknown) = crate::model::Model::read(&s.model.to_json().unwrap()).unwrap();
    assert!(unknown.is_empty());
    assert_eq!(m.passages, s.model.passages);
    assert_eq!(m.passage_products, s.model.passage_products);
    run(&mut s, "passage_catalogue", json!({"products":[]}));
    assert_eq!(s.model.passages[0].product.as_ref().unwrap().article, "E");
}
#[test]
fn passage_auto_refuses_unproven_fire_and_mixed_systems() {
    let (mut s, wall, h) = setup();
    run(&mut s, "passage_catalogue", json!({"products":[product("T",500.,90)]}));
    for rating in ["", "EI 120", "EI 30x"] {
        assert!(s.execute("passage", &json!({"host":wall,"route":h,"auto":true,"fire":true,"rating":rating,"reference":"АР"})).is_err());
    }
    assert!(s.model.passages.is_empty());
    let p = run(&mut s, "passage", json!({"host":wall,"route":h,"auto":true,"reference":"АР","allowed":["sps","sot"]}));
    let wire = run(&mut s, "wire", json!({"points":[[3150,-2100],[3150,2100]],"offset":1800,"system":"sot"}))["ids"][0].clone();
    assert!(s.execute("passage", &json!({"action":"reuse","route":wire,"mark":p["mark"]})).is_err());
    assert_eq!(s.model.passages[0].routes.len(), 1);
}

#[test]
fn planned_sleeve_is_owned_by_the_network_and_counted_once_in_both_workbooks() {
    let (mut s, wall, tray) = setup();
    run(&mut s, "wire", json!({"system":"sps","in_carrier":tray}));
    let request = run(
        &mut s,
        "passage",
        json!({"host":wall,"route":tray,"action":"request","installer":"ИОС1","insert":"Гильза D110","seal":"Состав","width":500,"height":400}),
    );
    assert_eq!(request["album"], "АР");
    let mark = &request["mark"];
    let dir = tempfile::tempdir().unwrap();
    for command in ["spec_export", "electrical_specification"] {
        let path = dir.path().join(format!("{command}.ods"));
        let spec = run(&mut s, command, json!({"path":path}));
        let work = spec["work"].as_array().unwrap();
        assert_eq!(work.len(), 2);
        assert_eq!(work[0]["album"], "ИОС1");
        assert_eq!(work[0]["quantity"], 1);
        assert_eq!(work[0]["mark"], *mark);
        let xml = &crate::xlsx::unzip(&std::fs::read(path).unwrap())["content.xml"];
        let vor = xml.split_once("table:name=\"ВОР\"").unwrap().1;
        assert_eq!(vor.matches("Монтаж закладной").count(), 1);
        assert_eq!(vor.matches("Заделка проходки").count(), 1);
        assert!(vor.contains("ИОС1") && vor.contains("Гильза D110") && vor.contains("Задание"));
    }
    let spec = run(&mut s, "electrical_specification", json!({"system":"sps"}));
    let row = spec["items"].as_array().unwrap().iter().find(|v| v["name"] == "Гильза D110").unwrap();
    assert_eq!(row["elements"], json!([tray]));
    assert_eq!(row["group"], "Противопожарные системы");
    assert_eq!(row["album"], "ИОС1");
    assert_eq!(run(&mut s, "electrical_specification", json!({"system":"sot"}))["work"], json!([]));
    assert_eq!(run(&mut s, "passage_schedule", json!({"album":"АР"}))["materials"], json!([]));
    assert_eq!(run(&mut s, "passage_schedule", json!({"album":"ИОС1"}))["materials"].as_array().unwrap().len(), 2);
    run(&mut s, "passage", json!({"mark":mark,"action":"block"}));
    assert_eq!(run(&mut s, "electrical_specification", json!({}))["work"], json!([]));
    run(&mut s, "undo", json!({}));
    run(&mut s, "passage", json!({"mark":mark,"action":"approve","reference":"АР-12"}));
    let after = run(&mut s, "electrical_specification", json!({}));
    assert_eq!(after["work"].as_array().unwrap().len(), 2);
    assert_eq!(after["work"][0]["status"], "Согласовано");
}
