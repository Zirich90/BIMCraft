use crate::engine::Session;
use serde_json::{Value, json};
fn run(s: &mut Session, c: &str, v: Value) -> Value {
    s.execute(c, &v).unwrap_or_else(|err| panic!("{c} {err}"))
}
fn report(s: &mut Session) -> Value {
    run(s, "electrical_specification", json!({}))
}
fn total(r: &Value) -> f64 {
    r["items"].as_array().unwrap().iter().filter_map(|i| i["length_mm"].as_f64()).sum()
}
fn tray(s: &mut Session, y: i32) -> Value {
    run(s, "cable_carrier", json!({"points":[[0,y],[6000,y]],"type":"Tray 200 x 50","offset":2000}))["ids"][0].clone()
}
fn cable(s: &mut Session, host: &Value, system: &str) {
    run(s, "wire", json!({"in_carrier":host,"system":system,"cable":"КПС","reserve":10}));
}
#[test]
fn quantity_shared_assembly_has_one_owner_and_an_unpriced_reference() {
    let mut s = Session::new();
    let host = tray(&mut s, 0);
    cable(&mut s, &host, "sps");
    cable(&mut s, &host, "soue_light");
    let before = report(&mut s);
    assert_eq!(total(&before), 19200.);
    let groups = json!([{"name":"Оповещение","systems":["СОУЭ"]},{"name":"Пожарная сигнализация","systems":["sps"]}]);
    run(&mut s, "spec_structure", json!({"groups":groups}));
    let after = report(&mut s);
    assert_eq!(total(&after), total(&before));
    assert_eq!(after["references"].as_array().unwrap().len(), 1);
    assert!(after["items"].as_array().unwrap().iter().all(|r| r["group"] == "Оповещение"));
    assert_eq!(before["items"].as_array().unwrap().len(), after["items"].as_array().unwrap().len());
    let filter = run(&mut s, "electrical_specification", json!({"system":"sps"}));
    assert!(filter["items"].as_array().unwrap().is_empty());
    assert_eq!(filter["references"].as_array().unwrap().len(), 1);
    let dir = tempfile::tempdir().unwrap();
    let exported = run(&mut s, "electrical_specification", json!({"system":"sps","path":dir.path().join("reference.pdf")}));
    assert_eq!(exported["pages"], 1);
    let (loaded, unknown) = crate::model::Model::read(&s.model.to_json().unwrap()).unwrap();
    assert!(unknown.is_empty());
    assert_eq!(loaded.spec_groups, s.model.spec_groups);
    run(&mut s, "undo", json!({}));
    assert_eq!(report(&mut s), before);
}
#[test]
fn quantity_groups_merge_by_execution_preserve_hardware_and_isolate_voice() {
    let mut s = Session::new();
    let a = tray(&mut s, 0);
    let b = tray(&mut s, 1000);
    cable(&mut s, &a, "sps");
    cable(&mut s, &b, "soue_light");
    assert!(s.execute("wire", &json!({"in_carrier":a,"system":"soue_voice"})).is_err());
    let initial = report(&mut s);
    let count = |r: &Value| r["sections"].as_object().unwrap().keys().filter(|k| k.contains("ОКЛ")).count();
    let supports = |r: &Value| {
        r["items"].as_array().unwrap().iter().filter(|r| r["kind"] == "rail").map(|r| r["quantity"].as_u64().unwrap()).sum::<u64>()
    };
    assert_eq!(count(&initial), 1);
    assert!(supports(&initial) > 0);
    run(&mut s, "spec_structure", json!({"groups":[{"name":"СПС","systems":["sps"]},{"name":"СОУЭ","systems":["soue"]}]}));
    let split = report(&mut s);
    assert_eq!(count(&split), 2);
    assert_eq!(total(&initial), total(&split));
    assert_eq!(supports(&initial), supports(&split));
    let old = s.model.clone();
    assert!(s.execute("spec_structure", &json!({"groups":[{"name":"1","systems":["СПС"]},{"name":"2","systems":["sps"]}]})).is_err());
    assert_eq!(s.model, old);
}
#[test]
fn quantity_ordinary_carrier_once_across_exports() {
    let mut s = Session::new();
    let a = tray(&mut s, 0);
    cable(&mut s, &a, "lan");
    cable(&mut s, &a, "sot");
    let dir = tempfile::tempdir().unwrap();
    let report = report(&mut s);
    let ods = run(&mut s, "spec_export", json!({"path":dir.path().join("rows.ods")}));
    assert_eq!(ods["materials"], report["items"]);
    assert_eq!(total(&report), 19200.);
    assert_eq!(report["sections"].as_object().unwrap().keys().filter(|k| k.contains("КНС")).count(), 1);
}
#[test]
fn quantity_voice_isolated_even_for_direct_placement_and_profile_change() {
    let mut s = Session::new();
    let a = tray(&mut s, 0);
    cable(&mut s, &a, "sps");
    let before = s.model.clone();
    assert!(s.execute("wire", &json!({"carrier":a,"points":[[0,0],[6000,0]],"offset":2000,"system":"soue_voice"})).is_err());
    assert_eq!(before, s.model);
    let w = run(&mut s, "wire", json!({"in_carrier":a,"system":"soue_light"}))["ids"][0].clone();
    let panel = run(&mut s, "component", json!({"family":"Fire Alarm Panel","at":[0,0]}))["id"].clone();
    let result = s.execute("electrical_line", &json!({"source":panel,"devices":[],"segments":[w],"profile":"soue_voice","system":"Речь"}));
    assert!(result.is_err());
}

#[test]
fn quantity_specification_uses_the_project_lettering_in_pdf_and_both_workbooks() {
    let mut s = Session::new();
    run(&mut s, "language", json!({"code":"ru"}));
    tray(&mut s, 0);
    let spec = super::ods::specification(&s.model, None, None).unwrap();
    let table = spec.presentation();
    let make = |s: &Session| super::ods::specification_pages(&s.model, &table).unwrap();
    let first = make(&s);
    let style = first[0].text_override.as_ref().unwrap();
    assert_eq!(style.font, "ISOCPEUR");
    assert_eq!(style.width_factor, 0.85);
    let dir = tempfile::tempdir().unwrap();
    for command in ["spec_export", "electrical_specification"] {
        let path = dir.path().join(format!("{command}.ods"));
        run(&mut s, command, json!({"path":path}));
        let bytes = std::fs::read(path).unwrap();
        let xml = &crate::xlsx::unzip(&bytes)["content.xml"];
        assert!(xml.contains("ISOCPEUR") && xml.contains("85%"));
    }
    run(&mut s, "text_type", json!({"name":"СПДС","font":"ISOCPEUR","width_factor":1.0}));
    let second = make(&s);
    assert!((first[0].text_width("Связь", 12.5) / second[0].text_width("Связь", 12.5) - 0.85).abs() < 0.001);
}

#[test]
fn quantity_review_tracks_sorted_positions_without_changing_readiness() {
    use super::quantity::{Cause, review};
    let mut s = Session::new();
    assert!(!review(&s.model).unwrap().0);
    let host = tray(&mut s, 0);
    cable(&mut s, &host, "sps");
    let spec = report(&mut s);
    let (has_rows, issues) = review(&s.model).unwrap();
    assert!(has_rows);
    assert_eq!(spec["ready"], false);
    assert_eq!(issues.len(), spec["diagnostics"].as_array().unwrap().len());
    assert!(issues.iter().any(|i| matches!(i.cause, Cause::Object(_)) && i.message.contains("ОКЛ")));
    assert!(issues.iter().any(|i| matches!(i.cause, Cause::Position(_))));
    for (issue, text) in issues.iter().zip(spec["diagnostics"].as_array().unwrap()) {
        assert_eq!(&issue.message, text.as_str().unwrap());
        match issue.cause {
            Cause::Object(g) => assert_eq!(issue.ids, [s.model.elements.id(g).unwrap()]),
            Cause::Position(n) => {
                let item = &spec["items"][n - 1];
                assert_eq!(json!(issue.ids), item["elements"]);
                assert!(issue.message.contains(item["name"].as_str().unwrap()));
            }
        }
    }
}

#[test]
fn quantity_distinguishes_unhosted_fire_cable_from_carrier_and_keeps_product_fields() {
    let mut s = Session::new();
    let host = tray(&mut s, 0);
    cable(&mut s, &host, "sps");
    let wire = run(&mut s, "wire", json!({"points":[[0,2000],[6000,2000]],"system":"sps"}))["ids"][0].clone();
    let spec = report(&mut s);
    let (_, issues) = super::quantity::review(&s.model).unwrap();
    assert_eq!(issues.iter().filter(|i| i.message.contains("ОКЛ")).count(), 2);
    assert!(issues.iter().any(|i| json!(i.ids) == json!([wire]) && i.message.contains("Без КНС")));
    assert!(issues.iter().any(|i| json!(i.ids) == json!([host]) && !i.message.contains("Без КНС")));
    for (index, issue) in issues.iter().enumerate() {
        if let Some(product) = &issue.product {
            let n = spec["diagnostic_positions"][index].as_u64().unwrap() as usize;
            assert_eq!(product, &spec["items"][n - 1]);
            assert_eq!(product["missing_product_fields"], json!(["description", "brand", "article", "manufacturer"]));
        }
    }
}

#[test]
fn quantity_specification_spds_first_and_continuation() {
    let mut s = Session::new();
    run(&mut s, "language", json!({"code":"ru"}));
    tray(&mut s, 0);
    let report_before = report(&mut s);
    let before = s.revision();
    let spec = super::ods::specification(&s.model, None, None).unwrap();
    let mut table = spec.presentation();
    let old = super::ods::specification_pages(&s.model, &table).unwrap();
    let code = "0377-СС.СО";
    let single = super::quantity::specification_proof(&s.model, code).unwrap();
    assert_eq!(single.pages.len(), 1);
    assert!(single.pages[0].prims.len() > old[0].prims.len());
    let row = table.rows.last().unwrap().clone();
    table.rows.extend(std::iter::repeat_n(row, 90));
    for (i, cells) in table.rows.iter_mut().filter(|r| r[0].is_number()).enumerate() {
        cells[0] = json!(i + 1);
        if i == 1 {
            cells[1] = json!("Марка\nДлинное название\nПримечание");
        }
    }
    let mut rows = Vec::new();
    let pages = super::ods::layout_specification(&s.model, &table, Some(code), |page, position, top, height| {
        rows.push((page, position, top, height))
    })
    .unwrap();
    assert_eq!(rows.len(), table.rows.iter().filter(|r| r[0].is_number()).count());
    assert!(rows[1].3 > rows[0].3);
    for (i, &(page, number, y, h)) in rows.iter().enumerate() {
        assert_eq!(number, i + 1);
        assert!(y + h <= if page == 0 { 237. } else { 277. });
        if i > 0 && rows[i - 1].0 == page {
            assert!(rows[i - 1].2 + rows[i - 1].3 <= y + 0.001);
        }
    }
    assert_eq!(rows.last().unwrap().0 + 1, pages.len());
    assert_eq!(single.rows[0].position, 1);
    assert!(pages.len() >= 3);
    let frame = crate::titleblock::form3::continuation();
    assert_eq!((frame.width, frame.height), (185., 15.));
    assert!(frame.texts.iter().any(|t| t.text == "{SHEET_NUMBER}"));
    assert!(!frame.texts.iter().any(|t| t.text == "{SHEET_COUNT}"));
    assert_eq!(s.revision(), before);
    assert_eq!(report_before, report(&mut s));
}
