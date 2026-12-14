use crate::engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, c: &str, p: Value) -> Value {
    s.execute(c, &p).unwrap_or_else(|e| panic!("{c}: {e}"))
}
fn kit() -> Value {
    json!({"code":"К1","version":1,"name":"Учебная ОКЛ & крепёж","target":"okl","host_type":"Tray 200 x 50","pitch_mm":1000,"cables":["КПС"],"minutes":60,"certificate":"ТЕСТ","source":"Паспорт 1","parts":[{"name":"Крепёж","article":"A1","manufacturer":"Учебный","unit":"шт.","rule":"mount","quantity":2.0},{"name":"Лента","article":"B1","unit":"м","rule":"metre","quantity":1.5}]})
}
fn tray(s: &mut Session, n: i32) -> Value {
    run(s, "cable_carrier", json!({"type":"Tray 200 x 50","points":[[0,n],[n,n]],"offset":2000}))["ids"][0].clone()
}
fn amount(s: &mut Session, article: &str) -> f64 {
    let a = run(s, "electrical_specification", json!({}));
    a["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == "assembly" && i["article"] == article)
        .map(|i| i["quantity"].as_f64().unwrap())
        .sum()
}
#[test]
fn assembly_versions_quantities_and_compatibility() {
    let mut s = Session::new();
    let a = tray(&mut s, 6000);
    let b = tray(&mut s, 3000);
    run(&mut s, "wire", json!({"in_carrier":a,"system":"sps","cable":"КПС"}));
    run(&mut s, "wire", json!({"in_carrier":b,"system":"sps","cable":"Другой"}));
    run(&mut s, "assembly_save", kit());
    let before = s.model.clone();
    assert!(s.execute("assembly_apply", &json!({"key":"К1@1","ids":[a,b]})).is_err());
    assert_eq!(before, s.model);
    run(&mut s, "assembly_apply", json!({"key":"К1@1","ids":[a]}));
    assert_eq!(amount(&mut s, "B1"), 9.);
    assert_eq!(amount(&mut s, "A1"), 14.);
    let r = run(&mut s, "electrical_specification", json!({}));
    assert!(r["items"].as_array().unwrap().iter().any(|i| i["section"].as_str().unwrap().contains("ТЕСТ")));
    assert!(!r["items"].as_array().unwrap().iter().any(|i| i["kind"] == "rail" && i["elements"].as_array().unwrap().contains(&a)));
    let mut k = kit();
    k["parts"][1]["quantity"] = json!(2.);
    assert!(s.execute("assembly_save", &k).is_err());
    k["version"] = json!(2);
    run(&mut s, "assembly_save", k);
    assert_eq!(amount(&mut s, "B1"), 9.);
    run(&mut s, "assembly_apply", json!({"key":"К1@2","ids":[a]}));
    assert_eq!(amount(&mut s, "B1"), 12.);
    run(&mut s, "undo", json!({}));
    assert_eq!(amount(&mut s, "B1"), 9.);
    let (reopened, unknown) = crate::model::Model::read(&s.model.to_json().unwrap()).unwrap();
    assert!(unknown.is_empty());
    assert_eq!(reopened.assemblies, s.model.assemblies);
    run(&mut s, "assembly_apply", json!({"key":null,"ids":[a]}));
    assert_eq!(amount(&mut s, "B1"), 0.);
}
#[test]
fn assembly_ods_round_trip_conflict_and_foreign_document() {
    let mut s = Session::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Монтаж.ods");
    run(&mut s, "assembly_save", kit());
    run(&mut s, "assembly_export", json!({"path":path}));
    let bytes = std::fs::read(&path).unwrap();
    let mut other = Session::new();
    run(&mut other, "assembly_import", json!({"path":path}));
    assert_eq!(s.model.assemblies, other.model.assemblies);
    let mut k = kit();
    k["version"] = json!(2);
    run(&mut s, "assembly_save", k.clone());
    run(&mut s, "assembly_export", json!({"path":path,"update":true}));
    k["name"] = json!("Конфликт");
    run(&mut other, "assembly_save", k);
    let before = other.model.clone();
    assert!(other.execute("assembly_import", &json!({"path":path})).is_err());
    assert_eq!(before, other.model);
    assert_ne!(std::fs::read(&path).unwrap(), bytes);
    std::fs::write(&path, "чужой документ").unwrap();
    assert!(s.execute("assembly_export", &json!({"path":path,"update":true})).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "чужой документ");
}
#[test]
fn assembly_device_kit_follows_the_device() {
    let mut s = Session::new();
    let d = run(&mut s, "component", json!({"family":"Fire Alarm Panel","at":[0,0]}))["id"].clone();
    run(
        &mut s,
        "assembly_save",
        json!({"code":"D","version":1,"name":"Комплект","target":"device","parts":[{"name":"Кронштейн","article":"K","unit":"шт.","rule":"each","quantity":2}]}),
    );
    run(&mut s, "assembly_apply", json!({"ids":[d],"key":"D@1"}));
    assert_eq!(amount(&mut s, "K"), 2.);
}

#[test]
fn assembly_resize_and_later_changes_use_the_pinned_revision() {
    let mut s = Session::new();
    let a = tray(&mut s, 6000);
    run(&mut s, "assembly_save", kit());
    run(&mut s, "assembly_apply", json!({"ids":[a],"key":"К1@1"}));
    run(&mut s, "carrier_edit", json!({"ids":[a],"by":[3000,0],"end":"end"}));
    assert_eq!(amount(&mut s, "B1"), 13.5);
    assert_eq!(amount(&mut s, "A1"), 20.);
    let before = s.model.clone();
    assert!(s.execute("wire", &json!({"in_carrier":a,"cable":"Other","system":"sps"})).is_err());
    assert!(s.execute("carrier_edit", &json!({"ids":[a],"by":[0,100],"type":"Tray 100 x 50"})).is_err());
    assert_eq!(s.model, before);
}

#[test]
fn assembly_selection_is_read_only_ranked_and_atomic() {
    let mut s = Session::new();
    let a = run(&mut s, "cable_carrier", json!({"type":"PVC 25","points":[[0,0],[6000,0]],"offset":2000}))["ids"][0].clone();
    let b = tray(&mut s, 3000);
    run(&mut s, "wire", json!({"in_carrier":a,"system":"lan","cable":"U/UTP"}));
    let before = s.model.clone();
    let p = json!({"ids":[a]});
    let reply = run(&mut s, "assembly_select", p.clone());
    assert_eq!(reply["rows"][0]["choices"], json!(["PR-SMO-25@1", "IEK-CF-25@1", "DKC-51-25@1"]));
    assert_eq!(before, s.model);
    assert!(s.execute("assembly_auto", &json!({"ids":[a,b]})).is_err());
    assert_eq!(before, s.model);
    run(&mut s, "assembly_auto", p.clone());
    assert!(amount(&mut s, "PR08.2536") > 0.);
    assert_eq!(s.model.assemblies.cards.len(), 1);
    assert!(s.execute("assembly_auto", &p).is_err());
    run(&mut s, "undo", json!({}));
    assert_eq!(before, s.model);
    assert!(run(&mut s, "assembly_stock", json!({}))["added"].as_u64().unwrap() >= 27);
    assert_eq!(run(&mut s, "assembly_stock", json!({}))["added"], 0);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stock.ods");
    run(&mut s, "assembly_export", json!({"path":path}));
    let mut other = Session::new();
    run(&mut other, "assembly_import", json!({"path":path}));
    assert_eq!(s.model.assemblies, other.model.assemblies);
}

#[test]
fn assembly_selection_fire_needs_matching_cable_time_and_review() {
    let mut s = Session::new();
    let a = run(&mut s, "cable_carrier", json!({"type":"PVC 20","points":[[0,0],[6000,0]],"offset":2000}))["ids"][0].clone();
    run(&mut s, "wire", json!({"in_carrier":a,"system":"sps","cable":"КПСнг(А)-FRLS 1х2х0,5"}));
    for min in [0, 32] {
        assert_eq!(run(&mut s, "assembly_select", json!({"ids":[a],"minutes":min}))["rows"][0]["choices"], json!([]));
    }
    let p = json!({"ids":[a],"minutes":30});
    assert_eq!(run(&mut s, "assembly_select", p.clone())["rows"][0]["choices"], json!(["PR-GT-20@1"]));
    assert!(s.execute("assembly_auto", &p).is_err());
    run(&mut s, "assembly_auto", json!({"ids":[a],"minutes":30,"reviewed":true}));
    assert_eq!(amount(&mut s, "PR08.2534"), 21.);
    assert_eq!(amount(&mut s, "PR08.3481"), 21.);
    assert_eq!(amount(&mut s, "PR17.00345"), 21.);
    let spec = run(&mut s, "electrical_specification", json!({}));
    let tubes: Vec<_> = spec["rows"].as_array().unwrap().iter().filter(|r| r[3] == "PR.012031").collect();
    assert_eq!(tubes.len(), 1);
    assert_eq!(tubes[0][6].as_f64(), Some(6.));
    assert!(s.execute("wire", &json!({"in_carrier":a,"system":"sps","cable":"КПС"})).is_err());
}

#[test]
fn assembly_selection_checks_product_and_preserves_the_preview() {
    let mut s = Session::new();
    let a = run(&mut s, "cable_carrier", json!({"type":"PVC 25","points":[[0,0],[3000,0]],"offset":2000}))["ids"][0].clone();
    run(&mut s, "wire", json!({"in_carrier":a,"system":"sps","cable":"КПСнг(А)-FRLS 1х2х0,5"}));
    let p = json!({"ids":[a],"minutes":30});
    let preview = run(&mut s, "assembly_select", p.clone());
    assert_eq!(preview["ready"], true);
    run(&mut s, "assembly_stock", json!({}));
    assert!(s.execute("assembly_apply", &json!({"ids":[a],"key":"IEK-CF-25@1"})).is_err());
    let kind = crate::library::Kind::Type("cablecarrier".into());
    s.model_mut()
        .library
        .set_product(&kind, "PVC 25", Some(crate::library::Product { article: "Другая труба".into(), ..Default::default() }))
        .unwrap();
    assert_eq!(run(&mut s, "assembly_select", p)["ready"], false);
    assert!(s.execute("assembly_auto", &json!({"ids":[a],"minutes":30,"reviewed":true,"expected":preview["rows"]})).is_err());
}

#[test]
fn exchange_subset_preserves_links_and_rejects_bad_keys() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new();
    run(&mut s, "assembly_stock", json!({}));
    let full = dir.path().join("База.ods");
    run(&mut s, "assembly_export", json!({"path":full}));
    let before = s.model.clone();
    let pair = dir.path().join("Две.ods");
    let keys = json!(["PR-SMO-25@1", "IEK-CF-25@1"]);
    run(&mut s, "assembly_export", json!({"path":pair,"keys":keys}));
    assert_eq!(s.model, before);
    assert_eq!(run(&mut s, "assembly_inspect", json!({"path":pair}))["cards"].as_object().unwrap().len(), 2);
    for bad in [json!([]), json!(["нет"]), json!(["PR-SMO-25@1", "PR-SMO-25@1"])] {
        let path = dir.path().join("bad.ods");
        assert!(s.execute("assembly_export", &json!({"path":path,"keys":bad})).is_err());
        assert!(!path.exists());
    }
    assert!(s.execute("assembly_export", &json!({"path":full,"update":true,"keys":keys})).is_err());
    let mut other = Session::new();
    assert!(other.execute("assembly_import", &json!({"path":pair,"keys":keys,"expected":{}})).is_err());
    assert!(other.model.assemblies.empty());
    run(&mut other, "assembly_import", json!({"path":pair,"keys":["PR-SMO-25@1"]}));
    assert_eq!(other.model.assemblies.cards.len(), 1);
    assert!(other.model.assemblies.path.is_none());
    run(&mut other, "assembly_import", json!({"path":full,"keys":keys}));
    assert_eq!(other.model.assemblies.cards.len(), 2);
    assert!(other.model.assemblies.path.is_none());
}
#[test]
fn comparison_uses_real_supports_rounding_and_missing_prices() {
    let mut s = Session::new();
    let a = tray(&mut s, 6000);
    let c = json!({"code":"М","version":1,"target":"carrier","name":"Монтаж","host_type":"Tray 200 x 50","pitch_mm":1000,
    "parts":[{"name":"Скоба","article":"A","unit":"шт.","quantity":1.,"rule":"mount","price_rub":20,"labor_min":3},
    {"name":"Лента","article":"B","unit":"шт.","quantity":0.25,"rule":"metre","price_rub":10,"labor_min":1}]});
    run(&mut s, "assembly_save", c.clone());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Смета.ods");
    run(&mut s, "assembly_export", json!({"path":path,"keys":["М@1"]}));
    let mut other = Session::new();
    run(&mut other, "assembly_import", json!({"path":path}));
    assert_eq!(other.model.assemblies.cards, s.model.assemblies.cards);
    let before = s.model.clone();
    let r = run(&mut s, "assembly_select", json!({"ids":[a],"hourly_rub":600}));
    assert_eq!(before, s.model);
    let prices = &r["rows"][0]["estimates"];
    assert_eq!(prices["М@1"]["materials_rub"], 160.);
    assert_eq!(prices["М@1"]["labor_min"], 23.);
    assert_eq!(prices["М@1"]["total_rub"], 390.);
    assert!(prices["IEK-VH-200@1"]["total_rub"].is_null());
    let mut bad = c;
    bad["version"] = json!(2);
    bad["parts"][0]["price_rub"] = json!(-1);
    assert!(s.execute("assembly_save", &bad).is_err());
    run(&mut s, "assembly_auto", json!({"ids":[a],"choice":"М@1","hourly_rub":600}));
    assert_eq!(amount(&mut s, "A"), 7.);
    assert_eq!(amount(&mut s, "B"), 2.);
}
#[test]
fn tray_hardware_replaces_only_rail() {
    let mut s = Session::new();
    let a = tray(&mut s, 6000);
    let r = run(&mut s, "assembly_select", json!({"ids":[a]}));
    let keys = r["rows"][0]["choices"].as_array().unwrap();
    assert!(keys.contains(&json!("IEK-VH-200@1")));
    assert!(!keys.contains(&json!("PR-WALL-200@1")));
    run(&mut s, "assembly_auto", json!({"ids":[a],"choice":"IEK-VH-200@1","reviewed":true}));
    let spec = run(&mut s, "electrical_specification", json!({}));
    let rows = spec["items"].as_array().unwrap();
    assert!(rows.iter().any(|i| i["kind"] == "rod"));
    assert!(!rows.iter().any(|i| i["kind"] == "rail"));
    assert_eq!(amount(&mut s, "CLW10-VH-300"), 5.);
}

#[test]
fn stock_includes_marking_without_claiming_fire_resistance_and_gt32() {
    let cards = super::stock::cards();
    assert_eq!(cards["DKC-DM1202@1"].minutes, 0);
    let mut s = Session::new();
    let a = run(&mut s, "cable_carrier", json!({"type":"PVC 32","points":[[0,0],[6000,0]],"offset":2000}))["ids"][0].clone();
    run(&mut s, "wire", json!({"in_carrier":a,"system":"sps","cable":"КПСнг(А)-FRLS 1х2х0,5"}));
    run(&mut s, "assembly_auto", json!({"ids":[a],"minutes":30,"reviewed":true}));
    assert!(run(&mut s, "electrical_specification", json!({}))["rows"].as_array().unwrap().iter().any(|r| r[3] == "PR.013231"));
}

#[test]
fn console_reach_limits_candidates_before_brand_priority() {
    for (y, expected) in [(165, json!(["PR-WALL-100@1", "IEK-WALL-100@1", "DKC-WALL-100@1"])), (500, json!([]))] {
        let mut s = Session::new();
        let a = run(&mut s, "cable_carrier", json!({"type":"Tray 100 x 50","points":[[0,0],[3000,0]],"offset":2400}))["ids"][0].clone();
        run(&mut s, "modify", json!({"id":a,"supports":{"mode":"wall","pitch":1500,"drop":300}}));
        run(&mut s, "wall", json!({"points":[[-500,y],[4000,y]]}));
        assert_eq!(run(&mut s, "assembly_select", json!({"ids":[a]}))["rows"][0]["choices"], expected);
    }
}

#[test]
fn assembly_catalogue_travels_with_equipment_and_preserves_extra_sheets() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project.bimc");
    let path = dir.path().join("equipment.ods");
    let mut s = Session::new();
    run(&mut s, "save", json!({"path":project}));
    assert!(!dir.path().join("Монтажные решения.odt").exists());
    let rows = crate::ods::catalogue_rows(&s.model);
    let notes = vec![vec!["Сверено".to_owned()]];
    let bytes = super::super::catalogue::write_sheets([("Каталог", rows.as_slice()), ("Примечания", notes.as_slice())]).unwrap();
    std::fs::write(&path, bytes).unwrap();
    run(&mut s, "open", json!({"path":project}));
    run(&mut s, "assembly_save", kit());
    run(&mut s, "catalogue_sync", json!({}));
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(super::super::catalogue::read_sheet(&bytes, Some("Примечания")).unwrap(), Some(notes));
    let mut other = Session::new();
    run(&mut other, "open", json!({"path":project}));
    assert_eq!(other.model.assemblies.cards, s.model.assemblies.cards);
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}
