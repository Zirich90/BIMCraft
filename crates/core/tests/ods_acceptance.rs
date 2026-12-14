//! Stage 2 acceptance through the public command API.
use bimcraft_core::{engine::Session, library::Kind, ods};
use serde_json::json;

#[test]
fn closed_model_replacement_updates_every_instance_and_preserves_real_connections() {
    let temp = tempfile::tempdir().unwrap();
    let catalogue = temp.path().join("catalogue.ods");
    let project = temp.path().join("project.bimcraft");
    let mut s = Session::new();
    s.execute("type", &json!({"category":"wire","name":"Acceptance cable","width":6,"depth":6,"round":true})).unwrap();
    s.execute("type", &json!({"category":"cablecarrier","name":"Acceptance box","width":100,"depth":100,"round":false})).unwrap();
    let result = s.execute("cable_carrier", &json!({"type":"Acceptance box","points":[[0,0],[3000,0]]})).unwrap();
    let carrier = result.get("id").or_else(|| result.get("ids").and_then(|ids| ids.get(0))).unwrap().clone();
    let device_type = s.model.families["Voice Outlet"].types.keys().next().unwrap().clone();
    let mut devices = Vec::new();
    for x in [0, 1500, 3000] {
        devices.push(s.execute("component", &json!({"family":"Voice Outlet","type":device_type,"at":[x,0]})).unwrap()["id"].clone());
    }
    for device in &devices[1..] {
        s.execute("wire", &json!({"type":"Acceptance cable","points":[[0,0],[3000,0]],"source":devices[0],"devices":[device],"carrier":carrier,"system":"СПС"})).unwrap();
    }
    s.execute("catalogue_link", &json!({"path":catalogue})).unwrap();
    s.execute("save", &json!({"path":project})).unwrap();
    let before = s.model.elements.clone();
    let type_guid = s.model.library.guid(&Kind::Type("wire".into()), "Acceptance cable");
    let mut rows = ods::read(&std::fs::read(&catalogue).unwrap()).unwrap();
    let row = rows.iter_mut().find(|row| row[2] == "Acceptance cable").unwrap();
    row[3] = "9".into();
    row[4] = "9".into();
    std::fs::write(&catalogue, ods::write(&rows).unwrap()).unwrap();
    let mut reopened = Session::new();
    reopened.catalogue_bindings = s.catalogue_bindings.clone();
    let reply = reopened.execute("open", &json!({"path":project})).unwrap();
    assert!(reply.get("catalogue_not_loaded").is_none(), "{reply}");
    assert_eq!(reopened.model.types.runs["wire"]["Acceptance cable"].width, 9.0);
    assert_eq!(reopened.model.library.guid(&Kind::Type("wire".into()), "Acceptance cable"), type_guid);
    assert_eq!(reopened.model.elements, before, "ids, GUIDs, carrier, source and device references survive replacement");
    assert_eq!(reopened.model.elements.values().filter(|e| e.category() == "wire").count(), 2);
    reopened.execute("save", &json!({"path":project})).unwrap();
    reopened.execute("open", &json!({"path":project})).unwrap();
    assert_eq!(reopened.model.elements, before);
    reopened.model.check().unwrap();
}

#[test]
fn equivalent_numeric_cells_merge_and_library_category_cannot_be_reassigned() {
    let mut s = Session::new();
    s.execute("type", &json!({"category":"wire","name":"Numeric cable","width":6,"depth":6,"round":true})).unwrap();
    let all = ods::catalogue_rows(&s.model);
    let mut row = all.iter().find(|row| row[2] == "Numeric cable").unwrap().clone();
    let local_guid = row[0].clone();
    row[0].clear();
    row[3] = "6.0".into();
    row[4] = "6e0".into();
    let resolved = ods::transfer_rows(&s.model, &[all[0].clone(), row.clone()], Some("error")).unwrap();
    assert_eq!(resolved[1][0], local_guid);
    row[0] = local_guid;
    row[1] = "cablecarrier".into();
    for choice in ["error", "update", "copy", "invalid"] {
        assert!(ods::transfer_rows(&s.model, &[all[0].clone(), row.clone()], Some(choice)).is_err());
    }
}

#[test]
fn foreign_family_types_are_available_after_link_save_and_reopen() {
    let mut s = Session::new();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("equipment.ods");
    let project = temp.path().join("recipient.bimc");
    s.execute("save", &json!({"path":project})).unwrap();
    let header = ods::catalogue_rows(&s.model).remove(0);
    let mut rows = vec![header];
    for (ty, width) in [("A", ""), ("B", "125")] {
        let mut row = vec![String::new(); rows[0].len()];
        row[1] = "family-type".into();
        row[2] = format!("Transferred reader: {ty}");
        row[3] = width.into();
        row[9] = format!("Article-{ty}");
        rows.push(row);
    }
    let bytes = ods::write(&rows).unwrap();
    std::fs::write(&path, &bytes).unwrap();
    s.execute("catalogue_link", &json!({"path":path})).unwrap();
    let key = "Transferred reader: B";
    let guid = s.model.library.guid(&Kind::FamilyType, key).unwrap();
    s.execute("save", &json!({"path":project})).unwrap();
    // Replace the local workbook with the donor's version again.
    std::fs::write(&path, &bytes).unwrap();
    let result = s.execute("open", &json!({"path":project})).unwrap();
    assert!(result.get("catalogue_not_loaded").is_none(), "{result}");
    assert_eq!(s.model.library.guid(&Kind::FamilyType, key), Some(guid));
    let imported = ods::catalogue_rows(&s.model);
    for row in &rows[1..] {
        assert_eq!(imported.iter().find(|r| r[2] == row[2]).unwrap()[1..], row[1..]);
    }
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}

#[test]
fn sibling_workbook_connects_on_open_and_respects_unlink() {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("building.bimc");
    let path = temp.path().join("equipment.ods");
    let mut s = Session::new();
    s.execute("save", &json!({"path":project})).unwrap();
    let mut rows = ods::catalogue_rows(&s.model);
    let mut extra = rows.iter().find(|r| r[1] == "family-type").unwrap().clone();
    extra[0].clear();
    extra[2] = "Portable sensor: D1".into();
    rows.push(extra);
    let bytes = ods::write(&rows).unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let mut s = Session::new();
    let result = s.execute("open", &json!({"path":project})).unwrap();
    assert!(result["catalogue"].is_object(), "{result}");
    assert_eq!(s.catalogue_path(), Some(path.as_path()));
    assert!(s.model.families["Portable sensor"].types.contains_key("D1"));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    s.execute("catalogue_link", &json!({"path":null})).unwrap();
    s.execute("open", &json!({"path":project})).unwrap();
    assert!(s.catalogue_path().is_none());
}
