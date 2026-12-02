//! Low Voltage automation and ergonomics: laying and adapting detectors, placement previews, wall-tangent routing,
//! shared carriers, route previews, the BimCraft profile and detector coverage overlays.

use super::*;

#[test]
fn lay_detectors_previews_without_placing_then_lays_a_grid() {
    let mut h = app(&format!("{BOX}\nroom {{\"point\": [4000, 3000], \"name\": \"Hall\"}}"));
    let room = find(&h, |e| matches!(e, Element::Room(_)));
    h.state_mut().selection = vec![room];
    press(&mut h, "Low Voltage");
    press_ribbon(&mut h, "Fire Alarm", "Lay Detectors");
    assert!(h.state().detector_dialog.is_some(), "the dialog opens");
    let before = h.state().session.history().len();
    press(&mut h, "Preview Coverage");
    assert!(ids(&h, "component").is_empty(), "a preview places nothing");
    assert_eq!(h.state().session.history().len(), before, "a preview is no undo step");
    assert!(h.state().detector_dialog.is_some(), "preview keeps the dialog open");
    press(&mut h, "Place Detectors");
    assert!(h.state().detector_dialog.is_none(), "apply closes the dialog");
    let detectors = ids(&h, "component");
    assert!(!detectors.is_empty(), "the grid places detectors");
    for id in &detectors {
        assert_eq!(field(&h, *id, "family"), json!("Smoke Detector"));
    }
    assert_eq!(h.state().session.model.check(), Ok(()));
}

#[test]
fn lay_detectors_honours_the_heat_kind_and_radius() {
    let mut h = app(&format!("{BOX}\nroom {{\"point\": [4000, 3000]}}"));
    let room = find(&h, |e| matches!(e, Element::Room(_)));
    h.state_mut().selection = vec![room];
    press(&mut h, "Low Voltage");
    press_ribbon(&mut h, "Fire Alarm", "Lay Detectors");
    pick(&mut h, Role::RadioButton, "Heat");
    type_into(&mut h, "Radius (mm):", "3500");
    press(&mut h, "Place Detectors");
    let detectors = ids(&h, "component");
    assert!(!detectors.is_empty());
    for id in &detectors {
        assert_eq!(field(&h, *id, "family"), json!("Heat Detector"));
    }
    assert_eq!(h.state().session.model.check(), Ok(()));
}

#[test]
fn adapt_devices_repositions_detectors_keeping_their_guids() {
    let mut h = app(&format!("{BOX}\nroom {{\"point\": [4000, 3000]}}"));
    let room = find(&h, |e| matches!(e, Element::Room(_)));
    let session = &mut h.state_mut().session;
    let placed = session.execute("detectors", &json!({"room": room})).unwrap();
    let detectors: Vec<Id> = placed["ids"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
    let guids: Vec<Guid> = detectors.iter().map(|id| session.model.guid(*id)).collect();
    h.state_mut().selection = detectors.clone();
    press(&mut h, "Low Voltage");
    press_ribbon(&mut h, "Fire Alarm", "Adapt Devices");
    assert!(h.state().detector_dialog.is_some());
    let before = h.state().session.history().len();
    press(&mut h, "Preview Coverage");
    assert_eq!(h.state().session.history().len(), before, "adapt preview is no undo step");
    press(&mut h, "Apply Adaptation");
    assert!(h.state().detector_dialog.is_none(), "apply closes the dialog");
    let after: Vec<Guid> = detectors.iter().map(|id| h.state().session.model.guid(*id)).collect();
    assert_eq!(after, guids, "adapt keeps the detectors' GUIDs");
    assert_eq!(h.state().session.model.check(), Ok(()));
}

#[test]
fn placement_preview_offset_matches_the_placed_height() {
    // The plan and 3D previews and the click all stand the equipment at `placement_offset`, so proving it against the
    // placed height proves the preview shows the height the click will give: Shift, bottom-height mode and plain offset.
    let mut h = app(BOX);
    press(&mut h, "Low Voltage");
    press(&mut h, "Smoke Detector");
    let level = h.state().plan_level().unwrap();
    let guid = h.state().session.model.guid(level);
    h.state_mut().component_offset = "1200".into();
    let plain = h.state().placement_offset(&h.state().session.model, guid, false).unwrap();
    assert_eq!(plain, 1200.0, "a plain offset is the typed height");
    h.state_mut().height_by_bottom = true;
    let bottom = h.state().placing_bottom(&h.state().session.model, guid);
    let by_bottom = h.state().placement_offset(&h.state().session.model, guid, false).unwrap();
    assert_eq!(by_bottom, 1200.0 - bottom, "bottom-height mode measures down to the equipment's bottom");
    h.state_mut().height_by_bottom = false;
    let normative = h.state().normative_placement_offset(&h.state().session.model, guid).unwrap();
    let shifted = h.state().placement_offset(&h.state().session.model, guid, true).unwrap();
    assert_eq!(shifted, normative, "Shift takes the normative height");
    click(&mut h, P2(3000.0, 3000.0));
    let placed = ids(&h, "component")[0];
    assert_eq!(field(&h, placed, "offset"), json!(plain), "the placed height is what the preview showed");
}

#[test]
fn a_plan_wire_snaps_to_the_wall_face() {
    let mut h = app(r#"wall {"points":[[0,0],[8000,0]]}"#);
    let wall = ids(&h, "wall")[0];
    let half = {
        let m = &h.state().session.model;
        m.thickness(m.wall(wall).unwrap()) / 2.0
    };
    press(&mut h, "Low Voltage");
    press(&mut h, "Wire");
    // Near the wall's interior face: the endpoints land on the face line, parallel to the wall, not on its centre line.
    click(&mut h, P2(1000.0, half + 5.0));
    click(&mut h, P2(6000.0, half + 5.0));
    let wire = ids(&h, "wire")[0];
    let g = {
        let m = &h.state().session.model;
        m.run_geom(m.elements.get(wire).unwrap()).unwrap()
    };
    assert_eq!(g.a[1], half, "the start snaps to the wall face");
    assert_eq!(g.b[1], half, "the end snaps to the wall face");
    assert_eq!((g.a[0], g.b[0]), (1000.0, 6000.0), "the snap keeps the along-wall position");
    assert_eq!(h.state().session.model.check(), Ok(()));
}

#[test]
fn free_wires_stay_independent_until_the_designer_groups_them() {
    let mut h = app(BOX);
    // A tray wide enough for two cables beside each other is the project's default carrier.
    h.state_mut()
        .session
        .execute("cable_carrier_check", &json!({"mode":"warn","fill_percent":50,"configure":true,"default_type":"Tray 200 x 50"}))
        .unwrap();
    press(&mut h, "Low Voltage");
    press(&mut h, "Wire");
    h.state_mut().wire_system = Some(bimcraft_core::low_voltage::systems::System::Ots);
    h.state_mut().chain = false;
    click(&mut h, P2(1000.0, 1000.0));
    click(&mut h, P2(6000.0, 1000.0));
    assert!(ids(&h, "cablecarrier").is_empty(), "a lone wire gets no carrier");
    // 150 mm beside it: inside the tray, and past the Wire tool's split reach on the first cable.
    click(&mut h, P2(1000.0, 1150.0));
    click(&mut h, P2(6000.0, 1150.0));
    assert!(ids(&h, "cablecarrier").is_empty());
    h.state_mut().session.execute("cable_carrier", &json!({"from_wires":{},"type":"Tray 200 x 50"})).unwrap();
    let carriers = ids(&h, "cablecarrier");
    assert_eq!(carriers.len(), 1, "explicit grouping shares one tray");
    let wires = ids(&h, "wire");
    assert_eq!(wires.len(), 2);
    let m = &h.state().session.model;
    let guid = m.guid(carriers[0]);
    for id in wires {
        let Element::Wire(wire) = m.elements.get(id).unwrap() else { panic!("wire expected") };
        assert_eq!(wire.carrier, Some(guid), "both wires run in the shared carrier");
    }
    assert_eq!(m.check(), Ok(()));
}

#[test]
fn selected_tray_places_only_the_requested_wire_span() {
    let mut h = app(r#"cable_carrier {"points":[[0,0],[6000,0]],"offset":2400,"type":"Tray 100 x 50"}"#);
    let tray = ids(&h, "cablecarrier")[0];
    h.state_mut().selection = vec![tray];
    h.state_mut().act(crate::context::Action::DrawWireInCarrier);
    h.run();
    type_into(&mut h, "Entry from carrier start", "2000 mm");
    type_into(&mut h, "Exit from carrier start", "4000 mm");
    press(&mut h, "Place Cable");
    assert!(h.state().wire_in_tray.is_none());
    let id = ids(&h, "wire")[0];
    let m = &h.state().session.model;
    let element = m.elements.get(id).unwrap();
    assert_eq!(element.run().unwrap().carrier, Some(m.guid(tray)));
    assert!((m.run_geom(element).unwrap().length() - 2000.0).abs() < 0.001);
}

#[test]
fn incompatible_systems_keep_parallel_wires_separate() {
    let mut h = app(BOX);
    let a =
        h.state_mut().session.execute("wire", &json!({"points":[[1000,1000],[6000,1000]],"offset":1000,"system":"SPS"})).unwrap()["ids"][0]
            .as_u64()
            .unwrap();
    let b =
        h.state_mut().session.execute("wire", &json!({"points":[[1000,1200],[6000,1200]],"offset":1000,"system":"SOUE"})).unwrap()["ids"]
            [0]
        .as_u64()
        .unwrap();
    let shared = h.state_mut().session.execute("cable_carrier", &json!({"share_wire":b})).unwrap();
    assert_eq!(shared["ids"], json!([]), "different named systems do not share");
    assert!(ids(&h, "cablecarrier").is_empty());
    let _ = a;
    assert_eq!(h.state().session.model.check(), Ok(()));
}

#[test]
fn an_overfilled_group_keeps_its_wires_separate() {
    let mut h = app(BOX);
    h.state_mut().session.execute("type", &json!({"category":"cablecarrier","name":"Tiny","width":1,"depth":1,"round":false})).unwrap();
    h.state_mut().session.execute("wire", &json!({"points":[[1000,1000],[6000,1000]],"offset":1000})).unwrap();
    let b = h.state_mut().session.execute("wire", &json!({"points":[[1000,1200],[6000,1200]],"offset":1000})).unwrap()["ids"][0]
        .as_u64()
        .unwrap();
    let shared = h.state_mut().session.execute("cable_carrier", &json!({"share_wire":b,"type":"Tiny"})).unwrap();
    assert_eq!(shared["ids"], json!([]), "a group that overfills is not forced into one carrier");
    assert!(ids(&h, "cablecarrier").is_empty(), "the fill rules keep the wires separate");
    assert_eq!(h.state().session.model.check(), Ok(()));
}

#[test]
fn a_plan_wire_preview_shows_its_height_and_the_terminal_it_drops_to() {
    let mut h = app(&format!("{BOX}\ncomponent {{\"family\":\"Smoke Detector\",\"at\":[6000,3000],\"offset\":0}}"));
    let device = find(&h, |e| matches!(e, Element::Component(_)));
    press(&mut h, "Low Voltage");
    press(&mut h, "Wire");
    type_into(&mut h, "Offset:", "2400");
    click(&mut h, P2(1000.0, 3000.0));
    // Hover the far end over the device: the preview tags the routing height and the terminal it drops to.
    h.hover_at(h.state().screen(P2(6000.0, 3000.0)));
    h.run();
    let texts = painted_text(&h);
    assert!(texts.iter().any(|t| t.contains("2400")), "the routing height is tagged: {texts:?}");
    let terminal = {
        let m = &h.state().session.model;
        let Element::Component(c) = m.elements.get(device).unwrap() else { panic!("device expected") };
        m.units.with_unit(crate::structure::mounting_height(m, c).unwrap_or_default())
    };
    assert!(texts.contains(&terminal), "the terminal height is tagged: {texts:?}");
    assert!(ids(&h, "wire").is_empty(), "a preview places nothing");
    // The click stands the cable at the height the preview showed.
    click(&mut h, P2(6000.0, 3000.0));
    let wire = ids(&h, "wire")[0];
    assert_eq!(field(&h, wire, "offset"), json!(2400.0), "the placed height is what the preview showed");
}

#[test]
fn a_free_3d_wire_preview_shows_the_terminal_it_drops_to() {
    let mut h = app(&format!("{BOX}\ncomponent {{\"family\":\"Smoke Detector\",\"at\":[4000,3000],\"offset\":0}}"));
    shortcut(&mut h, "3D");
    shortcut(&mut h, "EW");
    press(&mut h, "Free 3D");
    h.state_mut().beam_offset = "2400".into();
    let start = h.state().screen3([1000.0, 1000.0, 2400.0]);
    click_at(&mut h, start);
    // Hover the device: the free-run preview drops to its terminal at the mounting height.
    let at = h.state().screen3([4000.0, 3000.0, 3000.0]);
    h.hover_at(at);
    h.run();
    let texts = painted_text(&h);
    assert!(texts.iter().any(|t| t.contains("3000")), "the terminal height is tagged: {texts:?}");
    assert!(ids(&h, "wire").is_empty(), "a preview places nothing");
}

#[test]
fn a_free_3d_wire_started_on_a_wall_mounts_on_its_face() {
    let mut h = app(BOX);
    let south = find(&h, |e| matches!(e, Element::Wall(w) if w.start == P2(0.0, 0.0)));
    shortcut(&mut h, "3D");
    shortcut(&mut h, "EW");
    press(&mut h, "Free 3D");
    h.state_mut().beam_offset = "2400".into();
    // Two points on the south wall's outer face: the run stays on the face and mounts there, as the preview showed it.
    let (a, b) = (h.state().screen3([1000.0, -100.0, 2400.0]), h.state().screen3([3000.0, -100.0, 2400.0]));
    click_at(&mut h, a);
    click_at(&mut h, b);
    let wire = ids(&h, "wire")[0];
    let (g, mount, host) = {
        let m = &h.state().session.model;
        let Element::Wire(w) = m.elements.get(wire).unwrap() else { panic!("wire expected") };
        (m.run_geom(m.elements.get(wire).unwrap()).unwrap(), w.mount.clone(), m.guid(south))
    };
    assert_eq!(mount.as_ref().map(|m| m.host), Some(host), "the run mounts on the wall");
    let half = h.state().session.model.thickness(h.state().session.model.wall(south).unwrap()) / 2.0;
    assert_eq!(g.a[1], g.b[1], "the segment lies in the face, tangent to the wall");
    assert!((g.a[1].abs() - half).abs() <= 4.0, "the run lies on the face, its axis half its width off it: {g:?}");
    assert_eq!(h.state().session.model.check(), Ok(()));
}

#[test]
fn bimcraft_opens_low_voltage_and_places_a_fixture_lays_detectors_routes_a_wire_and_shows_coverage() {
    let mut h = bimcraft(&format!("{BOX}\nroom {{\"point\": [4000, 3000]}}"));
    press(&mut h, "Low Voltage");
    assert!(h.query_by_label("Lay Detectors").is_some(), "the Tools palette shows the Low Voltage tab's automation");
    // Place a fixture from the palette.
    press(&mut h, "Smoke Detector");
    click(&mut h, P2(2000.0, 2000.0));
    assert!(!ids(&h, "component").is_empty(), "a fixture is placed from the palette");
    // Lay detectors over the room.
    let room = find(&h, |e| matches!(e, Element::Room(_)));
    h.state_mut().selection = vec![room];
    press_ribbon(&mut h, "Fire Alarm", "Lay Detectors");
    press(&mut h, "Place Detectors");
    assert!(ids(&h, "component").len() > 1, "the grid lays detectors");
    // Route a wire from the palette.
    press(&mut h, "Wire");
    h.state_mut().chain = false;
    click(&mut h, P2(1000.0, 1000.0));
    click(&mut h, P2(6000.0, 1000.0));
    assert!(!ids(&h, "wire").is_empty(), "a wire is routed from the palette");
    // The Route Carriers and Electrical Lines panels are not hidden in BIMCraft's profile.
    assert!(h.query_by_label("Route Carriers").is_some(), "Route Carriers reaches the palette");
    assert!(h.query_by_label("Electrical Lines").is_some(), "Electrical Lines reaches the palette");
    // See coverage: the toggle turns the view's flag on.
    assert!(!h.state().graphics_shown().detector_coverage);
    press_ribbon(&mut h, "Fire Alarm", "Equipment Coverage");
    assert!(h.state().graphics_shown().detector_coverage, "the palette toggles coverage on");
    assert_eq!(h.state().session.model.check(), Ok(()));
}

#[test]
fn the_minimal_interface_lays_detectors_and_toggles_coverage_from_its_toolbox_and_find() {
    let mut h = app(&format!("{BOX}\nroom {{\"point\": [4000, 3000]}}"));
    h.state_mut().minimal = true;
    h.run();
    // The quick Lay Detectors button opens the dialog over the room.
    press(&mut h, "Lay Detectors");
    assert!(h.state().detector_dialog.is_some(), "the minimal toolbox lays detectors");
    press(&mut h, "Place Detectors");
    assert!(!ids(&h, "component").is_empty());
    // Find reaches the detector and coverage actions.
    type_into(&mut h, "Search tools", "Equipment Coverage");
    press(&mut h, "Equipment Coverage");
    assert!(h.state().graphics_shown().detector_coverage, "Find toggles coverage on");
    assert_eq!(h.state().session.model.check(), Ok(()));
}

#[test]
fn rev_still_lays_detectors_routes_a_wire_and_toggles_coverage() {
    let mut h = app(&format!("{BOX}\nroom {{\"point\": [4000, 3000]}}"));
    press(&mut h, "Low Voltage");
    press_ribbon(&mut h, "Fire Alarm", "Lay Detectors");
    press(&mut h, "Place Detectors");
    assert!(!ids(&h, "component").is_empty());
    press(&mut h, "Wire");
    h.state_mut().chain = false;
    click(&mut h, P2(1000.0, 1000.0));
    click(&mut h, P2(6000.0, 1000.0));
    assert!(!ids(&h, "wire").is_empty());
    // The tool's contextual tab hides the Low Voltage panels; the tab brings its commands back.
    press(&mut h, "Low Voltage");
    assert!(h.query_by_label("Route Carriers").is_some(), "Rev keeps Route Carriers");
    assert!(h.query_by_label("Electrical Lines").is_some(), "Rev keeps Electrical Lines");
    press_ribbon(&mut h, "Fire Alarm", "Equipment Coverage");
    assert!(h.state().graphics_shown().detector_coverage);
    assert_eq!(h.state().session.model.check(), Ok(()));
}

#[test]
fn the_bimcraft_options_bar_keeps_the_height_and_free_3d_controls() {
    let mut h = bimcraft(BOX);
    press(&mut h, "Low Voltage");
    press(&mut h, "Smoke Detector");
    assert!(h.query_by_label("Offset:").is_some(), "the placement height is reachable");
    shortcut(&mut h, "3D");
    assert!(h.query_by_label("Place on Face").is_some(), "Place on Face is reachable");
    shortcut(&mut h, "EW");
    assert!(h.query_by_label("Free 3D").is_some(), "Free 3D is reachable in BIMCraft's profile");
}

#[test]
fn the_detector_coverage_toggle_switches_the_active_views_flag() {
    let mut h = app(&format!("{BOX}\nroom {{\"point\": [4000, 3000]}}"));
    let room = find(&h, |e| matches!(e, Element::Room(_)));
    h.state_mut().session.execute("detectors", &json!({"room": room})).unwrap();
    press(&mut h, "Low Voltage");
    assert!(!h.state().graphics_shown().detector_coverage);
    press_ribbon(&mut h, "Fire Alarm", "Equipment Coverage");
    assert!(h.state().graphics_shown().detector_coverage, "the plan view's flag turns on");
    press_ribbon(&mut h, "Fire Alarm", "Equipment Coverage");
    assert!(!h.state().graphics_shown().detector_coverage, "and off again");
    // The View tab's graphics toggle does the same.
    press(&mut h, "View");
    press_ribbon(&mut h, "Graphics", "Equipment Coverage");
    assert!(h.state().graphics_shown().detector_coverage, "the View tab toggles coverage");
}

#[test]
fn a_selected_detector_shows_its_coverage_disk_in_3d() {
    let mut h = app(&format!("{BOX}\nroom {{\"point\": [4000, 3000]}}"));
    let room = find(&h, |e| matches!(e, Element::Room(_)));
    let placed = h.state_mut().session.execute("detectors", &json!({"room": room})).unwrap();
    let detector = placed["ids"][0].as_u64().unwrap();
    shortcut(&mut h, "3D");
    h.run();
    let ring = egui::Color32::from_rgb(180, 65, 50);
    let disks = |h: &Harness<BimApp>| {
        fn walk(s: &egui::Shape, ring: egui::Color32, n: &mut usize) {
            match s {
                egui::Shape::LineSegment { stroke, .. } if stroke.color == ring => *n += 1,
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, ring, n)),
                _ => {}
            }
        }
        let mut n = 0;
        h.output().shapes.iter().for_each(|c| walk(&c.shape, ring, &mut n));
        n
    };
    let before = disks(&h);
    h.state_mut().selection = vec![detector];
    h.run();
    assert!(disks(&h) > before, "selecting a detector draws its coverage disk in 3D");
}

#[test]
fn drawing_bends_by_hand_starts_a_new_cable_at_each_device() {
    let mut h = app(&format!(
        "{BOX}\ncomponent {{\"family\":\"Smoke Detector\",\"at\":[2000,2600]}}\ncomponent {{\"family\":\"Smoke Detector\",\"at\":[4000,2600]}}\ncomponent {{\"family\":\"Smoke Detector\",\"at\":[6200,3600]}}"
    ));
    press(&mut h, "Low Voltage");
    press(&mut h, "Wire");
    h.state_mut().chain = true;
    for point in [P2(2000.0, 2600.0), P2(4000.0, 2600.0), P2(5000.0, 4300.0), P2(6200.0, 3600.0)] {
        click(&mut h, point);
    }
    let model = &h.state().session.model;
    let mut pairs = std::collections::BTreeMap::<_, Vec<_>>::new();
    for (_, guid, element) in model.elements.with_guids() {
        if let Element::Wire(wire) = element
            && wire.feeder.is_none()
        {
            pairs.entry(wire.route.unwrap_or(guid)).or_default().extend(wire.connections.iter().map(|c| c.device));
        }
    }
    let main_wires = model.elements.values().filter(|e| matches!(e, Element::Wire(w) if w.feeder.is_none())).count();
    assert_eq!(main_wires, 3, "only the clicked segments are drawn");
    assert_eq!(pairs.len(), 2);
    assert!(pairs.values().all(|devices| devices.len() == 2));
    assert_eq!(pairs.values().flatten().collect::<std::collections::BTreeSet<_>>().len(), 3);
    assert_eq!(model.check(), Ok(()));
}

#[test]
fn sks_connect_uses_the_selected_devices_and_shows_the_numbered_link() {
    let mut h = app(&format!(
        "{BOX}\ncomponent {{\"family\":\"Network Switch\",\"type\":\"8 ports\",\"at\":[2000,1000]}}\ncomponent {{\"family\":\"Patch Panel\",\"type\":\"24 ports\",\"at\":[2600,1000]}}"
    ));
    let devices = ids(&h, "component");
    press(&mut h, "Data");
    h.state_mut().selection = devices;
    press(&mut h, "Connect Ports");
    assert!(h.state().sks_dialog.is_some());
    h.state_mut().sks_dialog.as_mut().unwrap().set_test_ports(3, 7);
    h.run();
    press(&mut h, "Connect");
    let out = h.state_mut().session.execute("sks_network", &json!({})).unwrap();
    assert_eq!(out["rows"][0]["switch"]["port"], 3);
    assert_eq!(out["rows"][0]["patch"]["port"], 7);
    assert_eq!(h.state().session.model.check(), Ok(()));
}

#[test]
fn auto_route_uses_all_selected_devices_and_the_entered_height() {
    let mut h = bimcraft(&format!(
        "{BOX}\ncomponent {{\"family\":\"Motion Detector\",\"at\":[2000,2600]}}\ncomponent {{\"family\":\"Motion Detector\",\"at\":[4000,2600]}}\ncomponent {{\"family\":\"Motion Detector\",\"at\":[6200,3600]}}"
    ));
    let devices = ids(&h, "component");
    press(&mut h, "Low Voltage");
    h.state_mut().selection = vec![devices[0], devices[2], devices[1]];
    h.run();
    press(&mut h, "Auto-route Wires");
    assert!(h.state().network_dialog.is_some(), "the command opens the route dialog");
    type_into(&mut h, "Routing Height", "2345 mm");
    assert!(ids(&h, "wire").is_empty());
    // The inspector behind the modal also has an Apply button.
    let apply = h.get_all_by_label("Apply").last().expect("route dialog Apply button").rect().center();
    click_at(&mut h, apply);
    assert!(h.state().network_dialog.is_none());
    let m = &h.state().session.model;
    let mut pairs = std::collections::BTreeMap::<_, Vec<_>>::new();
    for (_, guid, element) in m.elements.with_guids() {
        if let Element::Wire(wire) = element
            && wire.feeder.is_none()
        {
            assert!(wire.offset == 2345.0 || wire.end_offset == Some(2345.0));
            let pair = pairs.entry(wire.route.unwrap_or(guid)).or_default();
            pair.extend(wire.connections.iter().map(|c| c.device));
        }
    }
    let mut actual = pairs.into_values().collect::<Vec<_>>();
    let g = |index: usize| m.guid(devices[index]);
    let mut expected = vec![vec![g(0), g(2)], vec![g(2), g(1)]];
    actual.sort();
    expected.sort();
    assert_eq!(actual, expected);
    assert_eq!(m.check(), Ok(()));
}

#[test]
fn picking_a_tray_span_on_plan_keeps_it_a_preview_until_confirmed() {
    let mut h = app(&format!("{BOX}\ncable_carrier {{\"points\":[[1000,2000],[7000,2000]],\"offset\":2400,\"type\":\"Tray 100 x 50\"}}"));
    h.state_mut().selection = ids(&h, "cablecarrier");
    h.state_mut().act(crate::context::Action::DrawWireInCarrier);
    h.run();
    press(&mut h, "Pick Entry and Exit on Plan");
    click(&mut h, P2(5000.0, 2000.0));
    click(&mut h, P2(3000.0, 2000.0));
    assert!(ids(&h, "wire").is_empty());
    assert!(!h.state().picking_tray_span());
    press(&mut h, "Place Cable");
    let model = &h.state().session.model;
    let wire = model.elements.get(ids(&h, "wire")[0]).unwrap();
    let axis = model.run_geom(wire).unwrap();
    assert!((axis.a[0] - 5000.0).abs() < 1.0, "{axis:?}");
    assert!((axis.b[0] - 3000.0).abs() < 1.0, "{axis:?}");
}

#[test]
fn choosing_an_incoming_cable_at_a_shared_tray_entry_preserves_its_route() {
    let mut h = app(r#"
parameter {"name":"Mark","kind":"text","categories":["wire"]}
@a = wire {"points":[[-2000,0],[0,0]],"offset":2400}
@b = wire {"points":[[0,-2000],[0,0]],"offset":2400}
modify {"id":"@a.ids.0","params":{"Mark":"Cable A"}}
modify {"id":"@b.ids.0","params":{"Mark":"Cable B"}}
cable_carrier {"points":[[0,0],[6000,0]],"offset":2400,"type":"Tray 100 x 50"}
"#);
    let wires = ids(&h, "wire");
    h.state_mut().selection = ids(&h, "cablecarrier");
    h.state_mut().act(crate::context::Action::DrawWireInCarrier);
    h.run();
    press(&mut h, "Continue the cable ending at entry");
    assert_eq!(ids(&h, "wire").len(), 2);
    h.get_by_label_contains("Cable B ·").click_accesskit();
    h.run();
    press(&mut h, "Place Cable");
    let now = ids(&h, "wire");
    let model = &h.state().session.model;
    assert_eq!(now.len(), 3);
    assert_eq!(model.elements.get(now[2]).unwrap().run().unwrap().route, Some(model.guid(wires[1])));
    assert!(model.elements.get(wires[0]).unwrap().run().unwrap().route.is_none());
}

#[test]
fn selecting_a_cable_by_mark_for_attachment_and_undoing_keeps_its_journal() {
    let mut h = app(r#"
parameter {"name":"Mark","kind":"text","categories":["wire"]}
@a = wire {"points":[[100,0],[5500,0]],"offset":2400,"system":"ots"}
@b = wire {"points":[[800,12],[3600,12]],"offset":2400,"system":"ots"}
modify {"id":"@a.ids.0","params":{"Mark":"OTS-01"}}
modify {"id":"@b.ids.0","params":{"Mark":"OTS-02"}}
cable_carrier {"points":[[0,0],[6000,0]],"offset":2400,"type":"Tray 100 x 50","system":"ots"}
"#);
    let wires = ids(&h, "wire");
    let tray = ids(&h, "cablecarrier")[0];
    let before = h.state_mut().session.execute("cable_journal", &json!({"scope":"project"})).unwrap();
    h.state_mut().selection = vec![tray];
    h.state_mut().act(crate::context::Action::AttachExistingWire);
    h.run();
    press(&mut h, "OTS-02");
    press(&mut h, "Attach Selected Wires");
    let m = &h.state().session.model;
    assert_eq!(m.run_of(wires[1]).unwrap().carrier, Some(m.guid(tray)));
    assert!(m.run_of(wires[0]).unwrap().carrier.is_none());
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    assert!(h.state().session.model.run_of(wires[1]).unwrap().carrier.is_none());
    assert_eq!(h.state_mut().session.execute("cable_journal", &json!({"scope":"project"})).unwrap(), before);
}

#[test]
fn a_crossing_wire_stays_free_until_its_last_click_snaps_to_a_cable() {
    let mut h = app(&format!("{BOX}\nwire {{\"points\":[[1000,3000],[7000,3000]],\"system\":\"sps\",\"offset\":900}}"));
    press(&mut h, "Low Voltage");
    press(&mut h, "Wire");
    h.state_mut().chain = false;
    click(&mut h, P2(1800.0, 1500.0));
    click(&mut h, P2(1800.0, 4400.0));
    assert!(ids(&h, "component").is_empty());
    let before = h.state().session.model.to_json().unwrap();
    click(&mut h, P2(4300.0, 1500.0));
    click(&mut h, P2(4300.0, 3000.0));
    assert_eq!(ids(&h, "component").len(), 1);
    assert_eq!(ids(&h, "wire").len(), 4);
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    assert_eq!(h.state().session.model.to_json().unwrap(), before);
}
