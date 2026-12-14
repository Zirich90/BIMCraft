use super::rack::*;
use crate::engine::Session;
use serde_json::json;

fn device(s: &mut Session, name: &str) -> u64 {
    s.execute("component", &json!({"family":name,"at":[500,300]})).unwrap()["id"].as_u64().unwrap()
}

#[test]
fn rack_moves_as_one_rejects_collisions_and_releases_the_same_device() {
    let mut s = Session::new();
    let host = device(&mut s, "Rack");
    let a = device(&mut s, "Network Switch");
    let b = device(&mut s, "Patch Panel");
    let original = s.model.elements.get(a).unwrap().clone();
    let place = |device, slot| json!({"cabinet":host,"device":device,"slot":slot,"span":1});
    s.execute("rack_layout", &place(a, 2)).unwrap();
    assert!(s.execute("rack_layout", &place(b, 2)).is_err());
    s.execute("rack_layout", &place(b, 1)).unwrap();
    assert!(s.execute("rack_layout", &json!({"cabinet":host,"grid":{"kind":"rack","slots":1,"rows":1}})).is_err());
    let at = |s: &Session| component(&s.model, a).unwrap().at;
    let p = at(&s);
    s.execute("move", &json!({"ids":[host],"by":[250,0]})).unwrap();
    assert_eq!(at(&s).0, p.0 + 250.);
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(at(&s), p);
    s.execute("rack_layout", &json!({"cabinet":host,"device":a,"remove":true})).unwrap();
    assert_eq!(s.model.elements.get(a).unwrap(), &original);
    assert!(s.model.check().is_ok());
}

#[test]
fn rack_din_checks_width_rail_and_depth() {
    let mut s = Session::new();
    let host = device(&mut s, "Distribution Board");
    let def = super::equipment::definition(s.model.language, "DIN module").unwrap();
    s.execute("family", &def).unwrap();
    let a = device(&mut s, "DIN module");
    let b = device(&mut s, "Camera");
    let mount = |device, row, slot, span| json!({"cabinet":host,"device":device,"row":row,"slot":slot,"span":span,"grid":{"kind":"din","slots":12,"rows":2}});
    for bad in [mount(a, 1, 12, 2), mount(a, 3, 1, 1), mount(a, 0, 0, 1), mount(b, 1, 1, 1), mount(host, 1, 1, 1)] {
        assert!(s.execute("rack_layout", &bad).is_err());
    }
    s.execute("rack_layout", &mount(a, 2, 11, 2)).unwrap();
    assert!(s.execute("rack_layout", &mount(a, 1, 12, 2)).is_err());
    assert_eq!(members(&s.model, s.model.guid(host)).count(), 1);
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(members(&s.model, s.model.guid(host)).count(), 0);
}

#[test]
fn rack_direct_patch_cord_tracks_the_same_ports_when_repositioned() {
    let mut s = Session::new();
    let cabinet = device(&mut s, "Rack");
    let panel = device(&mut s, "Patch Panel");
    let switch = device(&mut s, "Network Switch");
    let place = |id, slot| json!({"cabinet":cabinet,"device":id,"slot":slot});
    s.execute("rack_layout", &place(panel, 30)).unwrap();
    s.execute("rack_layout", &place(switch, 1)).unwrap();
    s.execute("sks_connect", &json!({"from":{"device":switch,"port":1},"to":{"device":panel,"port":3},"route":true})).unwrap();
    let report = |s: &mut Session| s.execute("sks_network", &json!({})).unwrap()["patch_cords"][0].clone();
    assert_eq!(report(&mut s)["length_mm"], 1500);
    s.execute("rack_layout", &place(panel, 2)).unwrap();
    let cord = report(&mut s);
    assert_eq!(cord["length_mm"], 1000);
    let world = |id, port| {
        let c = component(&s.model, id).unwrap();
        s.model.fixed_wire_contact(c, front::contact(&s.model, c, id, port).unwrap())
    };
    let (a, b) = (world(panel, 3), world(switch, 1));
    let expected = (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2]);
    assert!((cord["routed_mm"].as_f64().unwrap() - expected).abs() < 0.001);
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(report(&mut s)["length_mm"], 1500);
}

#[test]
fn rack_catalogue_inserts_atomically_with_ports_and_undo() {
    let mut s = Session::new();
    let cabinet = device(&mut s, "Rack");
    let request = json!({"cabinet":cabinet,"family":"Network Switch","type":"48 ports","slot":4});
    let before = s.model.clone();
    let id = s.execute("rack_insert", &request).unwrap()["device"].as_u64().unwrap();
    assert_eq!(super::sks::device(&s.model, id).unwrap().ports, 48);
    let count = s.model.elements.len();
    assert!(s.execute("rack_insert", &request).is_err());
    assert_eq!(s.model.elements.len(), count);
    assert!(s.execute("rack_insert", &json!({"cabinet":cabinet,"family":"Video Recorder","slot":4})).is_err());
    assert_eq!(s.model.elements.len(), count);
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.model, before);
    let v = s.execute("rack_insert", &json!({"cabinet":cabinet,"family":"Video Recorder","slot":3})).unwrap();
    assert_eq!(members(&s.model, s.model.guid(cabinet)).next().unwrap().4, 2);
    let g = s.model.guid(v["device"].as_u64().unwrap());
    assert!(s.model.elements.values().any(|e| matches!(e,crate::model::Element::ElectricalTerminal(t) if t.device==g)));
}

#[test]
fn rack_sheet_is_live_and_independent_of_the_physical_placement() {
    let mut s = Session::new();
    let cabinet = device(&mut s, "Distribution Board");
    let sheet = s.execute("sheet", &json!({"size":"A3","name":"Щиты"})).unwrap()["id"].clone();
    let at = |x| json!({"cabinet":cabinet,"sheet":sheet,"at":[x,260]});
    assert!(s.execute("rack_elevation", &at(410)).is_err());
    s.execute("rack_elevation", &at(25)).unwrap();
    let drawing =
        |s: &Session| crate::sheet::draw(&s.model, sheet.as_u64().unwrap()).unwrap().owners.iter().filter(|v| **v == Some(cabinet)).count();
    let n = drawing(&s);
    assert!(n > 0);
    let id =
        s.execute("rack_insert", &json!({"cabinet":cabinet,"family":"DIN module","slot":4,"span":2})).unwrap()["device"].as_u64().unwrap();
    assert!(drawing(&s) > n);
    let member = s.model.elements.get(id).unwrap().clone();
    s.execute("rack_elevation", &at(45)).unwrap();
    s.execute("rack_elevation", &json!({"cabinet":cabinet,"sheet":sheet,"remove":true})).unwrap();
    assert_eq!(drawing(&s), 0);
    assert_eq!(s.model.elements.get(id), Some(&member));
}

#[test]
fn rack_faces_expose_numbered_jacks_and_distinguish_both_sides() {
    use super::sks::{self, PortSide};
    let mut s = Session::new();
    let cabinet = device(&mut s, "Rack");
    let insert = |s: &mut Session, family: &str, ty: &str, slot| {
        s.execute("rack_insert", &json!({"cabinet":cabinet,"family":family,"type":ty,"slot":slot})).unwrap()["device"].as_u64().unwrap()
    };
    let panel = insert(&mut s, "Patch Panel", "24 ports", 12);
    let switch = insert(&mut s, "Network Switch", "48 ports", 10);
    let outlet = device(&mut s, "Data Outlet");
    let jack = |s: &Session, id, number| front::panel(&s.model, id).unwrap().jack(number).unwrap();
    assert_eq!(jack(&s, panel, 1)[1], jack(&s, panel, 24)[1]);
    assert_eq!(jack(&s, switch, 1)[0], jack(&s, switch, 2)[0]);
    assert!(jack(&s, switch, 1)[1] < jack(&s, switch, 2)[1]);
    let connect = |a, x, b, y, route| json!({"from":{"device":a,"port":x},"to":{"device":b,"port":y},"route":route});
    s.execute("sks_connect", &connect(panel, 4, outlet, 1, false)).unwrap();
    let links = sks::links(&s.model);
    assert!(sks::occupied(&links, panel, PortSide::Front).is_empty());
    let request = connect(panel, 4, switch, 48, true);
    let lead = s.execute("sks_connect", &request).unwrap();
    assert_eq!(lead["segments"].as_array().unwrap().len(), 1);
    let wire = lead["segments"][0].as_u64().unwrap();
    let axis = s.model.run_geom(s.model.elements.get(wire).unwrap()).unwrap();
    assert!((axis.a[0] - axis.b[0]).abs() > 250.);
    assert!(s.execute("sks_connect", &connect(panel, 4, switch, 3, true)).is_err());
    assert!(s.execute("sks_connect", &connect(panel, 1, switch, 48, true)).is_err());
    let cords = sks::cords(&s.model, &sks::links(&s.model));
    assert_eq!(cords.len(), 1);
    assert!(cords[0].connected);
    s.execute("delete", &json!({"ids":[lead["id"]]})).unwrap();
    assert_eq!(sks::links(&s.model).len(), 1);
    assert!(sks::occupied(&sks::links(&s.model), panel, PortSide::Rear).contains(&4));
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(sks::links(&s.model).len(), 2);
}

#[test]
fn rack_face_type_numbering_is_shared_by_model_and_sheet() {
    let mut s = Session::new();
    let panel = device(&mut s, "Patch Panel");
    let ty = component(&s.model, panel).unwrap().type_name.clone();
    let set = |rows| json!({"name":"Patch Panel","device_passports":{(ty.clone()):{"front":{"rows":rows,"group":6,"vertical":true}}}});
    assert!(s.execute("family", &set(0)).is_err());
    s.execute("family", &set(2)).unwrap();
    let face = front::panel(&s.model, panel).unwrap();
    assert_eq!(face.jack(1).unwrap()[0], face.jack(2).unwrap()[0]);
    assert!(face.jack(0).is_none() && face.jack(face.ports + 1).is_none());
}

#[test]
fn rack_organizer_reflows_existing_cords_and_releases_the_original_route() {
    use crate::model::Element;
    let mut s = Session::new();
    let host = device(&mut s, "Rack");
    let panel = device(&mut s, "Patch Panel");
    let switch = device(&mut s, "Network Switch");
    for (id, slot) in [(panel, 39), (switch, 37)] {
        s.execute("rack_layout", &json!({"cabinet":host,"device":id,"slot":slot})).unwrap();
    }
    let connect = |p| json!({"from":{"device":panel,"port":p},"to":{"device":switch,"port":p},"route":true});
    let lead = s.execute("sks_connect", &connect(1)).unwrap();
    let rack = |slot| json!({"cabinet":host,"family":"Cable organizer","slot":slot});
    let far = s.execute("rack_insert", &rack(4)).unwrap()["device"].clone();
    let report = |s: &mut Session| s.execute("sks_network", &json!({"cabinet":host})).unwrap();
    let long = report(&mut s);
    assert_eq!(long["patch_cords"][0]["organizer"], far);
    assert!(long["patch_cords"][0]["length_mm"].as_u64().unwrap() >= 3000);
    assert_eq!(long["faces"].as_array().unwrap().len(), 2);
    let near = s.execute("rack_insert", &rack(38)).unwrap()["device"].clone();
    let second = s.execute("sks_connect", &connect(2)).unwrap();
    assert!(second["segments"].as_array().unwrap().len() > 1);
    for cord in report(&mut s)["patch_cords"].as_array().unwrap() {
        assert_eq!(cord["organizer"], near);
        assert_eq!(cord["length_mm"], 1000);
    }
    s.execute("rack_layout", &json!({"cabinet":host,"device":near,"remove":true})).unwrap();
    assert_eq!(report(&mut s)["patch_cords"][0]["organizer"], far);
    s.execute("delete", &json!({"ids":[far]})).unwrap();
    assert_eq!(report(&mut s)["patch_cords"][0]["organizer"], serde_json::Value::Null);
    let Some(Element::ElectricalLine(line)) = s.model.elements.get(lead["id"].as_u64().unwrap()) else { panic!() };
    assert_eq!(line.segments.len(), 1);
    assert_eq!(s.model.elements.id(line.segments[0]), lead["segments"][0].as_u64());
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(report(&mut s)["patch_cords"][0]["organizer"], far);
}

#[test]
fn rack_supply_tracks_the_two_feeds_and_rejects_loops() {
    let mut s = Session::new();
    let rack = device(&mut s, "Rack");
    let add = |s: &mut Session, name: &str, slot| {
        s.execute("rack_insert", &json!({"cabinet":rack,"family":name,"slot":slot})).unwrap()["device"].as_u64().unwrap()
    };
    let a = add(&mut s, "Rack UPS", 1);
    let b = add(&mut s, "Rack UPS", 3);
    let left = add(&mut s, "Rack PDU", 5);
    let right = add(&mut s, "Rack PDU", 6);
    let load = add(&mut s, "Network Switch", 7);
    let port = |s: &Session, id, out, n: usize| power::Circuit::read(&s.model).on(id).filter(|p| p.output == out).nth(n).unwrap().id;
    assert_eq!(power::Circuit::read(&s.model).on(left).count(), 9);
    assert_eq!(power::Circuit::read(&s.model).on(a).count(), 5);
    let input = port(&s, load, false, 0);
    let spare =
        s.execute("electrical_terminal", &json!({"device":load,"system":"power","purpose":"ac","output":false,"name":"B"})).unwrap()["id"]
            .as_u64()
            .unwrap();
    let link = |s: &mut Session, from, n, to| {
        let out = port(s, from, true, n);
        s.execute("rack_supply", &json!({"from":out,"to":to}))
    };
    let l = port(&s, left, false, 0);
    let r = port(&s, right, false, 0);
    let ups_in = port(&s, a, false, 0);
    link(&mut s, a, 0, l).unwrap();
    assert!(link(&mut s, left, 0, ups_in).is_err());
    link(&mut s, left, 0, input).unwrap();
    assert!(link(&mut s, left, 0, spare).is_err());
    assert!(link(&mut s, left, 1, spare).is_err());
    link(&mut s, right, 0, spare).unwrap();
    let status = |s: &mut Session| {
        s.execute("rack_power", &json!({"cabinet":rack})).unwrap()["devices"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["device"] == load)
            .unwrap()["status"]
            .clone()
    };
    let report = |s: &mut Session| s.execute("rack_power", &json!({"cabinet":rack})).unwrap()["loads"].clone();
    let rate = |s: &mut Session, id, w| s.execute("rack_rating", &json!({"device":id,"watts":w,"usable_wh":120}));
    assert!(rate(&mut s, load, 50).is_err());
    assert!(rate(&mut s, a, 0).is_err());
    rate(&mut s, a, 200).unwrap();
    rate(&mut s, b, 80).unwrap();
    assert_eq!(report(&mut s)["ups"][0]["missing"], json!([load]));
    assert!(report(&mut s)["ups"][0]["minutes"].is_null());
    assert!(report(&mut s)["ups"][1]["minutes"].is_null());
    s.execute("rack_rating", &json!({"device":load,"watts":100})).unwrap();
    link(&mut s, a, 1, r).unwrap();
    let common = report(&mut s);
    assert_eq!(common["ups"][0]["watts"], 100.0);
    assert_eq!(common["ups"][0]["minutes"], 72.0);
    assert_eq!(common["ups"][1]["watts"], 0.0);
    assert_eq!(status(&mut s), "common_source");
    s.execute("undo", &json!({})).unwrap();
    link(&mut s, b, 0, r).unwrap();
    let split = report(&mut s);
    assert_eq!(split["watts"], 100.0);
    assert_eq!(split["ups"][0]["watts"], 100.0);
    assert_eq!(split["ups"][1]["watts"], 100.0);
    assert_eq!(split["ups"][1]["overload"], true);
    assert!(split["ups"][1]["minutes"].is_null());
    assert!(split["ups"][0]["meets_requirement"].is_null());
    s.execute("rack_rating", &json!({"device":load,"reset":true})).unwrap();
    assert!(report(&mut s)["ups"][0]["minutes"].is_null());
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(report(&mut s), split);
    assert_eq!(status(&mut s), "separate_ups");
    s.execute("rack_layout", &json!({"cabinet":rack,"device":load,"slot":11})).unwrap();
    assert!(!s.model.elements.values().any(|e| matches!(e,crate::model::Element::Wire(w) if w.feeder.is_some())));
    assert_eq!(s.model.elements.iter().filter(|(id, _)| power::internal(&s.model, **id)).count(), 4);
    assert_eq!(status(&mut s), "separate_ups");
    s.execute("rack_rating", &json!({"device":a,"watts":200,"curve":[[50,90],[150,30]],"required_minutes":60})).unwrap();
    s.execute("rack_rating", &json!({"device":b,"watts":200,"usable_wh":50,"required_minutes":40})).unwrap();
    let with_target = report(&mut s);
    assert_eq!(with_target["watts"], 100.0);
    assert_eq!(with_target["ups"][0]["minutes"], 60.0);
    assert_eq!(with_target["ups"][0]["meets_requirement"], true);
    assert_eq!(with_target["ups"][1]["minutes"], 30.0);
    assert_eq!(with_target["ups"][1]["meets_requirement"], false);
    s.execute("rack_rating", &json!({"device":load,"reset":true})).unwrap();
    let unknown = report(&mut s);
    assert_eq!(unknown["ups"][0]["missing"], json!([load]));
    assert!(unknown["ups"][0]["minutes"].is_null());
    assert!(unknown["ups"][0]["meets_requirement"].is_null());
    assert_eq!(unknown["ups"][0]["outside_curve"], false);
}

#[test]
fn rack_ups_curve_checks_boundaries_and_keeps_ratings_on_reopen_and_undo() {
    let mut s = Session::new();
    let rack = device(&mut s, "Rack");
    let add = |s: &mut Session, name: &str, slot| {
        s.execute("rack_insert", &json!({"cabinet":rack,"family":name,"slot":slot})).unwrap()["device"].as_u64().unwrap()
    };
    let ups = add(&mut s, "Rack UPS", 1);
    let a = add(&mut s, "Network Switch", 3);
    let b = add(&mut s, "Network Switch", 4);
    let report = |s: &mut Session| s.execute("rack_power", &json!({"cabinet":rack})).unwrap()["loads"]["ups"][0].clone();
    let rate = |s: &mut Session, id, w| s.execute("rack_rating", &json!({"device":id,"watts":w})).unwrap();
    let curve = |s: &mut Session, w| {
        s.execute("rack_rating", &json!({"device":ups,"watts":w,"curve":[[0.1,30],[0.3,10]],"required_minutes":10})).unwrap()
    };
    let expected = curve(&mut s, 0.3)["rating"].clone();
    let zero = report(&mut s);
    assert_eq!(zero["outside_curve"], false);
    assert!(zero["minutes"].is_null());
    assert!(zero["meets_requirement"].is_null());
    for (i, load) in [a, b].into_iter().enumerate() {
        let ports = power::Circuit::read(&s.model);
        let from = ports.on(ups).filter(|p| p.output).nth(i).unwrap().id;
        let to = ports.on(load).find(|p| !p.output).unwrap().id;
        s.execute("rack_supply", &json!({"from":from,"to":to})).unwrap();
        rate(&mut s, load, [0.1, 0.2][i]);
        let current = report(&mut s);
        assert_eq!(current["minutes"], [30.0, 10.0][i]);
        assert_eq!(current["meets_requirement"], true);
        assert_eq!(current["outside_curve"], false);
        assert_eq!(current["overload"], false);
    }
    let baseline = report(&mut s);
    let (reopened, unknown) = crate::model::Model::read(&s.model.to_json().unwrap()).unwrap();
    assert!(unknown.is_empty());
    assert_eq!(serde_json::to_value(component(&reopened, ups).unwrap().rack_rating.as_ref()).unwrap(), expected);
    let legacy = serde_json::from_value::<power::loads::Rating>(json!({"watts":300,"usable_wh":90})).unwrap();
    assert!(legacy.curve.is_empty());
    assert_eq!(legacy.required_minutes, None);
    assert_eq!(serde_json::to_value(legacy).unwrap(), json!({"watts":300.0,"usable_wh":90.0}));
    s.execute("rack_rating", &json!({"device":ups,"reset":true})).unwrap();
    assert!(report(&mut s)["minutes"].is_null());
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(report(&mut s), baseline);

    for (left, right, limit, outside, overloaded) in
        [(0.01, 0.02, 0.3, true, false), (0.1, 0.21, 0.4, true, false), (0.1, 0.21, 0.3, false, true)]
    {
        curve(&mut s, limit);
        rate(&mut s, a, left);
        rate(&mut s, b, right);
        let current = report(&mut s);
        assert_eq!(current["outside_curve"], outside);
        assert_eq!(current["overload"], overloaded);
        assert!(current["minutes"].is_null());
        assert!(current["meets_requirement"].is_null());
    }
}

#[test]
fn rack_ups_curve_rejects_invalid_inputs_without_changes() {
    use crate::model::Element;

    let mut s = Session::new();
    let rack = device(&mut s, "Rack");
    let ups = s.execute("rack_insert", &json!({"cabinet":rack,"family":"Rack UPS","slot":1})).unwrap()["device"].as_u64().unwrap();
    let load = s.execute("rack_insert", &json!({"cabinet":rack,"family":"Network Switch","slot":3})).unwrap()["device"].as_u64().unwrap();
    let points = json!([[10, 60], [100, 20]]);
    s.execute("rack_rating", &json!({"device":ups,"watts":100,"curve":points})).unwrap();
    let snapshot = s.model.to_json().unwrap();
    for args in [
        json!({"device":ups,"watts":100}),
        json!({"device":ups,"watts":100,"curve":points,"usable_wh":90}),
        json!({"device":ups,"watts":100,"usable_wh":90,"curve":[]}),
        json!({"device":ups,"watts":100,"curve":null}),
        json!({"device":ups,"watts":100,"curve":[[10,60]]}),
        json!({"device":ups,"watts":100,"curve":[[10,60,1],[100,20]]}),
        json!({"device":ups,"watts":100,"curve":[[0,60],[100,20]]}),
        json!({"device":ups,"watts":100,"curve":[[10,60],[10,20]]}),
        json!({"device":ups,"watts":100,"curve":[[100,60],[10,20]]}),
        json!({"device":ups,"watts":100,"curve":[[10,60],[101,20]]}),
        json!({"device":ups,"watts":100,"curve":[[10,20],[100,60]]}),
        json!({"device":ups,"watts":100,"curve":[[10,60],[100,0]]}),
        json!({"device":ups,"watts":100,"curve":[[10,1e10],[100,20]]}),
        json!({"device":ups,"watts":100,"curve":(1..=65).map(|w| [w,1]).collect::<Vec<_>>()}),
        json!({"device":ups,"watts":100,"curve":points,"required_minutes":0}),
        json!({"device":ups,"watts":100,"curve":points,"required_minutes":null}),
        json!({"device":ups,"watts":100,"curve":points,"extra":true}),
        json!({"device":ups,"reset":true,"curve":points}),
        json!({"device":ups,"reset":true,"required_minutes":20}),
        json!({"device":load,"watts":100,"curve":points}),
        json!({"device":load,"watts":100,"curve":[]}),
        json!({"device":load,"watts":100,"required_minutes":20}),
    ] {
        assert!(s.execute("rack_rating", &args).is_err(), "{args}");
        assert_eq!(s.model.to_json().unwrap(), snapshot);
    }
    let mut broken = (*s.model).clone();
    let Some(Element::Component(c)) = broken.elements.get_mut(ups) else { panic!() };
    c.rack_rating.as_mut().unwrap().curve[1][1] = f64::NAN;
    assert!(broken.check().is_err());
}

#[test]
fn rack_schedule_groups_empty_runs_and_lists_each_device_once() {
    let mut s = Session::new();
    let rack = device(&mut s, "Rack");
    let insert = |s: &mut Session, slot| {
        s.execute("rack_insert", &json!({"cabinet":rack,"family":"Rack UPS","slot":slot})).unwrap()["device"].as_u64().unwrap()
    };
    let a = insert(&mut s, 2);
    let b = insert(&mut s, 4);
    let rows = sheet::rows(&s.model, s.model.guid(rack), 6);
    assert_eq!(
        rows.iter().map(|v| (v.units.as_str(), v.device)).collect::<Vec<_>>(),
        [("U06", None), ("U05–04", Some(b)), ("U03–02", Some(a)), ("U01", None)]
    );
}

#[test]
fn rack_paper_schedule_has_only_installed_equipment_and_uses_iso_lettering() {
    let mut s = Session::new();
    let rack = device(&mut s, "Rack");
    let host = s.model.guid(rack);
    assert!(sheet::installed(&s.model, host, 42).is_empty());
    s.execute("rack_insert", &json!({"cabinet":rack,"family":"Rack UPS","slot":5})).unwrap();
    let rows = sheet::installed(&s.model, host, 42);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].units, "U06–05");
    assert_eq!(sheet::lettering(&s.model).font, crate::text::ISOCPEUR);
    let page = s.execute("sheet", &json!({"size":"A3","name":"Rack"})).unwrap()["id"].as_u64().unwrap();
    s.execute("rack_elevation", &json!({"cabinet":rack,"sheet":page,"at":[25,260]})).unwrap();
    let drawing = crate::sheet::draw(&s.model, page).unwrap();
    assert_eq!(drawing.text_override.as_ref().unwrap().font, crate::text::ISOCPEUR);
    assert!(drawing.prims.iter().zip(&drawing.owners).any(|(prim, owner)| *owner == Some(rack)
        && matches!(prim,crate::render::Prim::Fill{rings,..} if rings[0][0].0>300.*5. && rings[0][0].1<20.*5.)));
}

#[test]
fn rack_poe_follows_numbered_ports_to_both_ups_without_doubling_the_rack_total() {
    let mut s = Session::new();
    let rack = device(&mut s, "Rack");
    let camera = device(&mut s, "Camera");
    let id = |v: serde_json::Value| v["id"].as_u64().unwrap();
    let add = |s: &mut Session, family: &str, slot| {
        s.execute("rack_insert", &json!({"cabinet":rack,"family":family,"slot":slot})).unwrap()["device"].as_u64().unwrap()
    };
    let a = add(&mut s, "Rack UPS", 1);
    let b = add(&mut s, "Rack UPS", 3);
    let pdu = add(&mut s, "Rack PDU", 5);
    let switch = add(&mut s, "Network Switch", 6);
    let panel = add(&mut s, "Patch Panel", 7);
    let spare =
        id(s.execute("electrical_terminal", &json!({"device":switch,"system":"power","purpose":"ac","output":false,"name":"B"})).unwrap());
    for (from, to) in [(a, pdu), (pdu, switch), (b, switch)] {
        let net = power::Circuit::read(&s.model);
        let output = net.on(from).find(|p| p.output).unwrap().id;
        let input = if from == b { spare } else { net.on(to).find(|p| !p.output).unwrap().id };
        s.execute("rack_supply", &json!({"from":output,"to":input})).unwrap();
    }
    for ups in [a, b] {
        s.execute("rack_rating", &json!({"device":ups,"watts":200,"usable_wh":60})).unwrap();
    }
    let loads = |s: &mut Session| s.execute("rack_power", &json!({"cabinet":rack})).unwrap()["loads"].clone();
    let link = |s: &mut Session, from, x, to, y, route| {
        id(s.execute("sks_connect", &json!({"from":{"device":from,"port":x},"to":{"device":to,"port":y},"route":route})).unwrap())
    };
    let delete = |s: &mut Session, line| s.execute("delete", &json!({"ids":[line]})).unwrap();
    let undo = |s: &mut Session| s.execute("undo", &json!({})).unwrap();
    let rate = |s: &mut Session, ports: serde_json::Value| {
        s.execute("rack_poe", &json!({"device":switch,"base_w":20,"budget_w":50,"port_w":30,"loss_percent":20,"ports":ports})).unwrap()
    };

    s.execute("rack_rating", &json!({"device":switch,"watts":99})).unwrap();
    assert_eq!(loads(&mut s)["watts"], 99.0);
    let ty = component(&s.model, camera).unwrap().type_name.clone();
    s.execute("family", &json!({"name":"Camera","device_passports":{(ty):{"power_w":16}}})).unwrap();
    let rear = link(&mut s, camera, 1, panel, 4, false);
    let wrong_channel = link(&mut s, panel, 3, switch, 8, true);
    rate(&mut s, json!({}));
    let partial = loads(&mut s);
    assert_eq!(partial["watts"], 20.0);
    assert_eq!(partial["poe"]["unmatched"][0]["camera"], camera);
    assert_eq!(partial["missing"], json!([]));
    for ups in partial["ups"].as_array().unwrap() {
        assert_eq!(ups["watts"], 20.0);
        assert_eq!(ups["minutes"], 180.0);
        assert_eq!(ups["missing"], json!([]));
    }

    let patch = link(&mut s, panel, 4, switch, 7, true);
    let full = loads(&mut s);
    assert_eq!(full["watts"], 40.0);
    assert_eq!(full["poe"]["switches"][switch.to_string()]["ports"]["7"]["required_w"], 20.0);
    for ups in full["ups"].as_array().unwrap() {
        assert_eq!(ups["watts"], 40.0);
        assert_eq!(ups["minutes"], 90.0);
        assert_eq!(ups["consumers"], json!([switch]));
    }
    let (opened, unknown) = crate::model::Model::read(&s.model.to_json().unwrap()).unwrap();
    assert!(unknown.is_empty());
    assert_eq!(serde_json::to_value(power::loads::report(&opened, opened.guid(rack), &power::Circuit::read(&opened))).unwrap(), full);

    rate(&mut s, json!({"7":0}));
    let off = loads(&mut s);
    assert_eq!(off["watts"], 40.0);
    assert_eq!(off["poe"]["switches"][switch.to_string()]["ports"]["7"]["issue"], "port_disabled");
    assert!(off["ups"].as_array().unwrap().iter().all(|v| v["minutes"].is_null()));
    let (opened, unknown) = crate::model::Model::read(&s.model.to_json().unwrap()).unwrap();
    assert!(unknown.is_empty());
    assert_eq!(serde_json::to_value(power::loads::report(&opened, opened.guid(rack), &power::Circuit::read(&opened))).unwrap(), off);
    for bad in [
        json!({"device":switch,"base_w":20,"budget_w":50,"port_w":30,"loss_percent":100}),
        json!({"device":switch,"base_w":20,"budget_w":50,"port_w":30,"loss_percent":0,"ports":{"97":10}}),
        json!({"device":switch,"base_w":20,"budget_w":50,"port_w":30,"loss_percent":0,"ports":{"1":null}}),
        json!({"device":switch,"base_w":20,"budget_w":50,"port_w":30,"loss_percent":0,"ports":{"07":0}}),
        json!({"device":switch,"base_w":20,"budget_w":50,"port_w":30,"loss_percent":0,"ports":{"+7":0}}),
        json!({"device":switch,"reset":true,"base_w":20}),
        json!({"device":camera,"base_w":1,"budget_w":50,"port_w":30,"loss_percent":0}),
    ] {
        assert!(s.execute("rack_poe", &bad).is_err());
    }
    assert_eq!(loads(&mut s), off);
    undo(&mut s);
    assert_eq!(loads(&mut s), full);

    s.execute("rack_poe", &json!({"device":switch,"budget_w":50,"port_w":30,"loss_percent":20})).unwrap();
    let unknown_base = loads(&mut s);
    assert_eq!(unknown_base["watts"], 20.0);
    assert_eq!(unknown_base["missing"], json!([switch]));
    assert!(unknown_base["ups"].as_array().unwrap().iter().all(|v| v["minutes"].is_null()));
    undo(&mut s);

    delete(&mut s, patch);
    assert_eq!(loads(&mut s), partial);
    undo(&mut s);
    assert_eq!(loads(&mut s), full);
    delete(&mut s, rear);
    delete(&mut s, wrong_channel);
    let direct = link(&mut s, camera, 1, switch, 8, false);
    assert_eq!(loads(&mut s)["poe"]["switches"][switch.to_string()]["ports"]["8"]["camera"], camera);
    s.execute("rack_rating", &json!({"device":camera,"watts":48})).unwrap();
    let overloaded = loads(&mut s);
    assert_eq!(overloaded["watts"], 80.0);
    assert_eq!(overloaded["poe"]["switches"][switch.to_string()]["overload"], true);
    assert_eq!(overloaded["poe"]["switches"][switch.to_string()]["ports"]["8"]["issue"], "port_overload");
    assert!(overloaded["ups"].as_array().unwrap().iter().all(|v| v["minutes"].is_null()));
    delete(&mut s, camera);
    assert!(s.model.elements.get(direct).is_none());
    assert_eq!(loads(&mut s)["watts"], 20.);
    undo(&mut s);
    assert_eq!(loads(&mut s), overloaded);
    s.execute("rack_poe", &json!({"device":switch,"reset":true})).unwrap();
    assert_eq!(loads(&mut s)["watts"], 99.0);
}
