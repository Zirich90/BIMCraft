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
    h.state_mut().interface = crate::settings::Interface::Minimal;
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
fn sks_connect_patches_a_camera_through_the_matching_panel_channel() {
    let mut h = app(&format!(
        "{BOX}\ncomponent {{\"family\":\"Camera\",\"at\":[2000,1800]}}\ncomponent {{\"family\":\"Patch Panel\",\"type\":\"24 ports\",\"at\":[2600,1000]}}\ncomponent {{\"family\":\"Network Switch\",\"type\":\"8 ports\",\"at\":[2000,1000]}}"
    ));
    let [camera, panel, switch]: [Id; 3] = ids(&h, "component").try_into().unwrap();
    press(&mut h, "Data");
    for (ends, ports) in [([camera, panel], [1, 7]), ([panel, switch], [7, 3])] {
        h.state_mut().selection = ends.to_vec();
        press(&mut h, "Connect Ports");
        h.state_mut().sks_dialog.as_mut().unwrap().set_test_ports(ports[0], ports[1]);
        h.run();
        press(&mut h, "Connect");
    }
    let out = h.state_mut().session.execute("sks_network", &json!({})).unwrap();
    let row = &out["rows"][0];
    assert_eq!(row["switch"]["device"], switch);
    assert_eq!(row["switch"]["port"], 3);
    assert_eq!(row["patch"]["port"], 7);
    assert_eq!(row["outlet"]["device"], camera);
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
    assert!(h.query_by_label_contains("Capacity used before and after").is_some());
    assert!(h.query_by_label_contains("Length · 2.800 m → 2.800 m").is_some());
    assert!(h.state().session.model.run_of(wires[1]).unwrap().carrier.is_none());
    press(&mut h, "Attach Selected Wires");
    let m = &h.state().session.model;
    assert_eq!(m.run_of(wires[1]).unwrap().carrier, Some(m.guid(tray)));
    assert!(m.run_of(wires[0]).unwrap().carrier.is_none());
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    assert!(h.state().session.model.run_of(wires[1]).unwrap().carrier.is_none());
    assert_eq!(h.state_mut().session.execute("cable_journal", &json!({"scope":"project"})).unwrap(), before);
}

#[test]
fn focus_attachment_preview_blocks_joint_overfill_then_refreshes() {
    use egui_kittest::kittest::NodeT;
    let mut h = app(r#"
type {"category":"cablecarrier","name":"Small","width":10,"depth":10}
wire {"points":[[0,0],[2000,0]],"offset":2400}
wire {"points":[[0,1],[2000,1]],"offset":2400}
cable_carrier {"points":[[0,0],[2000,0]],"offset":2400,"type":"Small"}
cable_carrier_check {"mode":"warn","fill_percent":20,"configure":true}
"#);
    let wires = ids(&h, "wire");
    h.state_mut().selection = ids(&h, "cablecarrier");
    h.state_mut().act(crate::context::Action::AttachExistingWire);
    h.run();
    let before = h.state().session.model.clone();
    for id in &wires {
        press(&mut h, &format!("Wire {id}"));
    }
    assert!(h.get_by_label("Attach Selected Wires").accesskit_node().is_disabled());
    assert!(h.query_by_label_contains("Insufficient carrier capacity").is_some());
    assert!(std::sync::Arc::ptr_eq(&before, &h.state().session.model));
    h.state_mut().run("cable_carrier_check", json!({"mode":"warn","fill_percent":100,"configure":true})).unwrap();
    h.run();
    assert!(h.query_by_label_contains("Review the updated preview").is_some());
    let before = h.state().session.model.clone();
    press(&mut h, "Attach Selected Wires");
    assert!(wires.iter().all(|id| h.state().session.model.run_of(*id).unwrap().carrier.is_some()));
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, before);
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

#[test]
fn focus_carrier_preview_keeps_the_selected_route_and_undo_restores_it() {
    let mut h = app(r#"wire {"points":[[0,0],[3000,0],[3000,2000]],"system":"sps"}
wire {"points":[[0,5000],[3000,5000]],"system":"ots"}"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    let wires = ids(&h, "wire");
    h.state_mut().selection = vec![wires[0], wires[2]];
    h.run();
    press(&mut h, "Carrier Layout");
    assert!(h.state().network_dialog.is_none());
    h.state_mut().selection = vec![wires[0]];
    h.run();
    press(&mut h, "Select Entire Cable Route");
    assert_eq!(h.state().selection.len(), 2);
    press(&mut h, "Preview Carriers for Entire Route");
    press(&mut h, "Preview");
    assert!(ids(&h, "cablecarrier").is_empty());
    press(&mut h, "Apply");
    assert_eq!(ids(&h, "cablecarrier").len(), 2);
    assert!(h.state().session.model.elements.get(wires[2]).unwrap().run().unwrap().carrier.is_none());
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert!(ids(&h, "cablecarrier").is_empty());
    assert_eq!(h.state().session.model.check(), Ok(()));
}

#[test]
fn focus_carrier_rejects_fire_circuit_in_both_previews() {
    use egui_kittest::kittest::NodeT;
    let mut h = app(r#"
@tray = cable_carrier {"points":[[0,0],[6000,0]],"offset":2400,"type":"Tray 100 x 50"}
wire {"in_carrier":"@tray.ids.0","system":"ots"}
wire {"points":[[500,0],[5000,0]],"offset":2400,"system":"sps"}
"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().wire_system = Some(bimcraft_core::low_voltage::systems::System::Sps);
    h.state_mut().selection = ids(&h, "cablecarrier");
    let before = h.state().session.model.clone();
    for (action, button) in [(Action::DrawWireInCarrier, "Place Cable"), (Action::AttachExistingWire, "Attach Selected Wires")] {
        h.state_mut().act(action);
        h.run();
        assert!(h.query_by_label_contains("Sharing this carrier is not permitted").is_some());
        assert!(h.get_by_label(button).accesskit_node().is_disabled());
        key(&mut h, Key::Escape);
    }
    assert!(Arc::ptr_eq(&before, &h.state().session.model));
}

#[test]
fn focus_carrier_new_cable_shows_open_end_and_returns_to_host() {
    let mut h = app(r#"cable_carrier {"points":[[0,0],[6000,0]],"offset":2400,"type":"Tray 100 x 50","system":"sps"}"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    let tray = ids(&h, "cablecarrier")[0];
    h.state_mut().selection = vec![tray];
    h.run();
    press(&mut h, "Draw Cable in Carrier");
    type_into(&mut h, "Entry from carrier start", "1000 mm");
    type_into(&mut h, "Exit from carrier start", "4000 mm");
    press(&mut h, "Place Cable");
    assert_eq!(h.state().selection, ids(&h, "wire"));
    assert!(h.query_by_label_contains("Open end").is_some());
    press(&mut h, "Select host carrier");
    assert_eq!(h.state().selection, vec![tray]);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert!(ids(&h, "wire").is_empty());
    assert_eq!(ids(&h, "cablecarrier"), vec![tray]);
}

#[test]
fn sks_trace_from_plan_keeps_selection_and_refreshes_highlights_through_undo() {
    use bimcraft_core::low_voltage::sks::{Endpoint, PortSide, TraceIssue};
    let mut h = app(&format!(
        "{BOX}\ncomponent {{\"family\":\"Camera\",\"at\":[2000,1800]}}\ncomponent {{\"family\":\"Patch Panel\",\"type\":\"24 ports\",\"at\":[2600,1000]}}\ncomponent {{\"family\":\"Network Switch\",\"type\":\"8 ports\",\"at\":[2000,1000]}}"
    ));
    let [camera, panel, switch]: [Id; 3] = ids(&h, "component").try_into().unwrap();
    let app = h.state_mut();
    app.session.execute("parameter", &json!({"name":"Mark","kind":"text","categories":["component"]})).unwrap();
    app.session.execute("modify", &json!({"id":switch,"params":{"Mark":"SW-01"}})).unwrap();
    let rear = app.session.execute("sks_connect", &json!({"from":{"device":camera},"to":{"device":panel,"port":7},"route":true})).unwrap();
    let front = app
        .session
        .execute("sks_connect", &json!({"from":{"device":panel,"port":7},"to":{"device":switch,"port":3},"route":true}))
        .unwrap();
    app.selection = vec![camera];
    h.run();
    let at = h.state().screen(P2(4000., 3000.));
    assert_eq!(offered(&mut h, at, &["Trace Structured Cabling"]), ["Trace Structured Cabling"]);
    choose_item(&mut h, "Trace Structured Cabling");
    let app = h.state_mut();
    let path = app.sks_trace_path().unwrap();
    let segments: Vec<_> = path.segments().collect();
    assert!(!segments.is_empty());
    assert_eq!(path.start, Endpoint { device: camera, port: 1, side: PortSide::Outlet });
    assert!(path.has_port(Endpoint { device: switch, port: 3, side: PortSide::Switch }));
    assert!(!path.has_port(Endpoint { device: switch, port: 4, side: PortSide::Switch }));
    assert_eq!(app.selection, [camera], "highlighting leaves the edit selection alone");
    h.run();
    assert!(h.get_by_label("Channel connected").rect().is_positive());
    assert!(h.query_by_label(&format!("Camera №{camera} · RJ45 01")).is_some());
    assert!(h.query_by_label(&format!("SW-01 №{switch} · RJ45 03")).is_some());

    let app = h.state_mut();
    app.session.execute("delete", &json!({"id":front["id"]})).unwrap();
    let path = app.sks_trace_path().unwrap();
    assert_eq!(path.issue, Some(TraceIssue::MissingFront));
    assert_eq!(json!(path.segments().collect::<Vec<_>>()), rear["segments"]);
    app.session.execute("undo", &json!({})).unwrap();
    assert_eq!(app.sks_trace_path().unwrap().segments().collect::<Vec<_>>(), segments);
    app.session.execute("delete", &json!({"id":camera})).unwrap();
    assert!(app.sks_trace_path().is_none());
    app.session.execute("undo", &json!({})).unwrap();
    assert_eq!(app.sks_trace_path().unwrap().segments().collect::<Vec<_>>(), segments);
}

#[test]
fn sks_reports_show_journal_and_trace_cabinet_channels_after_undo() {
    let mut h = app(&format!(
        "{BOX}\ncomponent {{\"family\":\"Rack\",\"at\":[2000,1000]}}\ncomponent {{\"family\":\"Patch Panel\",\"type\":\"24 ports\",\"at\":[2500,1000]}}\ncomponent {{\"family\":\"Network Switch\",\"type\":\"8 ports\",\"at\":[2000,1000]}}"
    ));
    let [rack, panel, switch]: [Id; 3] = ids(&h, "component").try_into().unwrap();
    let app = h.state_mut();
    for (device, slot) in [(panel, 5), (switch, 3)] {
        app.session.execute("rack_layout", &json!({"cabinet":rack,"device":device,"slot":slot})).unwrap();
    }
    let front = app.session.execute("sks_connect", &json!({"from":{"device":panel,"port":7},"to":{"device":switch,"port":3}})).unwrap();
    app.session.execute("patch_cord_length", &json!({"panel":panel,"length_mm":1500})).unwrap();
    app.interface = crate::settings::Interface::Engineer;
    h.set_size(egui::vec2(1920., 1080.));
    h.run();
    press(&mut h, "SKS Cable Journal");
    assert!(h.query_by_label("Patch cord").is_some());
    assert!(h.query_by_label("Not routed").is_some());
    assert!(h.get_by_label("Export XLSX").rect().left() >= 435.);
    h.state_mut().open_sks_reports(Some(rack));
    h.run();
    assert!(h.query_by_label("Missing rear cable").is_some());
    assert!(h.query_by_label("1.5").is_some());
    let mark = format!("№{panel}-07");
    h.get_by_label(mark.as_str()).click_accesskit();
    h.run();
    assert!(h.get_by_label("Export XLSX").rect().left() >= 435.);
    assert_eq!(h.state_mut().sks_trace_path().unwrap().issue, Some(bimcraft_core::low_voltage::sks::TraceIssue::MissingRear));

    h.state_mut().session.execute("delete", &json!({"id":front["id"]})).unwrap();
    h.run();
    assert!(h.query_by_label("No rows to show").is_some());
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    h.run();
    assert!(h.query_by_label("Missing rear cable").is_some());
}

#[test]
fn sks_dispatcher_traces_the_exact_incomplete_channel_and_refreshes_after_undo() {
    let mut h = app(&format!(
        "{BOX}\ncomponent {{\"family\":\"Data Outlet\",\"type\":\"Low 300\",\"at\":[1000,1000]}}\ncomponent {{\"family\":\"Patch Panel\",\"type\":\"24 ports\",\"at\":[2500,1000]}}\ncomponent {{\"family\":\"Network Switch\",\"type\":\"8 ports\",\"at\":[2000,1000]}}"
    ));
    let [outlet, panel, switch]: [Id; 3] = ids(&h, "component").try_into().unwrap();
    let app = h.state_mut();
    app.interface = crate::settings::Interface::Engineer;
    app.session.execute("sks_connect", &json!({"from":{"device":outlet,"port":1},"to":{"device":panel,"port":7}})).unwrap();
    app.session.execute("sks_connect", &json!({"from":{"device":panel,"port":8},"to":{"device":switch,"port":3}})).unwrap();
    h.set_size(egui::vec2(1920., 1080.));
    h.run();
    press(&mut h, "Systems");
    press(&mut h, "Network issues");
    let missing_front = "Break: no patch cord on the front port.";
    let missing_rear = "Break: no cable on the rear port.";
    assert!(h.query_by_label_contains(missing_front).is_some());
    assert!(h.query_by_label_contains(missing_rear).is_some());
    // The two incomplete channels are independent, so joining channel 7 leaves channel 8 as a warning.
    h.state_mut().session.execute("sks_connect", &json!({"from":{"device":panel,"port":7},"to":{"device":switch,"port":4}})).unwrap();
    h.run();
    assert!(h.query_by_label_contains(missing_front).is_none());
    assert!(h.query_by_label_contains(missing_rear).is_some());
    press(&mut h, "Structured Cabling Trace");
    assert_eq!(h.state_mut().sks_trace_path().unwrap().start.port, 8);
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    h.run();
    assert!(h.query_by_label_contains(missing_front).is_some());
}

#[test]
fn equipment_marking_focus_previews_applies_and_keeps_selection_scope() {
    use egui_kittest::kittest::NodeT;

    let mut h = app(&format!(
        "{BOX}\ncomponent {{\"family\":\"Camera\",\"at\":[2000,1000]}}\ncomponent {{\"family\":\"Camera\",\"at\":[2500,1000]}}"
    ));
    let [first, second]: [Id; 2] = ids(&h, "component").try_into().unwrap();
    let app = h.state_mut();
    app.interface = crate::settings::Interface::Engineer;
    app.selection = vec![second];
    h.set_size(egui::vec2(1360., 900.));
    h.run();
    press(&mut h, "Equipment Marking");
    assert!(h.query_by_label(&format!("#{second} · Camera")).is_some());
    assert!(h.query_by_label(&format!("#{first} · Camera")).is_none());
    assert!(h.query_by_label("— → CAM-001").is_some());
    h.get_all_by_label("Apply")
        .find(|button| !button.accesskit_node().is_disabled())
        .expect("the marking dialog has an enabled Apply button")
        .click();
    h.run();
    let m = &h.state().session.model;
    assert_eq!(m.elements.get(first).unwrap().params().unwrap().get("Mark"), None);
    assert_eq!(m.elements.get(second).unwrap().params().unwrap()["Mark"], "CAM-001");
    assert_eq!(m.elements.get(second).unwrap().params().unwrap()["Equipment Address"], "SOT-001");
}

#[test]
fn equipment_marking_lists_conflicts_first_and_keeps_controls_still_during_edits() {
    let mut h = app(&format!(
        "{BOX}\ncomponent {{\"family\":\"Camera\",\"at\":[2000,1000]}}\ncomponent {{\"family\":\"Camera\",\"at\":[2500,1000]}}\ncomponent {{\"family\":\"Camera\",\"at\":[3000,1000]}}"
    ));
    let [first, second, third]: [Id; 3] = ids(&h, "component").try_into().unwrap();
    let app = h.state_mut();
    app.interface = crate::settings::Interface::Engineer;
    app.selection.clear();
    app.session.execute("parameter", &json!({"name":"Mark","kind":"text","categories":["component"]})).unwrap();
    app.session.execute("modify", &json!({"ids":[second,third],"params":{"Mark":"DUP"}})).unwrap();
    h.set_size(egui::vec2(1920., 1080.));
    h.run();
    press(&mut h, "Equipment Marking");
    let row = |id| format!("#{id} · Camera");
    assert!(h.get_by_label(&row(second)).rect().top() < h.get_by_label(&row(first)).rect().top());
    assert!(h.get_by_label(&row(third)).rect().top() < h.get_by_label(&row(first)).rect().top());
    let coordinates =
        |h: &Harness<BimApp>| [h.get_by_role_and_label(Role::TextInput, "Mark").rect().top(), h.get_by_label("Apply").rect().top()];
    let before = coordinates(&h);
    pick(&mut h, Role::RadioButton, "Fill blanks and fix duplicates");
    for (was, now) in before.into_iter().zip(coordinates(&h)) {
        assert!((now - was).abs() < 2., "control shifted from {was} to {now}");
    }
    type_role(&mut h, Role::TextInput, "Mark", "CAM-");
    press(&mut h, "Preview");
    assert!(h.query_by_label("Mark · Use exactly one {n} token, or use {pos} or {addr} without {n}.").is_some());
    for (was, now) in before.into_iter().zip(coordinates(&h)) {
        assert!((now - was).abs() < 2., "control shifted from {was} to {now}");
    }
}

#[test]
fn equipment_marking_requires_explicit_project_scope_from_ineligible_selection() {
    let mut h = app(&format!(
        "{BOX}\ncomponent {{\"family\":\"Chair\",\"at\":[2000,1000]}}\ncomponent {{\"family\":\"Camera\",\"at\":[2500,1000]}}"
    ));
    let [chair, camera]: [Id; 2] = ids(&h, "component").try_into().unwrap();
    let app = h.state_mut();
    app.interface = crate::settings::Interface::Engineer;
    app.selection = vec![chair];
    h.set_size(egui::vec2(1360., 900.));
    h.run();
    press(&mut h, "Equipment Marking");
    assert!(
        h.query_by_label("No eligible equipment selected. Choose Whole project or select equipment before opening this tool.").is_some()
    );
    assert!(h.query_by_label(&format!("#{camera} · Camera")).is_none());
    pick(&mut h, Role::RadioButton, "Whole project");
    press(&mut h, "Preview");
    assert!(h.query_by_label(&format!("#{camera} · Camera")).is_some());
}

#[test]
fn equipment_marking_focus_switches_to_network_order_and_preserves_it_with_templates() {
    let mut h = app(&format!(
        r#"{BOX}
@last = component {{"family":"Smoke Detector","at":[3000,1000]}}
@first = component {{"family":"Smoke Detector","at":[2000,1000]}}
@source = component {{"family":"Fire Alarm Panel","at":[1000,1000]}}
electrical_line {{"source":"@source","devices":["@first","@last"],"profile":"sps"}}"#
    ));
    let [last, first, source]: [Id; 3] = ids(&h, "component").try_into().unwrap();
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().selection.clear();
    h.set_size(egui::vec2(1360., 900.));
    h.run();
    press(&mut h, "Equipment Marking");
    let top = |h: &Harness<BimApp>, id, family| h.get_by_label(&format!("#{id} · {family}")).rect().top();
    assert!(top(&h, last, "Smoke Detector") < top(&h, first, "Smoke Detector"));
    pick(&mut h, Role::RadioButton, "By network");
    press(&mut h, "Preview");
    assert!(top(&h, source, "Fire Alarm Panel") < top(&h, first, "Smoke Detector"));
    assert!(top(&h, first, "Smoke Detector") < top(&h, last, "Smoke Detector"));
    type_role(&mut h, Role::TextInput, "Equipment Address", "P{pos:02}");
    press(&mut h, "Preview");
    for position in 1..=3 {
        assert!(h.query_by_label(&format!("— → P{position:02}")).is_some());
    }
    h.get_by_role_and_label(Role::Button, "Remember Templates").click();
    h.run();
    assert_eq!(h.state().marking_templates.order, bimcraft_core::low_voltage::marking::Order::Network);
    press(&mut h, "Close");
    press(&mut h, "Equipment Marking");
    assert!(top(&h, first, "Smoke Detector") < top(&h, last, "Smoke Detector"));
}

#[test]
fn network_directory_finds_selection_and_opens_the_same_object_in_properties() {
    let mut h = app(r#"
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[2500,0]}
electrical_line {"source":"@a","devices":["@b"],"profile":"sps"}
"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    let device = find(&h, |e| matches!(e,Element::Component(c) if c.family=="Smoke Detector"));
    h.state_mut().selection = vec![device];
    h.run();
    press(&mut h, "Systems");
    press(&mut h, "Find selection");
    let label = format!("#{device}  SPS-2 · Smoke Detector");
    assert!(h.query_by_label(&label).is_some());
    h.state_mut().selection.clear();
    h.run();
    press(&mut h, &label);
    assert_eq!(h.state().selection, vec![device]);
    assert_eq!(h.state().network_highlight().unwrap(), &[device].into_iter().collect());
    assert!(h.query_by_label("Object properties").is_some());
    press(&mut h, "Navigator");
    assert!(h.query_by_label("Find selection").is_none());
}

#[test]
fn network_directory_highlight_and_visibility_follow_plan_and_3d_without_changing_selection_or_model() {
    use bimcraft_core::{graphics::Look, render};
    let mut h = app(r#"
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[2500,0]}
@c = component {"family":"Smoke Detector","at":[4000,0]}
modify {"id":"@a","systems":["sps","soue_light","ots"]}
@tray = cable_carrier {"points":[[0,500],[4000,500]]}
@wire = wire {"in_carrier":"@tray.ids.0","system":"sps"}
@other = wire {"in_carrier":"@tray.ids.0","system":"soue_light"}
@free = wire {"points":[[0,800],[4000,800]]}
electrical_line {"source":"@a","devices":["@b"],"branches":[{"from":"@b","devices":["@c"]}],"profile":"sps","ring_to":"@a","segments":["@wire.ids.0"]}
electrical_line {"source":"@a","devices":["@c"],"profile":"soue_light","segments":["@other.ids.0"]}
"#);
    let [a, b, c]: [Id; 3] = ids(&h, "component").try_into().unwrap();
    let [wire, other, free]: [Id; 3] = ids(&h, "wire").try_into().unwrap();
    let tray = ids(&h, "cablecarrier")[0];
    let ring = find(&h, |e| matches!(e, Element::ElectricalLine(l) if l.ring_to.is_some()));
    let plan = h.state().sheet;
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.set_size(egui::vec2(1360., 900.));
    h.state_mut().run("modify", json!({"id":100000,"graphics":{"engineering":true}}));
    h.state_mut().selection = vec![b];
    h.state_mut().temp_hide(false);
    let original = h.state().session.model.clone();
    h.state_mut().selection = vec![a];
    h.run();
    press(&mut h, "Systems");
    press(&mut h, &format!("Ring line  #{ring}"));
    let lit = |h: &Harness<BimApp>| h.state().network_highlight().unwrap().clone();
    assert_eq!(lit(&h), [a, b, c, tray, wire].into());
    assert_eq!(h.state().selection, [a]);

    let check = |h: &mut Harness<BimApp>, sheet: Sheet, shown: &[Id], hidden: &[Id]| {
        h.state_mut().open_sheet(sheet);
        let m = h.state_mut().view_model();
        let look = match sheet {
            Sheet::Plan(level) => Look::of(&m, level),
            _ => Look::of_3d(&m),
        };
        if let Sheet::Plan(level) = sheet {
            let drawing = render::draw(&m, level, render::plan_fit(&m, level, 900, 700, false));
            assert!(!hidden.iter().any(|id| drawing.owners.contains(&Some(*id))), "hidden owner in the plan");
        }
        for id in shown {
            assert!(look.shows(*id), "{sheet:?} should show {id}");
        }
        for id in hidden {
            assert!(!look.shows(*id), "{sheet:?} should hide {id}");
        }
        assert!(std::sync::Arc::ptr_eq(&original, &h.state().session.model));
        h.run();
    };
    check(&mut h, Sheet::View3D, &[a, b, c, tray, wire, other, free], &[]);
    assert_eq!(lit(&h), [a, b, c, tray, wire].into());
    press(&mut h, "Isolate network");
    check(&mut h, plan, &[a, c, tray, wire], &[b, other, free]);
    check(&mut h, Sheet::View3D, &[a, b, c, tray, wire], &[other, free]);
    press(&mut h, "Hide network");
    check(&mut h, plan, &[other, free], &[a, b, c, tray, wire]);
    check(&mut h, Sheet::View3D, &[other, free], &[a, b, c, tray, wire]);
    press(&mut h, "Restore network visibility");
    press(&mut h, "Clear network highlight");
    assert!(h.state().network_highlight().is_none());
    check(&mut h, plan, &[a, c, tray, wire, other, free], &[b]);
    check(&mut h, Sheet::View3D, &[a, b, c, tray, wire, other, free], &[]);
}

#[test]
fn network_directory_group_preview_does_not_edit_until_applied() {
    let mut h = app(r#"
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[2500,0]}
@wire = wire {"points":[[0,0],[2500,0]],"system":"sps"}
electrical_line {"source":"@a","devices":["@b"],"profile":"sps","segments":["@wire.ids.0"]}
"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.set_size(egui::vec2(1360., 900.));
    h.run();
    let line = ids(&h, "electricalline")[0];
    press(&mut h, "Systems");
    press(&mut h, &format!("Radial line  #{line}"));
    press(&mut h, "Select branch");
    assert_eq!(h.state().selection.len(), 3);
    let before = h.state().session.model.clone();
    press(&mut h, "Edit group");
    press(&mut h, "Material takeoff system");
    press(&mut h, "Preview");
    assert!(std::sync::Arc::ptr_eq(&before, &h.state().session.model));
    press(&mut h, "Apply group");
    for id in ids(&h, "component") {
        assert!(matches!(h.state().session.model.elements.get(id), Some(Element::Component(c)) if c.systems.len()==1));
    }
    h.state_mut().run("undo", json!({}));
    assert_eq!(h.state().session.model.to_json().unwrap(), before.to_json().unwrap());
}

#[test]
fn focus_group_preview_matches_twelve_percent_and_drops_on_selection_change() {
    let mut h = app(r#"wire {"points":[[0,0],[2500,0],[2500,1000]],"system":"sps"}"#);
    let wires = ids(&h, "wire");
    let a = h.state_mut();
    a.interface = crate::settings::Interface::Engineer;
    a.selection = vec![wires[0]];
    let before = a.session.model.clone();
    let history = a.session.history().len();
    let rev = a.session.revision();
    a.network_group = Some(crate::low_voltage_ui::group::Editor::new(rev, &before, &a.selection));
    h.run();
    press(&mut h, "Cable reserve (%)");
    type_role(&mut h, egui::accesskit::Role::SpinButton, "Cable reserve (%)", "12");
    press(&mut h, "Preview");
    assert!(h.query_by_label_contains("3.500 m → 3.920 m").is_some());
    assert!(std::sync::Arc::ptr_eq(&before, &h.state().session.model));
    assert_eq!(h.state().session.history().len(), history);
    h.state_mut().run("modify", json!({"id":wires[0],"reserve":5})).unwrap();
    h.run();
    assert!(h.query_by_label_contains("Review the updated preview").is_some());
    let revised = h.state().session.model.clone();
    press(&mut h, "Apply group");
    assert!(wires.iter().all(|id| h.state().session.model.run_of(*id).unwrap().reserve == 12.));
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, revised);
    let a = h.state_mut();
    a.network_group = Some(crate::low_voltage_ui::group::Editor::new(a.session.revision(), &before, &a.selection));
    a.selection.clear();
    h.run();
    assert!(h.state().network_group.is_none());
}

#[test]
fn equipment_marking_from_directory_previews_reverse_then_applies() {
    use egui_kittest::kittest::NodeT;
    let mut h = app(r#"
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[2500,0]}
@c = component {"family":"Smoke Detector","at":[5000,0]}
electrical_line {"source":"@a","devices":["@b"],"profile":"sps"}
electrical_line {"source":"@a","devices":["@b","@c"],"profile":"sps"}
"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.set_size(egui::vec2(1360., 900.));
    h.run();
    let before = h.state().session.model.clone();
    press(&mut h, "Systems");
    let line = *ids(&h, "electricalline").iter().max().unwrap();
    press(&mut h, &format!("Radial line  #{line}"));
    press(&mut h, "Network marking");
    press(&mut h, "Reverse direction");
    press(&mut h, "Preview");
    assert!(std::sync::Arc::ptr_eq(&before, &h.state().session.model));
    h.get_all_by_label("Apply").find(|b| !b.accesskit_node().is_disabled()).unwrap().click();
    h.run();
    let c = *ids(&h, "component").iter().max().unwrap();
    assert!(
        matches!(h.state().session.model.elements.get(c),Some(Element::Component(v)) if v.params["Mark"].as_str().unwrap().ends_with("001"))
    );
    assert_eq!(h.state().marking_templates.order, bimcraft_core::low_voltage::marking::Order::Id);
}

#[test]
fn network_directory_live_calculation_follows_passport_and_undo() {
    let mut h = app(r#"
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[2500,0]}
@i = electrical_terminal {"device":"@b","name":"IN","standby_ma":12,"fire_ma":35}
electrical_line {"source":"@a","devices":["@b"],"terminals":["@i"],"profile":"sps"}
"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.set_size(egui::vec2(1360., 900.));
    h.run();
    let input = find(&h, |e| matches!(e, Element::ElectricalTerminal(_)));
    let line = find(&h, |e| matches!(e, Element::ElectricalLine(_)));
    press(&mut h, "Systems");
    press(&mut h, &format!("Radial line  #{line}"));
    press(&mut h, "Live calculations");
    assert!(h.query_by_label("Fire · 35 mA").is_some());
    h.state_mut().run("electrical_terminal", json!({"id":input,"fire_ma":null}));
    h.run();
    assert!(h.query_by_label("Fire · 35 mA").is_none());
    assert!(h.query_by_label("Fire · — mA").is_some());
    h.state_mut().run("undo", json!({}));
    h.run();
    assert!(h.query_by_label("Fire · 35 mA").is_some());
}

#[test]
fn network_issues_follow_fix_delete_and_undo_on_another_floor() {
    let mut h = app(r#"
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[2500,0],"level":"Level 2"}
parameter {"name":"Mark","kind":"text","categories":["component"]}
modify {"id":"@a","params":{"Mark":"Alarm-A"}}
modify {"id":"@b","params":{"Mark":" alarm-a "}}
electrical_line {"source":"@a","devices":["@b"],"profile":"sps"}
"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.set_size(egui::vec2(1360., 900.));
    h.run();
    let id = find(&h, |e| matches!(e, Element::Component(c) if c.family == "Smoke Detector"));
    let level = h.state().session.model.elements.get(id).and_then(|e| h.state().session.model.level_of(e)).unwrap();
    let level = h.state().session.model.elements.id(level).unwrap();
    let before = h.state().session.model.clone();
    h.state_mut().run("graphics", json!({"view":level,"hide_elements":[id]}));
    assert_ne!(h.state().session.model, before);
    let label = "Duplicate mark · Alarm-A";
    press(&mut h, "Systems");
    press(&mut h, "Network issues");
    assert_eq!(h.query_all_by_label(label).count(), 1);
    h.query_all_by_label(&format!("Go to #{id}")).next().unwrap().click();
    h.run();
    assert_eq!(h.state().sheet, Sheet::Plan(level));
    assert_eq!(h.state().selection, vec![id]);
    assert!(h.query_by_label("Object properties").is_some());
    assert!(h.query_all_by_label("Hidden object temporarily revealed").next().is_some());
    h.state_mut().run("modify", json!({"id":id,"params":{"Mark":"Alarm-B"}}));
    h.run();
    assert!(h.query_by_label(label).is_none());
    press(&mut h, "Run checks again");
    assert!(h.query_by_label(label).is_none());
    h.state_mut().run("undo", json!({}));
    h.run();
    assert_eq!(h.query_all_by_label(label).count(), 1);
    h.state_mut().run("delete", json!({"ids":[id]}));
    h.run();
    assert!(h.query_by_label(&format!("Go to #{id}")).is_none());
    h.state_mut().run("undo", json!({}));
    h.run();
    assert_eq!(h.query_all_by_label(label).count(), 1);
}

#[test]
fn network_issues_find_address_shortage_and_open_the_branch_and_settings() {
    let mut h = app(r#"
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[2500,0]}
@c = component {"family":"Smoke Detector","at":[5000,0]}
@line = electrical_line {"source":"@a","devices":["@b"],"profile":"sps"}
sps_line_addresses {"id":"@line","settings":{"first":1,"last":1},"apply":true}
electrical_line_edit {"id":"@line","devices":["@b","@c"]}
"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.set_size(egui::vec2(1360., 900.));
    h.run();
    let line = find(&h, |e| matches!(e, Element::ElectricalLine(_)));
    let source = find(&h, |e| matches!(e, Element::Component(c) if c.family == "Fire Alarm Panel"));
    press(&mut h, "Systems");
    press(&mut h, "Network issues");
    assert_eq!(h.query_all_by_label("SPS address shortage · 1").count(), 1);
    h.query_all_by_role(Role::ComboBox).find(|n| n.value().as_deref() == Some("All severities")).unwrap().click();
    h.run();
    h.get_by_label("Warnings only").click();
    h.run();
    assert!(h.query_by_label("SPS address shortage · 1").is_none());
    h.query_all_by_role(Role::ComboBox).find(|n| n.value().as_deref() == Some("Warnings only")).unwrap().click();
    h.run();
    h.get_by_label("Errors only").click();
    h.run();
    press(&mut h, &format!("Open branch #{line}"));
    assert_eq!(h.state().selection, vec![source]);
    assert_eq!(h.state().network_highlight().unwrap().len(), 3);
    assert!(h.query_by_label(&format!("Radial line  #{line}")).is_some());
    press(&mut h, "SPS Line Addresses");
    assert!(h.query_by_label("Not enough addresses · 1 missing").is_some());
}

#[test]
fn network_issues_separate_missing_inputs_and_open_specification_position() {
    let mut h = app("");
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.set_size(egui::vec2(1360., 900.));
    h.run();
    press(&mut h, "Systems");
    press(&mut h, "Network issues");
    assert_eq!(h.query_all_by_label("No input data").count(), 2);
    h.state_mut().run("cable_carrier", json!({"points":[[0,0],[6000,0]],"type":"Tray 200 x 50","offset":2000}));
    h.run();
    assert_eq!(h.query_all_by_label("No input data").count(), 1);
    assert_eq!(h.query_all_by_label("Checked").count(), 2);
    press(&mut h, "Specification row 1");
    assert!(h.query_by_label("Bill of quantities").is_some());
    h.state_mut().run("undo", json!({}));
    h.run();
    assert!(h.query_by_label("Specification row 1").is_none());
    assert_eq!(h.query_all_by_label("No input data").count(), 2);
}

#[test]
fn focus_layout_keeps_commands_in_place_after_group_apply_and_sheet_switch() {
    let mut h = app(r#"
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[2500,0]}
@wire = wire {"points":[[0,0],[2500,0]],"system":"sps"}
electrical_line {"source":"@a","devices":["@b"],"profile":"sps","segments":["@wire.ids.0"]}
sheet {"name":"Test sheet","number":"A101"}
"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.set_size(egui::vec2(1390., 910.));
    h.run();
    let plan = h.state().sheet;
    let line = ids(&h, "electricalline")[0];
    let paper = find(&h, |e| matches!(e, Element::Sheet(_)));
    press(&mut h, "Systems");
    for width in [1390., 903.] {
        h.set_size(egui::vec2(width, 910.));
        h.run();
        let mark = h.get_by_label("Network marking").rect();
        let zoom = h.get_by_label("Zoom to Fit").rect();
        let grid = h.get_by_label("Cable network").rect();
        let search = h.get_by_label("Find selection").rect();
        press(&mut h, &format!("Radial line  #{line}"));
        press(&mut h, "Select branch");
        press(&mut h, "Edit group");
        press(&mut h, "Material takeoff system");
        press(&mut h, "Preview");
        press(&mut h, "Apply group");
        assert_eq!(h.get_by_label("Network marking").rect(), mark);
        assert_eq!(h.get_by_label("Find selection").rect(), search);
        h.state_mut().open_sheet(Sheet::Paper(paper));
        h.run();
        assert_eq!(h.get_by_label("Network marking").rect(), mark);
        assert!(h.get_all_by_label("Zoom to Fit").any(|node| node.rect() == zoom));
        assert_eq!(h.get_by_label("Cable network").rect(), grid);
        h.state_mut().open_sheet(Sheet::View3D);
        h.run();
        assert!(h.get_all_by_label("Zoom to Fit").any(|node| node.rect() == zoom));
        assert_eq!(h.get_by_label("Cable network").rect(), grid);
        h.state_mut().open_sheet(plan);
        h.state_mut().run("undo", json!({}));
        h.run();
    }
}

#[test]
fn focus_layout_pairs_overload_with_its_calculation_and_adapts_to_width() {
    let mut h = app(r#"
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[2500,0]}
@out = electrical_terminal {"device":"@a","name":"OUT","system":"sps","purpose":"als","limit_ma":150}
@input = electrical_terminal {"device":"@b","name":"IN","system":"sps","purpose":"als","standby_ma":20,"fire_ma":200}
wire {"points":[[0,0],[2500,0]],"offset":0,"start_connection":{"device":"@a","terminal":"@out","point":[0,0,0]},"end_connection":{"device":"@b","terminal":"@input","point":[2500,0,0]}}
"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.set_size(egui::vec2(1390., 910.));
    h.run();
    press(&mut h, "Systems");
    press(&mut h, "Network issues");
    press_near(&mut h, "Live calculations", "Line overload · Fire · 200.0 > 150.0 mA");
    let reason = "Line overload · Fire · 200.0 > 150.0 mA";
    let current = "Fire · 200 mA";
    let limit = "Port limit · 150 mA";
    let issue = h.get_by_label(reason).rect();
    assert!(issue.right() < h.get_by_label(current).rect().left());
    assert!(issue.right() < h.get_by_label(limit).rect().left());
    h.set_size(egui::vec2(903., 910.));
    h.run();
    assert!(h.query_by_label(reason).is_none());
    assert!(h.get_by_label(current).rect().right() <= 903.);
    press(&mut h, "Issues");
    assert!(h.query_by_label(current).is_none());
    assert!(h.query_by_label(reason).is_some());
    press_near(&mut h, "Calculations", "Issues");
    assert!(h.query_by_label(limit).is_some());
    h.set_size(egui::vec2(1390., 910.));
    h.run();
    assert!(h.query_by_label(reason).is_some());
    assert!(h.query_by_label(current).is_some());
}

#[test]
fn focus_device_card_shows_only_the_selected_port_line_and_opens_its_calculation() {
    let mut h = app(r#"
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[2500,0]}
@out = electrical_terminal {"device":"@a","name":"OUT","system":"sps","purpose":"als","limit_ma":150}
@input = electrical_terminal {"device":"@b","name":"IN","system":"sps","purpose":"als","standby_ma":20,"fire_ma":100}
@other = electrical_terminal {"device":"@b","name":"SPARE","system":"sps","purpose":"als","fire_ma":45}
wire {"points":[[0,0],[2500,0]],"offset":0,"start_connection":{"device":"@a","terminal":"@out","point":[0,0,0]},"end_connection":{"device":"@b","terminal":"@input","point":[2500,0,0]}}
"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.set_size(egui::vec2(1390., 1000.));
    let device = find(&h, |e| matches!(e, Element::Component(c) if c.family=="Smoke Detector"));
    let line = find(&h, |e| matches!(e, Element::ElectricalLine(_)));
    h.state_mut().selection = vec![device];
    h.run();
    press(&mut h, "IN   ·   sps");
    assert!(h.query_by_label("Port limit · 150 mA").is_some());
    assert!(h.query_by_label("Fire · 100 mA").is_some());
    press(&mut h, "SPARE   ·   sps");
    assert!(h.query_by_label("Port limit · 150 mA").is_none());
    press(&mut h, "IN   ·   sps");
    press(&mut h, &format!("Line #{line}"));
    assert!(h.state().calculations.is_some());
    press(&mut h, "Object actions");
    assert!(h.query_by_label("Electrical Terminals").is_none());
}

#[test]
fn fire_fault_preview_switches_views_and_restores_without_editing() {
    use crate::low_voltage_ui::fault_review::{AVAILABLE, FAILED, UNAVAILABLE, UNKNOWN};
    let mut h = app(r#"
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[2500,0]}
@c = component {"family":"Smoke Detector","at":[5000,0]}
@w = wire {"points":[[0,0],[2500,0]],"offset":1000}
wire_connect {"wire":"@w.ids.0","device":"@a","point":[0,0,1000],"end":0}
wire_connect {"wire":"@w.ids.0","device":"@b","point":[0,0,1000],"end":1}
electrical_line {"source":"@a","devices":["@b"],"segments":["@w.ids.0"],"profile":"sps"}
electrical_line {"source":"@a","devices":["@c"],"profile":"sps"}
"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.set_size(egui::vec2(1360., 900.));
    let source = ids(&h, "component")[0];
    let detector = ids(&h, "component")[1];
    let disconnected = ids(&h, "component")[2];
    let wire = ids(&h, "wire")[0];
    let lines = ids(&h, "electricalline");
    let before = h.state().session.model.clone();
    let history = h.state().session.history().len();
    let plan = h.state().sheet;
    h.run();
    press(&mut h, "Line faults");
    assert_eq!(h.state().fault_inks().unwrap()[&wire], FAILED);
    assert_eq!(h.state().fault_inks().unwrap()[&source], AVAILABLE);
    assert_eq!(h.state().fault_inks().unwrap()[&detector], UNAVAILABLE);
    press(&mut h, "Short circuit");
    assert_eq!(h.state().fault_inks().unwrap()[&source], UNAVAILABLE);
    h.state_mut().open_3d(None);
    h.run();
    assert_eq!(h.state().fault_inks().unwrap()[&wire], FAILED);
    h.query_all_by_role(Role::ComboBox).find(|n| n.value().as_deref() == Some(&format!("Radial line #{}", lines[0]))).unwrap().click();
    h.run();
    press(&mut h, &format!("Radial line #{}", lines[1]));
    assert_eq!(h.state().fault_inks().unwrap()[&disconnected], UNKNOWN);
    assert!(!h.state().fault_inks().unwrap().contains_key(&wire));
    h.state_mut().open_sheet(plan);
    h.run();
    press(&mut h, "End fault preview");
    assert!(h.state().fault_inks().is_none());
    assert!(Arc::ptr_eq(&h.state().session.model, &before));
    assert_eq!(h.state().session.history().len(), history);
}

#[test]
fn fire_isolator_preview_applies_once_and_undo_restores_line() {
    let mut h = app(r#"
family {"name":"IKZ","category":"equipment","types":{"A":{}},"device_passports":{"A":{"systems":["sps"],"ports":[{"name":"A","system":"sps","purpose":"als"},{"name":"B","system":"sps","purpose":"als"}]}}}
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[2500,0]}
@w = wire {"points":[[0,0],[2500,0]],"offset":1000}
wire_connect {"wire":"@w.ids.0","device":"@a","point":[0,0,1000],"end":0}
wire_connect {"wire":"@w.ids.0","device":"@b","point":[0,0,1000],"end":1}
electrical_line {"source":"@a","devices":["@b"],"segments":["@w.ids.0"],"profile":"sps"}
"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.set_size(egui::vec2(1400., 1000.));
    let before = h.state().session.model.clone();
    let history = h.state().session.history().len();
    h.run();
    press(&mut h, "Line faults");
    press(&mut h, "Short-circuit isolators");
    press(&mut h, "Preview selected segment");
    assert_eq!(h.state().session.history().len(), history);
    assert!(Arc::ptr_eq(&before, &h.state().session.model));
    use egui_kittest::kittest::NodeT;
    assert!(h.get_by_label("Install isolators").accesskit_node().is_disabled());
    h.get_by_label("Verified bidirectional, address-free type and ratings").click_accesskit();
    h.run();
    assert!(!h.get_by_label("Install isolators").accesskit_node().is_disabled());
    h.get_by_label("Install isolators").click_accesskit();
    h.run();
    assert_eq!(ids(&h, "component").len(), 3);
    assert_eq!(ids(&h, "wire").len(), 2);
    assert_eq!(h.state().session.history().len(), history + 1);
    assert!(h.state().fault_inks().is_some());
    h.state_mut().exec("undo", &json!({})).unwrap();
    h.run();
    assert_eq!(h.state().session.model, before);
    assert!(h.state().fault_inks().is_none());
}

#[test]
fn focus_line_report_locates_the_input_device_without_losing_the_overload() {
    let mut h = app(r#"
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[2500,0]}
@out = electrical_terminal {"device":"@a","name":"OUT","system":"sps","purpose":"als","limit_ma":150}
@input = electrical_terminal {"device":"@b","name":"IN","system":"sps","purpose":"als","standby_ma":20,"fire_ma":200}
wire {"points":[[0,0],[2500,0]],"offset":0,"start_connection":{"device":"@a","terminal":"@out","point":[0,0,0]},"end_connection":{"device":"@b","terminal":"@input","point":[2500,0,0]}}
"#);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(egui::vec2(903., 900.));
    let device = find(&h, |e| matches!(e,Element::Component(c) if c.family == "Smoke Detector"));
    let wire = find(&h, |e| matches!(e, Element::Wire(_)));
    h.state_mut().selection = vec![wire];
    h.run();
    let before = h.state().session.model.clone();
    let action = h.get_by_label("Расчёт линии").rect();
    assert!(h.state().options_rect.contains_rect(action));
    press(&mut h, "Расчёт линии");
    h.get_by_label_contains("Токи взяты из входных портов");
    let input = format!("#{device}  ·  #");
    let row = h.get_by_label_contains(&input).rect();
    h.get_by_label("Перегрузка");
    press(&mut h, "К объекту");
    assert_eq!(h.state().selection, [device]);
    assert_eq!(h.get_by_label_contains(&input).rect(), row);
    h.get_by_label("Перегрузка");
    assert_eq!(h.state().session.model, before);
}
