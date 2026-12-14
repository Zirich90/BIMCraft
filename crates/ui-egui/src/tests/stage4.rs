use super::*;
use egui_kittest::kittest::NodeT;

#[test]
fn stage4_renga_interface_keeps_model_selection_and_tool_when_switching() {
    let mut h = app("wire {\"points\":[[0,0],[3000,0]],\"offset\":3000}");
    let wire = ids(&h, "wire")[0];
    h.state_mut().set_tool(Tool::Run("wire", None));
    h.state_mut().selection = vec![wire];
    let before = h.state().session.model.to_json().unwrap();
    press(&mut h, "Minimal interface");
    assert_eq!(h.state().selection, vec![wire]);
    assert_eq!(h.state().tool, Tool::Run("wire", None));
    press(&mut h, "Switch to 3D");
    assert_eq!(h.state().sheet, Sheet::View3D);
    assert_eq!(h.state().tool, Tool::Run("wire", None));
    press(&mut h, "Revit interface");
    assert_eq!(h.state().selection, vec![wire]);
    assert_eq!(h.state().session.model.to_json().unwrap(), before);
}

#[test]
fn stage4_minimal_interface_survives_new_project_and_restart() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("settings.json");
    let mut h = app("");
    h.state_mut().use_settings(path.clone());
    press(&mut h, "Minimal interface");
    h.state_mut().reopened();
    h.run();
    assert_eq!(h.state().interface, crate::settings::Interface::Minimal);
    let mut restored = BimApp::new(Session::new());
    restored.use_settings(path);
    assert_eq!(restored.interface, crate::settings::Interface::Minimal);
}

#[test]
fn stage4_minimal_search_selects_tools_without_editing_the_model() {
    let mut h = app(BOX);
    press(&mut h, "Minimal interface");
    let before = h.state().session.model.to_json().unwrap();
    type_role(&mut h, Role::TextInput, "Search tools", "cable car");
    press(&mut h, "Cable Carrier");
    assert_eq!(h.state().tool, Tool::Run("cablecarrier", None));
    assert_eq!(h.state().session.model.to_json().unwrap(), before);
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Search tools").value().as_deref(), Some(""));
    type_role(&mut h, Role::TextInput, "Search tools", "no such tool");
    assert!(h.query_by_label("No matching tools").is_some());
    assert_eq!(h.state().session.model.to_json().unwrap(), before);
    type_role(&mut h, Role::TextInput, "Search tools", "electrical equipment");
    press(&mut h, "Electrical Equipment");
    assert_eq!(h.state().tool, Tool::Fixture("equipment"));
    type_role(&mut h, Role::TextInput, "Search tools", "smoke");
    press(&mut h, "Smoke Detector");
    assert_eq!(h.state().tool, Tool::Fixture("smokedetector"));
    assert_eq!(h.state().session.model.to_json().unwrap(), before);
}

#[test]
fn stage4_minimal_all_tools_places_equipment_from_the_existing_discipline_menu() {
    let mut h = app(BOX);
    press(&mut h, "Minimal interface");
    press(&mut h, "All Tools");
    press(&mut h, "Low Voltage ⏵");
    press(&mut h, "Smoke Detector");
    assert_eq!(h.state().tool, Tool::Fixture("smokedetector"));
    h.state_mut().component_offset = "2500".into();
    h.run();
    stage4_click_world(&mut h, [3000.0, 2000.0, 2500.0], false);
    assert_eq!(ids(&h, "component").len(), 1);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "renders stage 4 in three looks for visual inspection"]
fn stage4_visual_acceptance() {
    let output =
        std::env::var_os("DUMP").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("../../target/stage4-visual"));
    std::fs::create_dir_all(&output).unwrap();
    for (name, theme, light_canvas) in [
        ("light", egui::ThemePreference::Light, false),
        ("dark", egui::ThemePreference::Dark, false),
        ("dark-light-canvas", egui::ThemePreference::Dark, true),
    ] {
        let mut session = Session::new();
        session.script(BOX).unwrap();
        let level = *session.model.elements.iter().find(|(_, element)| matches!(element, Element::Level(_))).unwrap().0;
        session.execute("modify", &json!({"id":level,"view_range":{"top":4500,"cut":1500,"bottom":0,"depth":0}})).unwrap();
        let wire = session.execute("wire", &json!({"points":[[1000,1000],[6000,1000]],"offset":3000,"end_offset":3300})).unwrap()["ids"][0]
            .as_u64()
            .unwrap();
        session.execute("cable_carrier", &json!({"from_wire":wire,"type":"Tray 100 x 50","placement":"bottom"})).unwrap();
        let mut devices = Vec::new();
        for (family, x, offset) in [("Fire Alarm Panel", 2000, 1000), ("Smoke Detector", 4000, 4000), ("Fire Alarm Panel", 5500, 3270)] {
            let device =
                session.execute("component", &json!({"family":family,"at":[x,2500],"offset":offset})).unwrap()["id"].as_u64().unwrap();
            session.execute("wire_connect", &json!({"wire":wire,"device":device,"point":[0,0,0],"in_carrier":true})).unwrap();
            devices.push(device);
        }
        let mut state = BimApp::new(session);
        state.theme_wanted = Some(theme);
        state.light_canvas = light_canvas;
        let mut h = Harness::builder()
            .with_size([1280.0, 800.0])
            .with_max_steps(32)
            .renderer(egui_kittest::wgpu::WgpuTestRenderer::new())
            .build_ui_state(|ui, state: &mut BimApp| state.show(ui), state);
        h.run();
        h.render().unwrap().save(output.join(format!("floor-plan-{name}.png"))).unwrap();
        press(&mut h, "Switch to 3D");
        h.render().unwrap().save(output.join(format!("floor-3d-{name}.png"))).unwrap();
        press(&mut h, "Minimal interface");
        h.render().unwrap().save(output.join(format!("minimal-3d-{name}.png"))).unwrap();
        let target = h.state().view_title(Sheet::Plan(h.state().placement_level().unwrap()));
        press(&mut h, &target);
        h.render().unwrap().save(output.join(format!("minimal-plan-{name}.png"))).unwrap();
        press(&mut h, "Revit interface");
        press(&mut h, "Switch to 3D");
        h.state_mut().selection = vec![wire, devices[0]];
        h.state_mut().act(crate::context::Action::ConnectEquipmentToWire);
        h.run();
        h.render().unwrap().save(output.join(format!("connection-{name}.png"))).unwrap();
        press(&mut h, "Cancel");
        let result = h.state_mut().session.execute("wire", &json!({"points":[[1000,4000],[6000,4000]],"offset":3000})).unwrap();
        h.state_mut().selection = vec![result["ids"][0].as_u64().unwrap()];
        h.state_mut().act(crate::context::Action::CreateCarrierFromWire);
        h.run();
        h.render().unwrap().save(output.join(format!("carrier-placement-{name}.png"))).unwrap();
        press(&mut h, "Cancel");
        shortcut(&mut h, "FA");
        press(&mut h, "Place on Face");
        let at = h.state().screen3([4000.0, -100.0, 1800.0]);
        h.hover_at(at);
        h.run();
        h.render().unwrap().save(output.join(format!("equipment-face-preview-{name}.png"))).unwrap();
        shortcut(&mut h, "EW");
        press(&mut h, "Free 3D");
        h.hover_at(at);
        h.run();
        h.render().unwrap().save(output.join(format!("wire-start-{name}.png"))).unwrap();
    }
}

fn stage4_click_world(h: &mut Harness<BimApp>, point: [f64; 3], three_d: bool) {
    let at = if three_d { h.state().screen3(point) } else { h.state().screen(P2(point[0], point[1])) };
    click_at(h, at);
}

#[test]
fn stage4_floor_equipment_workflow_preserves_owned_guids_in_both_views() {
    for (three_d, minimal) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut h = app(BOX);
        if minimal {
            press(&mut h, "Minimal interface");
            press(&mut h, "Wire");
            assert_eq!(h.state().tool, Tool::Run("wire", None));
        }
        if three_d {
            press(&mut h, "Switch to 3D");
        }
        shortcut(&mut h, "EW");
        h.state_mut().beam_offset = "3000".into();
        h.run();
        stage4_click_world(&mut h, [1000.0, 1000.0, 3000.0], three_d);
        stage4_click_world(&mut h, [5000.0, 1000.0, 3000.0], three_d);
        let wire = ids(&h, "wire")[0];
        h.state_mut().selection = vec![wire];
        h.state_mut().act(crate::context::Action::CreateCarrierFromWire);
        h.run();
        press(&mut h, "Create Carrier");
        for (x, height) in [(2000.0, 1000.0), (3000.0, 4000.0), (4000.0, 3000.0)] {
            let before = ids(&h, "component");
            shortcut(&mut h, if height > 3000.0 { "DS" } else { "FA" });
            h.state_mut().component_offset = height.to_string();
            h.run();
            stage4_click_world(&mut h, [x, 2000.0, height], three_d);
            let device = ids(&h, "component").into_iter().find(|id| !before.contains(id)).expect("click places equipment");
            h.state_mut().selection = vec![wire, device];
            h.state_mut().act(crate::context::Action::ConnectEquipmentToWire);
            h.run();
            press(&mut h, "Create carrier branches");
            press(&mut h, "Connect");
            assert!(!h.state().status.error, "{}", h.state().status.text);
        }
        let model = &h.state().session.model;
        assert_eq!(model.elements.get(wire).unwrap().run().unwrap().connections.len(), 3);
        let guids: Vec<_> = model.elements.with_guids().map(|(_, guid, _)| guid).collect();
        h.state_mut().session.execute("undo", &json!({})).unwrap();
        h.state_mut().session.execute("redo", &json!({})).unwrap();
        assert_eq!(h.state().session.model.elements.with_guids().map(|(_, guid, _)| guid).collect::<Vec<_>>(), guids);
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("floor.bimcraft");
        h.state_mut().session.execute("save", &json!({"path":path})).unwrap();
        let mut reopened = Session::new();
        reopened.execute("open", &json!({"path":path})).unwrap();
        assert_eq!(reopened.model.elements.with_guids().map(|(_, guid, _)| guid).collect::<Vec<_>>(), guids);
        reopened.model.check().unwrap();
    }
}

#[test]
fn stage4_run_options_draw_slopes_and_verticals_in_both_views() {
    for three_d in [false, true] {
        for vertical in [false, true] {
            let mut h = app(BOX);
            if three_d {
                press(&mut h, "Default 3D View");
            }
            shortcut(&mut h, "EW");
            h.state_mut().beam_offset = "1000".into();
            h.run();
            type_role(&mut h, Role::TextInput, "End Offset:", "3000");
            if vertical {
                press(&mut h, "Vertical");
            }
            stage4_click_world(&mut h, [1000.0, 1000.0, 1000.0], three_d);
            stage4_click_world(&mut h, [if vertical { 1000.0 } else { 3000.0 }, 1000.0, 3000.0], three_d);
            h.run();
            assert!(!h.state().status.error, "{}", h.state().status.text);
            let wire = ids(&h, "wire")[0];
            let model = &h.state().session.model;
            let geometry = model.run_geom(model.elements.get(wire).unwrap()).unwrap();
            assert_eq!(geometry.a[2], 1000.0);
            assert_eq!(geometry.b[2], 3000.0);
            assert_eq!(geometry.vertical(), vertical);
            assert!((geometry.b[0] - if vertical { 1000.0 } else { 3000.0 }).abs() < 20.0);
            assert!((geometry.b[1] - 1000.0).abs() < 20.0);
        }
    }
}

#[test]
fn stage4_interface_switches_plan_and_3d_without_dropping_the_wire_tool() {
    let mut h = app(BOX);
    let level = h.state().plan_level().unwrap();
    shortcut(&mut h, "EW");
    press(&mut h, "Switch to 3D");
    assert_eq!(h.state().sheet, Sheet::View3D);
    assert!(matches!(h.state().tool, Tool::Run("wire", None)));
    let target = h.state().view_title(Sheet::Plan(h.state().placement_level().unwrap()));
    press(&mut h, &target);
    assert_eq!(h.state().sheet, Sheet::Plan(level));
    assert!(matches!(h.state().tool, Tool::Run("wire", None)));
}

#[test]
fn stage4_wire_is_drawn_with_real_clicks_in_3d_at_its_workplane_height() {
    let mut h = app(BOX);
    press(&mut h, "Default 3D View");
    shortcut(&mut h, "EW");
    h.state_mut().beam_offset = "3000".into();
    h.run();
    for point in [[1000.0, 1000.0, 3000.0], [3000.0, 1000.0, 3000.0]] {
        let at = h.state().screen3(point);
        click_at(&mut h, at);
    }
    let wires = ids(&h, "wire");
    assert_eq!(wires.len(), 1, "3D clicks must execute the same wire command as a plan");
    let geometry = h.state().session.model.run_geom(h.state().session.model.elements.get(wires[0]).unwrap()).unwrap();
    assert!((geometry.a[2] - 3000.0).abs() < 1.0);
    assert!((geometry.b[2] - 3000.0).abs() < 1.0);
    assert!((geometry.length() - 2000.0).abs() < 20.0);
    key(&mut h, Key::Escape);
    shortcut(&mut h, "FA");
    h.state_mut().component_offset = "1000".into();
    h.run();
    let at = h.state().screen3([1500.0, 1500.0, 1000.0]);
    click_at(&mut h, at);
    assert_eq!(ids(&h, "component").len(), 1, "equipment must also be placed by 3D clicks");
    let device = ids(&h, "component")[0];
    assert!(matches!(h.state().session.model.elements.get(device),Some(Element::Component(c)) if c.offset==1000.0));
}

#[test]
fn stage4_drawing_carrier_offers_overlapping_wires_and_requires_confirmation() {
    for three_d in [false, true] {
        let mut h = app("wire {\"points\":[[0,0],[3000,0]],\"offset\":3000}\nwire {\"points\":[[0,0],[3000,0]],\"offset\":3000}");
        let level = h.state().plan_level().unwrap();
        let wires = ids(&h, "wire");
        if three_d {
            press(&mut h, "Default 3D View");
        }
        h.state_mut().set_tool(Tool::Run("cablecarrier", Some(P2(0.0, 0.0))));
        h.state_mut().beam_offset = "3000".into();
        h.state_mut().run_justify = bimcraft_core::model::Justify::Centre;
        h.state_mut().place_run(level, P2(3000.0, 0.0));
        h.run();
        assert!(!h.state().status.error, "{}", h.state().status.text);
        let carrier = ids(&h, "cablecarrier")[0];
        for wire in &wires {
            assert!(h.state().session.model.elements.get(*wire).unwrap().run().unwrap().carrier.is_none());
        }
        for wire in &wires {
            press(&mut h, &format!("Wire {wire}"));
        }
        press(&mut h, "Attach Selected Wires");
        let model = &h.state().session.model;
        let guids: Vec<_> = wires.iter().map(|id| model.guid(*id)).collect();
        for wire in &wires {
            assert_eq!(model.elements.get(*wire).unwrap().run().unwrap().carrier, Some(model.guid(carrier)));
        }
        h.state_mut().session.execute("modify", &json!({"id":carrier,"offset":3500})).unwrap();
        h.run();
        for (wire, guid) in wires.iter().zip(guids) {
            let model = &h.state().session.model;
            assert_eq!(model.guid(*wire), guid);
            let geometry = model.run_geom(model.elements.get(*wire).unwrap()).unwrap();
            assert_eq!(geometry.a[2], 3500.0);
        }
    }
}

#[test]
fn stage4_connect_equipment_requires_explicit_point_in_plan_and_3d() {
    for three_d in [false, true] {
        let mut h = app(
            "wire {\"points\":[[0,0],[3000,0]],\"offset\":3000}\ncomponent {\"family\":\"Fire Alarm Panel\",\"at\":[0,0],\"offset\":1000}\ncable_carrier {\"points\":[[0,300],[3000,300]],\"offset\":3200}",
        );
        if three_d {
            press(&mut h, "Default 3D View");
        }
        let wire = ids(&h, "wire")[0];
        let device = ids(&h, "component")[0];
        h.state_mut().selection = vec![wire, device];
        h.run();
        let action = h
            .state()
            .context_items()
            .into_iter()
            .flatten()
            .find(|item| item.action.label() == "Connect Equipment to Wire")
            .expect("one main wire and one device offer a physical connection");
        assert!(action.enabled);
        h.state_mut().act(action.action);
        h.run();
        assert_eq!(ids(&h, "wire").len(), 1, "opening the point editor does not connect implicitly");
        press(&mut h, "Connect");
        assert!(!h.state().status.error, "{}", h.state().status.text);
        assert_eq!(ids(&h, "wire").len(), 2);
        h.state_mut().act(action.action);
        h.run();
        press(&mut h, "Second end");
        let carrier = ids(&h, "cablecarrier")[0];
        let route = format!("{carrier}: {}", h.state().session.model.elements.get(carrier).unwrap().run().unwrap().type_name);
        choose(&mut h, "Route carrier", &route);
        pick(&mut h, Role::CheckBox, "Create carrier branches");
        press(&mut h, "Connect");
        assert!(!h.state().status.error, "{}", h.state().status.text);
        assert_eq!(ids(&h, "wire").len(), 4);
        let connections = &h.state().session.model.elements.get(wire).unwrap().run().unwrap().connections;
        assert_eq!(connections.len(), 2);
        assert_eq!(connections[0].end, 0);
        assert_eq!(connections[1].end, 1);
        assert_eq!(connections[0].carrier, None);
        assert_eq!(connections[1].carrier, Some(h.state().session.model.guid(carrier)));
        assert_eq!(connections[1].landing, Some([0.0, 300.0, 3200.0]));
    }
}

#[test]
fn stage4_selected_wire_offers_carrier_creation_in_plan_and_3d() {
    for three_d in [false, true] {
        let mut h = app("wire {\"points\":[[0,0],[3000,0]],\"offset\":2100,\"end_offset\":2700}");
        if three_d {
            press(&mut h, "Default 3D View");
        }
        let wire = ids(&h, "wire")[0];
        h.state_mut().selection = vec![wire];
        h.run();
        let item = h
            .state()
            .context_items()
            .into_iter()
            .flatten()
            .find(|item| item.action.label() == "Create Carrier from Wire")
            .expect("a selected wire offers carrier creation in either view");
        assert!(item.enabled);
        h.state_mut().act(item.action);
        h.run();
        assert!(ids(&h, "cablecarrier").is_empty(), "section placement requires confirmation");
        press(&mut h, "Bottom");
        type_role(&mut h, Role::TextInput, "Lateral Offset:", "10");
        press(&mut h, "Create Carrier");
        assert!(!h.state().status.error, "{}", h.state().status.text);
        let carriers = ids(&h, "cablecarrier");
        assert_eq!(carriers.len(), 1);
        let linked =
            h.state().context_items().into_iter().flatten().find(|item| item.action.label() == "Create Carrier from Wire").unwrap();
        assert!(!linked.enabled, "a linked wire cannot create another carrier");
        let model = &h.state().session.model;
        assert_eq!(model.elements.get(wire).unwrap().run().unwrap().carrier, Some(model.guid(carriers[0])));
        assert_eq!(model.elements.get(wire).unwrap().run().unwrap().local_offset, 10.0);
        let wire_geometry = model.run_geom(model.elements.get(wire).unwrap()).unwrap();
        let carrier_geometry = model.run_geom(model.elements.get(carriers[0]).unwrap()).unwrap();
        assert_eq!(wire_geometry.a[2], 2100.0);
        assert_eq!(wire_geometry.b[2], 2700.0);
        assert!(carrier_geometry.a[2] > wire_geometry.a[2], "bottom placement raises the carrier axis around the fixed wire");
        let (wire_guid, carrier_guid) = (model.guid(wire), model.guid(carriers[0]));
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("carrier-from-wire.bimcraft");
        h.state_mut().session.execute("save", &json!({"path": path})).unwrap();
        let mut reopened = bimcraft_core::engine::Session::new();
        reopened.execute("open", &json!({"path": path})).unwrap();
        assert_eq!(reopened.model.elements.get(wire_guid).unwrap().run().unwrap().carrier, Some(carrier_guid));
        assert_eq!(reopened.model.elements.get(carrier_guid).unwrap().category(), "cablecarrier");
        h.state_mut().selection = vec![wire, carriers[0]];
        assert!(!h.state().context_items().into_iter().flatten().any(|item| item.action.label() == "Create Carrier from Wire"));
    }
}

#[test]
fn stage4_properties_edit_multiple_device_connection_sides() {
    let mut h = app(BOX);
    h.state_mut().set_tool(Tool::Fixture("smokedetector"));
    h.state_mut().component_offset = "2500".into();
    h.run();
    stage4_click_world(&mut h, [3000.0, 2000.0, 2500.0], false);
    let device = ids(&h, "component")[0];
    h.state_mut().set_tool(Tool::Modify);
    h.state_mut().selection = vec![device];
    h.run();
    pick(&mut h, Role::CheckBox, "Top cable entry");
    assert!(!h.state().status.error, "{}", h.state().status.text);
    pick(&mut h, Role::CheckBox, "Right cable entry");
    assert!(!h.state().status.error, "{}", h.state().status.text);
    let Some(bimcraft_core::model::Element::Component(component)) = h.state().session.model.elements.get(device) else {
        panic!("expected equipment");
    };
    use bimcraft_core::model::DeviceSide;
    assert_eq!(component.connection_sides, [DeviceSide::Top, DeviceSide::Right]);
}

#[test]
fn stage4_connect_equipment_to_wall_in_plan_and_3d() {
    for three_d in [false, true] {
        let mut h = app(r#"wall {"points":[[0,0],[6000,0]],"height":6000}
component {"family":"Fire Alarm Panel","type":"300 x 400","at":[1000,-100],"connection_sides":["top"]}
wire {"points":[[1040,-102],[1040,-102]],"offset":3000,"end_offset":5000}
cable_carrier {"points":[[1040,-300],[1040,-300]],"offset":3000,"end_offset":5000,"type":"Tray 100 x 50"}"#);
        if three_d {
            press(&mut h, "Default 3D View");
        }
        let wall = ids(&h, "wall")[0];
        let wire = ids(&h, "wire")[0];
        let carrier = ids(&h, "cablecarrier")[0];
        h.state_mut().session.execute("run_mount", &json!({"id":carrier,"host":wall,"face":"interior"})).unwrap();
        h.state_mut().selection = vec![wire, ids(&h, "component")[0]];
        h.state_mut().act(crate::context::Action::ConnectEquipmentToWire);
        h.run();
        choose(&mut h, "Mounting surface", &format!("Wall {wall}"));
        choose(&mut h, "Route carrier", &format!("{carrier}: Tray 100 x 50"));
        type_role(&mut h, Role::TextInput, "Minimum bend radius", "100.4");
        press(&mut h, "Connect");
        assert!(!h.state().status.error, "{}", h.state().status.text);
        let model = &h.state().session.model;
        let connection = &model.elements.get(wire).unwrap().run().unwrap().connections[0];
        assert_eq!(connection.surface.as_ref().unwrap().host, Some(model.guid(wall)));
        assert_eq!(connection.carrier, Some(model.guid(carrier)));
        assert_eq!(connection.min_bend_radius, Some(100.4));
        h.state_mut().act(crate::context::Action::ConnectEquipmentToWire);
        h.run();
        press(&mut h, "Connect");
        assert!(!h.state().status.error, "{}", h.state().status.text);
        let model = &h.state().session.model;
        assert_eq!(model.elements.get(wire).unwrap().run().unwrap().connections[0].min_bend_radius, Some(100.4));
        h.state_mut().session.execute("delete", &json!({"ids":[wall]})).unwrap();
        let before = h.state().session.model.to_json().unwrap();
        h.state_mut().act(crate::context::Action::ConnectEquipmentToWire);
        h.run();
        assert!(h.query_by_label("The mounting wall was deleted. Select a new wall or a fixed point to reconnect.").is_some());
        press(&mut h, "Cancel");
        assert_eq!(h.state().session.model.to_json().unwrap(), before);
    }
}

#[test]
fn stage4_selected_carrier_offers_surface_mount_in_plan_and_3d() {
    for three_d in [false, true] {
        let mut h = app("wall {\"points\":[[0,0],[5000,0]]}\ncable_carrier {\"points\":[[500,-400],[3500,-400]],\"offset\":2000}");
        if three_d {
            press(&mut h, "Default 3D View");
        }
        h.state_mut().selection = ids(&h, "cablecarrier");
        assert_eq!(h.state().selection.len(), 1);
        h.run();
        assert!(h.state().context_items().into_iter().flatten().any(|item| { item.enabled && item.action.label() == "Mount to Surface" }));
        let carrier = h.state().selection[0];
        let wall = ids(&h, "wall")[0];
        h.state_mut().act(crate::context::Action::MountToSurface);
        h.run();
        press(&mut h, "Interior");
        assert!(!h.state().status.error, "{}", h.state().status.text);
        let model = &h.state().session.model;
        let mount = model.elements.get(carrier).unwrap().run().unwrap().mount.as_ref().unwrap();
        assert_eq!(mount.host, model.guid(wall));
        assert_eq!(mount.face, "interior");
    }
}

#[test]
fn stage4_shift_drag_mounts_carrier_on_plan_wall() {
    let mut h = app("wall {\"points\":[[0,0],[5000,0]]}\ncable_carrier {\"points\":[[500,-800],[3500,-800]],\"offset\":2000}");
    let carrier = ids(&h, "cablecarrier")[0];
    let wall = ids(&h, "wall")[0];
    h.state_mut().selection = vec![carrier];
    h.run();
    let from = h.state().screen(P2(1800.0, -800.0));
    let to = h.state().screen(P2(1800.0, -75.0));
    h.event(Event::ModifiersChanged(Modifiers::SHIFT));
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::SHIFT });
    h.run();
    for t in [0.25, 0.5, 0.75, 1.0] {
        h.hover_at(from + (to - from) * t);
        h.run();
    }
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::SHIFT });
    h.run();
    let model = &h.state().session.model;
    let mount = model.elements.get(carrier).unwrap().run().unwrap().mount.as_ref().expect("Shift-drag mounts the selected carrier");
    assert_eq!(mount.host, model.guid(wall));
    assert_eq!(mount.face, "interior");
}

#[test]
fn stage4_shift_drag_mounts_carrier_in_3d_without_orbiting() {
    let mut h = app("wall {\"points\":[[0,0],[5000,0]]}\ncable_carrier {\"points\":[[500,-800],[3500,-800]],\"offset\":2000}");
    press(&mut h, "Default 3D View");
    let carrier = ids(&h, "cablecarrier")[0];
    let wall = ids(&h, "wall")[0];
    h.state_mut().selection = vec![carrier];
    h.run();
    let camera = h.state().orbit.camera;
    let from = h.state().screen3([1800.0, -800.0, 2000.0]);
    let to = h.state().screen3([2600.0, -100.0, 2300.0]);
    h.event(Event::ModifiersChanged(Modifiers::SHIFT));
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::SHIFT });
    h.run();
    for t in [0.25, 0.5, 0.75, 1.0] {
        h.hover_at(from + (to - from) * t);
        h.run();
    }
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::SHIFT });
    h.run();
    let model = &h.state().session.model;
    let mount = model.elements.get(carrier).unwrap().run().unwrap().mount.as_ref().expect("Shift-drag mounts the selected carrier");
    assert_eq!(mount.host, model.guid(wall));
    assert_eq!(mount.face, "interior");
    assert_eq!(h.state().orbit.camera, camera);
}

#[test]
fn stage4_shift_drag_mounts_carrier_on_plan_floor() {
    let mut h = app(
        "floor {\"boundary\":[[0,0],[5000,0],[5000,3000],[0,3000]]}\ncable_carrier {\"points\":[[500,800],[3500,800]],\"offset\":2000}",
    );
    h.state_mut()
        .session
        .execute(
            "floor",
            &json!({
                "level": 100001,
                "boundary": [[0,0],[5000,0],[5000,3000],[0,3000]]
            }),
        )
        .unwrap();
    let carrier = ids(&h, "cablecarrier")[0];
    let floor = ids(&h, "floor")[0];
    h.state_mut().selection = vec![carrier];
    h.run();
    let from = h.state().screen(P2(1800.0, 800.0));
    let to = h.state().screen(P2(1800.0, 1500.0));
    h.event(Event::ModifiersChanged(Modifiers::SHIFT));
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::SHIFT });
    h.run();
    for t in [0.25, 0.5, 0.75, 1.0] {
        h.hover_at(from + (to - from) * t);
        h.run();
    }
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::SHIFT });
    h.run();
    let model = &h.state().session.model;
    let mount = model.elements.get(carrier).unwrap().run().unwrap().mount.as_ref().expect("Shift-drag mounts the selected carrier");
    assert_eq!(mount.host, model.guid(floor));
    assert_eq!(mount.face, "top");
}

#[test]
fn stage41_wire_chain_starts_at_equipment_height() {
    for (three_d, manual) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut h = app(r#"floor {"boundary":[[0,0],[8000,0],[8000,6000],[0,6000]]}"#);
        let level = h.state().plan_level().unwrap();
        h.state_mut().run("modify", json!({"id":level,"view_range":{"top":3000,"cut":2300,"bottom":0,"depth":0}})).unwrap();
        h.state_mut().run("component", json!({"family":"Fire Alarm Panel","at":[1000,1000],"offset":200})).unwrap();
        let device = ids(&h, "component")[0];
        if three_d {
            press(&mut h, "Default 3D View");
        }
        shortcut(&mut h, "EW");
        h.state_mut().beam_offset = "3000".into();
        h.state_mut().run_justify = bimcraft_core::model::Justify::Centre;
        h.state_mut().chain = true;
        h.run();
        stage4_click_world(&mut h, [1000.0, 950.0, 1850.0], three_d);
        assert_eq!(h.state().beam_offset, "1700.000 mm", "3D view: {three_d}");
        let height = if manual {
            h.state_mut().beam_offset = "2200".into();
            2200.0
        } else {
            1700.0
        };
        for point in [[3000.0, 1000.0, height], [5000.0, 1000.0, height]] {
            stage4_click_world(&mut h, point, three_d);
        }
        let wires = ids(&h, "wire");
        let model = &h.state().session.model;
        let mains: Vec<_> =
            wires.into_iter().filter(|id| matches!(model.elements.get(*id), Some(Element::Wire(wire)) if wire.feeder.is_none())).collect();
        assert_eq!(mains.len(), 2);
        assert!(matches!(model.elements.get(mains[0]), Some(Element::Wire(wire)) if wire.connections.len() == 1));
        for id in mains {
            let g = model.run_geom(model.elements.get(id).unwrap()).unwrap();
            assert_eq!([g.a[2], g.b[2]], [height; 2]);
        }
        h.state_mut().run("move", json!({"ids":[device],"by":[0,500]})).unwrap();
        let model = &h.state().session.model;
        assert!(model.elements.iter().any(|(_, element)| {
            matches!(element, Element::Wire(wire) if wire.feeder.as_ref().is_some_and(|f| f.leg == 0 || !manual))
                && model.run_geom(element).is_some_and(|g| g.a == [1000.0, 1500.0, 1700.0])
        }));
    }
}

#[test]
fn stage5_low_voltage_ribbon_creates_an_electrical_line_from_selection() {
    let mut h = app(STAGE5_LINE);
    stage5_create_line(&mut h);
}

const STAGE5_LINE: &str = r#"component {"family":"Fire Alarm Panel","type":"300 x 400","at":[0,0]}
component {"family":"Fire Alarm Panel","type":"300 x 400","at":[3000,0]}
wire {"points":[[0,0],[3000,0]]}"#;

fn stage5_create_line(h: &mut Harness<'_, BimApp>) {
    let devices = ids(h, "component");
    let wire = ids(h, "wire")[0];
    h.state_mut().selection = vec![devices[1], wire, devices[0]];
    press(h, "Low Voltage");
    press(h, "Electrical Lines");
    press(h, "Create Line from Selection");
    let line = ids(h, "electricalline")[0];
    let model = &h.state().session.model;
    let Some(Element::ElectricalLine(line)) = model.elements.get(line) else { panic!("electrical line missing") };
    assert_eq!(line.source, model.guid(devices[1]));
    assert_eq!(line.devices, vec![model.guid(devices[0])]);
    assert_eq!(line.segments, vec![model.guid(wire)]);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "renders stage 5 in three looks for visual inspection"]
fn stage5_visual_acceptance() {
    let output =
        std::env::var_os("DUMP").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("../../target/stage5-visual"));
    std::fs::create_dir_all(&output).unwrap();
    for (name, theme, light_canvas) in [
        ("light", egui::ThemePreference::Light, false),
        ("dark", egui::ThemePreference::Dark, false),
        ("dark-light-canvas", egui::ThemePreference::Dark, true),
    ] {
        let mut session = Session::new();
        session.script(STAGE5_LINE).unwrap();
        let mut state = BimApp::new(session);
        state.theme_wanted = Some(theme);
        state.light_canvas = light_canvas;
        let mut h = Harness::builder()
            .with_size([1280.0, 800.0])
            .with_max_steps(32)
            .renderer(egui_kittest::wgpu::WgpuTestRenderer::new())
            .build_ui_state(|ui, state: &mut BimApp| state.show(ui), state);
        h.run();
        stage5_create_line(&mut h);
        let line = ids(&h, "electricalline")[0];
        h.state_mut().selection.clear();
        h.run();
        press(&mut h, "Electrical Lines");
        press(&mut h, &format!("{line}  ⏵"));
        h.get_by_label("Renumber Electrical Line");
        h.render().unwrap().save(output.join(format!("electrical-line-{name}.png"))).unwrap();
    }
}

#[test]
fn carrier_ribbon_routes_current_level_then_remaining_project_wires() {
    let mut h = app(r#"level {"name":"Upper","elevation":3000}
wire {"system":"ots","points":[[0,0],[2000,0]]}
wire {"system":"ots","points":[[0,0],[2000,0]]}
wire {"system":"ots","level":"Upper","points":[[0,1000],[2000,1000]]}"#);
    press(&mut h, "Low Voltage");
    press(&mut h, "Route Carriers");
    press(&mut h, "Route Carriers on Level ⏵");
    press(&mut h, "Tray 100 x 50");
    assert_eq!(ids(&h, "cablecarrier").len(), 1);
    press(&mut h, "Route Carriers");
    press(&mut h, "Route Carriers in Project ⏵");
    press(&mut h, "Tray 100 x 50");
    assert_eq!(ids(&h, "cablecarrier").len(), 2);
    for carrier in ids(&h, "cablecarrier") {
        assert_eq!(h.state().session.model.elements.get(carrier).unwrap().run().unwrap().type_name, "Tray 100 x 50");
    }
    press(&mut h, "Route Carriers");
    press(&mut h, "Route Carriers in Project ⏵");
    press(&mut h, "Default");
    assert_eq!(ids(&h, "cablecarrier").len(), 2);
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(ids(&h, "cablecarrier").len(), 1);
}

#[test]
fn carrier_batch_shares_one_tray_for_three_wall_wires() {
    let mut h = app(r#"wall {"points":[[0,0],[8000,0]]}"#);
    let wall = h.state().session.model.guid(ids(&h, "wall")[0]);
    for cable in ["A", "B", "C"] {
        let result = h.state_mut().run(
            "wire",
            json!({"points":[[1000,-100],[6000,-100]],"offset":1200,
            "system":"ots","cable":cable,"mount":{"host":wall,"face":"interior"}}),
        );
        assert!(result.is_some(), "{}", h.state().status.text);
    }
    press(&mut h, "Low Voltage");
    press(&mut h, "Route Carriers");
    press(&mut h, "Route Carriers in Project ⏵");
    press(&mut h, "Tray 100 x 50");
    let carriers = ids(&h, "cablecarrier");
    assert_eq!(carriers.len(), 1, "{}", h.state().status.text);
    let m = &h.state().session.model;
    assert_eq!(ids(&h, "wire").len(), 3);
    for wire in ids(&h, "wire") {
        assert_eq!(m.elements.get(wire).unwrap().run().unwrap().carrier, Some(m.guid(carriers[0])));
    }
}

#[test]
fn carrier_batch_keeps_wires_separate_when_combined_fill_exceeds_limit() {
    let mut h = app(r#"type {"category":"wire","name":"Test wire","width":8,"round":true}
type {"category":"cablecarrier","name":"Test tray","width":10,"depth":10,"round":false}
cable_carrier_check {"mode":"warn","fill_percent":75,"configure":true,"default_type":"Test tray"}
wire {"system":"ots","type":"Test wire","points":[[0,0],[2000,0]]}
wire {"system":"ots","type":"Test wire","points":[[0,0],[2000,0]]}"#);
    press(&mut h, "Low Voltage");
    press(&mut h, "Route Carriers");
    press(&mut h, "Route Carriers in Project ⏵");
    press(&mut h, "Default");
    assert_eq!(ids(&h, "cablecarrier").len(), 2, "{}", h.state().status.text);
    assert!(h.state().session.model.carrier_warnings().is_empty());
}

#[test]
fn stage41_split_places_a_route_bend_and_undoes_in_one_step() {
    for (command, category, plane) in [
        ("wire", "wire", None),
        ("cable_carrier", "cablecarrier", None),
        ("wire", "wire", Some(2)),
        ("cable_carrier", "cablecarrier", Some(2)),
        ("wire", "wire", Some(1)),
    ] {
        let three_d = plane.is_some();
        let mut h = app(&format!(
            r#"floor {{"boundary":[[0,0],[8000,0],[8000,6000],[0,6000]]}}
{command} {{"points":[[1000,1000],[5000,1000]],"offset":1000,"justify":"centre"}}"#
        ));
        if let Some(axis) = plane {
            press(&mut h, "Default 3D View");
            h.state_mut().work_axis = axis;
        }
        let before = h.state().session.model.to_json().unwrap();
        h.state_mut().selection = ids(&h, category);
        let add_point =
            h.state().context_items().into_iter().flatten().find(|item| item.enabled && item.action.label() == "Add Route Point").unwrap();
        h.state_mut().act(add_point.action);
        stage4_click_world(&mut h, [3000.0, 1000.0, 1000.0], three_d);
        assert_eq!(ids(&h, category).len(), 1);
        assert!(
            matches!(h.state().tool, Tool::SplitRoute(..) | Tool::SplitRoute3D { .. }),
            "{category}, 3D={three_d}: {:?}",
            h.state().tool
        );
        let target = if plane == Some(1) { [3000.0, 1000.0, 2000.0] } else { [3000.0, 2000.0, 1000.0] };
        stage4_click_world(&mut h, target, three_d);
        let pieces = ids(&h, category);
        assert_eq!(pieces.len(), 2, "{category}, 3D={three_d}: {}", h.state().status.text);
        let m = &h.state().session.model;
        let joint = m.run_geom(m.elements.get(pieces[0]).unwrap()).unwrap().b;
        assert_eq!(joint, m.run_geom(m.elements.get(pieces[1]).unwrap()).unwrap().a);
        assert!(joint.into_iter().zip(target).all(|(actual, expected)| (actual - expected).abs() < 20.0), "{joint:?} != {target:?}");
        let after = m.to_json().unwrap();
        h.state_mut().run("undo", json!({})).unwrap();
        assert_eq!(h.state().session.model.to_json().unwrap(), before);
        h.state_mut().run("redo", json!({})).unwrap();
        assert_eq!(h.state().session.model.to_json().unwrap(), after);
    }
}

#[test]
fn wire_tool_taps_a_cable_and_branches_from_the_cut_vertex() {
    let mut h = app(r#"wire {"points":[[1000,1000],[5000,1000]],"offset":2500}"#);
    let cable = ids(&h, "wire")[0];
    let guid = h.state().session.model.guid(cable);
    let before = h.state().session.model.to_json().unwrap();
    shortcut(&mut h, "EW");
    click(&mut h, P2(3000.0, 1000.0));
    assert_eq!(ids(&h, "wire").len(), 2, "{}", h.state().status.text);
    assert!(matches!(h.state().tool, Tool::Run("wire", Some(at)) if (at - P2(3000.0, 1000.0)).length() < 1.0));
    click(&mut h, P2(3000.0, 3000.0));
    let wires = ids(&h, "wire");
    assert_eq!(wires.len(), 3, "{}", h.state().status.text);
    let m = &h.state().session.model;
    assert_eq!(m.guid(cable), guid);
    let branch = m.elements.get(*wires.last().unwrap()).unwrap().run().unwrap();
    assert!((branch.start - P2(3000.0, 1000.0)).length() < 1.0);
    assert!((branch.offset - 2500.0).abs() < 1e-6);
    // The branch shares the cut vertex with both halves of the tapped cable.
    let halves: Vec<_> = wires[..2].iter().map(|id| m.elements.get(*id).unwrap().run().unwrap()).collect();
    assert!(halves.iter().any(|r| (r.end - branch.start).length() < 1.0));
    assert!(halves.iter().any(|r| (r.start - branch.start).length() < 1.0));
    h.state_mut().run("undo", json!({})).unwrap();
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model.to_json().unwrap(), before);
}

#[test]
fn wire_chain_clicks_make_one_route_selected_and_deleted_as_a_whole() {
    let mut h = app("");
    shortcut(&mut h, "EW");
    click(&mut h, P2(1000.0, 1000.0));
    click(&mut h, P2(3000.0, 1000.0));
    click(&mut h, P2(3000.0, 3000.0));
    click(&mut h, P2(5000.0, 3000.0));
    let wires = ids(&h, "wire");
    assert_eq!(wires.len(), 3, "{}", h.state().status.text);
    let m = &h.state().session.model;
    let head = m.guid(wires[0]);
    let runs: Vec<_> = wires.iter().map(|id| m.elements.get(*id).unwrap().run().unwrap()).collect();
    for run in &runs {
        assert_eq!(run.route, Some(head));
    }
    // The chain shares exact vertices: no gaps between the segments of the cable.
    assert!((runs[0].end - runs[1].start).length() < 1e-6);
    assert!((runs[1].end - runs[2].start).length() < 1e-6);
    // A single pick exposes segment tools; expanding the selection keeps whole-route operations available.
    h.state_mut().pick_up(vec![wires[1]], Modifiers::NONE);
    assert_eq!(h.state().selection, vec![wires[1]]);
    h.state_mut().act(crate::context::Action::SelectWireRoute);
    assert_eq!(h.state().selection.len(), 3);
    let selection = h.state().selection.clone();
    h.state_mut().run("delete", json!({"ids":selection})).unwrap();
    assert!(ids(&h, "wire").is_empty());
}

#[test]
fn mounted_route_can_bend_and_move_on_its_wall_in_3d() {
    let mut h = app(r#"wall {"points":[[0,0],[8000,0]]}"#);
    press(&mut h, "Default 3D View");
    shortcut(&mut h, "EW");
    press(&mut h, "Free 3D");
    stage4_click_world(&mut h, [1500.0, -100.0, 1000.0], true);
    stage4_click_world(&mut h, [5500.0, -100.0, 1000.0], true);
    h.state_mut().escape();
    let wire = ids(&h, "wire")[0];
    h.state_mut().selection = vec![wire];
    h.state_mut().act(crate::context::Action::Move);
    stage4_click_world(&mut h, [3000.0, -100.0, 1000.0], true);
    stage4_click_world(&mut h, [3000.0, -100.0, 1500.0], true);
    let run = h.state().session.model.elements.get(wire).unwrap().run().unwrap();
    assert!((run.offset - 1500.0).abs() < 20.0, "{}", h.state().status.text);
    let route = h.state().session.model.run_geom(h.state().session.model.elements.get(wire).unwrap()).unwrap();
    h.state_mut().act(crate::context::Action::AddRoutePoint);
    stage4_click_world(&mut h, std::array::from_fn(|i| (route.a[i] + route.b[i]) / 2.0), true);
    stage4_click_world(&mut h, [3500.0, -100.0, 2200.0], true);
    assert_eq!(ids(&h, "wire").len(), 2, "{}", h.state().status.text);
    let run = h.state().session.model.elements.get(wire).unwrap().run().unwrap();
    assert!((run.end_offset.unwrap() - 2200.0).abs() < 20.0);
}

#[test]
fn stage41_connected_carrier_move_dialog_commits_only_the_chosen_edit() {
    for (three_d, choice) in
        [false, true].into_iter().flat_map(|view| ["Cancel", "Keep Connection", "Disconnect Equipment"].map(|choice| (view, choice)))
    {
        let mut h = app(r#"wire {"points":[[0,0],[3000,0]],"offset":3000}"#);
        let wire = ids(&h, "wire")[0];
        let carrier =
            h.state_mut().run("cable_carrier", json!({"from_wire":wire,"type":"Tray 100 x 50"})).unwrap()["ids"][0].as_u64().unwrap();
        let device =
            h.state_mut().run("component", json!({"family":"Fire Alarm Panel","at":[0,0],"offset":1000})).unwrap()["id"].as_u64().unwrap();
        h.state_mut().run("wire_connect", json!({"wire":wire,"device":device,"point":[0,0,0],"in_carrier":true})).unwrap();
        let before = h.state().session.model.to_json().unwrap();
        let before_device = h.state().session.model.elements.get(device).unwrap().clone();
        if three_d {
            press(&mut h, "Default 3D View");
        }
        h.state_mut().selection = vec![carrier];
        shortcut(&mut h, "MV");
        stage4_click_world(&mut h, [1500.0, 0.0, 3000.0], three_d);
        stage4_click_world(&mut h, [1500.0, 300.0, 3000.0], three_d);
        h.run();
        assert_eq!(h.state().session.model.to_json().unwrap(), before);
        press(&mut h, choice);
        let m = &h.state().session.model;
        if choice == "Cancel" {
            assert_eq!(m.to_json().unwrap(), before);
        } else {
            assert!(!h.state().status.error, "{}", h.state().status.text);
            let run = m.elements.get(wire).unwrap().run().unwrap();
            assert!((run.start.1 - 300.0).abs() < 15.0, "3D={three_d}: {}", run.start.1);
            assert_eq!(run.connections.is_empty(), choice == "Disconnect Equipment");
            assert_eq!(m.elements.get(device), Some(&before_device));
            let after = m.to_json().unwrap();
            let (opened, left_out) = bimcraft_core::model::Model::read(&after).unwrap();
            assert!(left_out.is_empty());
            for id in [wire, carrier] {
                let expected = m.elements.get(id).unwrap();
                let actual = opened.elements.get(id).unwrap();
                assert_eq!(opened.guid(id), m.guid(id));
                assert_eq!(actual.run().unwrap().carrier, expected.run().unwrap().carrier);
                assert_eq!(actual.run().unwrap().connections, expected.run().unwrap().connections);
                let actual = opened.run_geom(actual).unwrap();
                let expected = m.run_geom(expected).unwrap();
                for (a, b) in actual.a.into_iter().chain(actual.b).zip(expected.a.into_iter().chain(expected.b)) {
                    assert!((a - b).abs() < 1e-6);
                }
            }
            h.state_mut().run("undo", json!({})).unwrap();
            assert_eq!(h.state().session.model.to_json().unwrap(), before);
            h.state_mut().run("redo", json!({})).unwrap();
            assert_eq!(h.state().session.model.to_json().unwrap(), after);
        }
    }
}

#[test]
fn stage41_3d_move_raises_a_run_in_each_vertical_work_plane() {
    for axis in [0, 1] {
        let mut h = app(r#"wire {"points":[[0,0],[3000,0]],"offset":3000,"justify":"centre"}"#);
        let wire = ids(&h, "wire")[0];
        press(&mut h, "Default 3D View");
        h.state_mut().selection = vec![wire];
        h.state_mut().work_axis = axis;
        shortcut(&mut h, "MV");
        stage4_click_world(&mut h, [1500.0, 0.0, 3000.0], true);
        stage4_click_world(&mut h, [1500.0, 0.0, 3200.0], true);
        let model = &h.state().session.model;
        let geometry = model.run_geom(model.elements.get(wire).unwrap()).unwrap();
        assert!((geometry.a[2] - 3200.0).abs() < 15.0, "axis {axis}: {:?}", geometry.a);
    }
}

#[test]
fn stage41_3d_places_equipment_on_visible_wall_face() {
    let mut h = app(r#"wall {"points":[[0,0],[8000,0]],"height":3000}"#);
    press(&mut h, "Default 3D View");
    shortcut(&mut h, "FA");
    press(&mut h, "Place on Face");
    let before = h.state().session.model.to_json().unwrap();
    stage4_click_world(&mut h, [4000.0, -100.0, 1800.0], true);
    let device = ids(&h, "component")[0];
    let model = &h.state().session.model;
    let Some(Element::Component(component)) = model.elements.get(device) else { panic!("expected wall equipment") };
    assert!((component.at.1 + 100.0).abs() < 1.0);
    assert!((component.offset - 300.0).abs() < 15.0);
    assert!(component.angle.abs() < 0.01);
    let after = model.to_json().unwrap();
    let (opened, left_out) = bimcraft_core::model::Model::read(&after).unwrap();
    assert!(left_out.is_empty());
    assert_eq!(opened.guid(device), model.guid(device));
    let Some(Element::Component(saved)) = opened.elements.get(device) else { panic!("expected saved equipment") };
    assert!((saved.at - component.at).length() < 1e-6);
    assert!((saved.offset - component.offset).abs() < 1e-6);
    assert!((saved.angle - component.angle).abs() < 1e-6);
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model.to_json().unwrap(), before);
    h.state_mut().run("redo", json!({})).unwrap();
    assert_eq!(h.state().session.model.to_json().unwrap(), after);
}

#[test]
fn move_command_repositions_wall_panel_in_3d() {
    let mut h = app(r#"wall {"points":[[0,0],[8000,0]]}"#);
    press(&mut h, "Default 3D View");
    shortcut(&mut h, "FA");
    press(&mut h, "Place on Face");
    stage4_click_world(&mut h, [4000.0, -100.0, 1800.0], true);
    let panel = ids(&h, "component")[0];
    h.state_mut().escape();
    h.state_mut().selection = vec![panel];
    h.state_mut().act(crate::context::Action::Move);
    stage4_click_world(&mut h, [5200.0, -100.0, 2100.0], true);
    let Some(Element::Component(component)) = h.state().session.model.elements.get(panel) else { panic!("expected panel") };
    assert!((component.at.0 - 5200.0).abs() < 20.0, "{}", h.state().status.text);
    assert!((component.offset - 600.0).abs() < 20.0);
    assert!(component.mount.is_some());
}

#[test]
fn equipment_placed_on_face_follows_its_wall_after_reopening() {
    let mut h = app(r#"wall {"points":[[0,0],[8000,0]]}"#);
    press(&mut h, "Default 3D View");
    shortcut(&mut h, "FA");
    press(&mut h, "Place on Face");
    stage4_click_world(&mut h, [4000.0, -100.0, 1800.0], true);
    let device = ids(&h, "component")[0];
    let wall = ids(&h, "wall")[0];
    let model = &h.state().session.model;
    let (reopened, _) = bimcraft_core::model::Model::read(&model.to_json().unwrap()).unwrap();
    let mut s = bimcraft_core::engine::Session::new();
    s.reset(reopened, None);
    let Some(Element::Component(before)) = s.model.elements.get(device).cloned() else { panic!("expected equipment") };
    s.execute("move", &json!({"ids":[wall],"by":[250,500]})).unwrap();
    let Some(Element::Component(after)) = s.model.elements.get(device) else { panic!("expected equipment") };
    assert!((after.at - before.at - P2(250.0, 500.0)).length() < 1e-6);
}

#[test]
fn shift_drag_reorients_equipment_on_a_perpendicular_wall() {
    let mut h = app(r#"wall {"points":[[0,0],[0,6000]]}
component {"family":"Fire Alarm Panel","at":[2500,2000],"offset":200}"#);
    press(&mut h, "Default 3D View");
    let device = ids(&h, "component")[0];
    h.state_mut().selection = vec![device];
    h.run();
    let camera = h.state().orbit.camera;
    let from = h.state().screen3([2500.0, 1950.0, 1850.0]);
    let to = h.state().screen3([100.0, 3500.0, 2000.0]);
    h.event(Event::ModifiersChanged(Modifiers::SHIFT));
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::SHIFT });
    h.run();
    for t in [0.25, 0.5, 0.75, 1.0] {
        h.hover_at(from + (to - from) * t);
        h.run();
    }
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::SHIFT });
    h.run();
    let Some(Element::Component(component)) = h.state().session.model.elements.get(device) else { panic!("expected equipment") };
    assert!((component.at.0 - 100.0).abs() < 1.0, "{:?}", component.at);
    assert!((component.angle - 90.0).abs() < 0.01);
    assert_eq!(h.state().orbit.camera, camera);
}

#[test]
fn stage41_3d_places_equipment_on_floor_top() {
    let mut h = app(r#"floor {"boundary":[[0,0],[8000,0],[8000,6000],[0,6000]]}"#);
    press(&mut h, "Default 3D View");
    shortcut(&mut h, "FA");
    press(&mut h, "Place on Face");
    stage4_click_world(&mut h, [4000.0, 3000.0, 0.0], true);
    let model = &h.state().session.model;
    let device = ids(&h, "component")[0];
    let Some(Element::Component(component)) = model.elements.get(device) else { panic!("expected floor equipment") };
    let bottom = model.component_local_pieces(component).iter().map(|piece| piece.bottom).min_by(f64::total_cmp).unwrap();
    assert!((component.at.0 - 4000.0).abs() < 20.0);
    assert!((component.at.1 - 3000.0).abs() < 20.0);
    assert!((model.elevation(component.level) + component.offset + bottom).abs() < 1e-6);
}

#[test]
fn stage41_3d_places_equipment_under_ceiling() {
    let mut h = app(r#"ceiling {"boundary":[[0,0],[8000,0],[8000,6000],[0,6000]],"offset":2600}"#);
    press(&mut h, "Default 3D View");
    let state = h.state_mut();
    let camera = state.orbit.camera.unwrap();
    let scene = bimcraft_core::view3d::Scene::new(&state.session.model);
    state.orbit.camera = Some(scene.fit(camera.azimuth, -35.0, camera.width, camera.height));
    h.run();
    shortcut(&mut h, "FA");
    press(&mut h, "Place on Face");
    stage4_click_world(&mut h, [4000.0, 3000.0, 2600.0], true);
    let model = &h.state().session.model;
    let device = ids(&h, "component")[0];
    let Some(Element::Component(component)) = model.elements.get(device) else { panic!("expected ceiling equipment") };
    let top = model.component_local_pieces(component).iter().map(|piece| piece.top).max_by(f64::total_cmp).unwrap();
    assert!((component.at.0 - 4000.0).abs() < 20.0);
    assert!((component.at.1 - 3000.0).abs() < 20.0);
    assert!((model.elevation(component.level) + component.offset + top - 2600.0).abs() < 1e-6);
}

#[test]
fn free_3d_routes_snap_to_surfaces_and_share_the_ortho_preview() {
    for (host, face, script, a, cursor, normal) in [
        ("wall", "interior", r#"wall {"points":[[0,0],[8000,0]]}"#, [1500.0, -100.0, 1000.0], [4500.0, -100.0, 2200.0], [0.0, -1.0, 0.0]),
        (
            "floor",
            "top",
            r#"floor {"boundary":[[0,0],[8000,0],[8000,6000],[0,6000]]}"#,
            [1500.0, 1500.0, 0.0],
            [4500.0, 2500.0, 0.0],
            [0.0, 0.0, 1.0],
        ),
        (
            "ceiling",
            "bottom",
            r#"ceiling {"boundary":[[0,0],[8000,0],[8000,6000],[0,6000]],"offset":2600}"#,
            [1500.0, 1500.0, 2600.0],
            [4500.0, 2500.0, 2600.0],
            [0.0, 0.0, -1.0],
        ),
    ] {
        for (key, category, ortho) in [("EW", "wire", false), ("CC", "cablecarrier", true)] {
            let mut h = app(script);
            press(&mut h, "Default 3D View");
            if host == "ceiling" {
                let state = h.state_mut();
                let camera = state.orbit.camera.unwrap();
                let scene = bimcraft_core::view3d::Scene::new(&state.session.model);
                state.orbit.camera = Some(scene.fit(camera.azimuth, -35.0, camera.width, camera.height));
                h.run();
            }
            shortcut(&mut h, key);
            press(&mut h, "Free 3D");
            h.state_mut().constrain = ortho;
            let b = if ortho { [cursor[0], a[1], a[2]] } else { cursor };
            let start = h.state().screen3(a);
            h.hover_at(start);
            h.run();
            assert!(h.output().shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Circle(circle) if circle.center.distance(start) < 2.0 && (circle.radius - 5.0).abs() < f32::EPSILON)));
            stage4_click_world(&mut h, a, true);
            h.hover_at(h.state().screen3(cursor));
            h.run();
            let preview: Vec<_> = h
                .output()
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::LineSegment { points, stroke } if (stroke.width - 1.5).abs() < f32::EPSILON => Some(*points),
                    _ => None,
                })
                .collect();
            stage4_click_world(&mut h, cursor, true);
            let id = ids(&h, category)[0];
            let model = &h.state().session.model;
            let element = model.elements.get(id).unwrap();
            let mount = element.run().unwrap().mount.as_ref().unwrap();
            assert_eq!(mount.host, model.guid(ids(&h, host)[0]));
            assert_eq!(mount.face, face);
            let g = model.run_geom(element).unwrap();
            let expected = [h.state().screen3(g.a), h.state().screen3(g.b)];
            assert!(preview.iter().any(|points| points.iter().zip(expected).all(|(actual, expected)| actual.distance(expected) < 2.0)));
            let physical = |p: [f64; 3]| std::array::from_fn::<_, 3, _>(|i| p[i] + normal[i] * g.depth / 2.0);
            let (a, b) = (physical(a), physical(b));
            for (actual, expected) in g.a.into_iter().chain(g.b).zip(a.into_iter().chain(b)) {
                assert!((actual - expected).abs() < 20.0, "{category}: {actual} != {expected}");
            }
        }
    }
}

#[test]
fn free_3d_route_turns_the_corner_between_ceiling_and_wall_mounted() {
    let mut h = app(r#"wall {"points":[[0,0],[8000,0]]}
ceiling {"boundary":[[0,-200],[8000,-200],[8000,6000],[0,6000]],"offset":2600}"#);
    press(&mut h, "Default 3D View");
    let state = h.state_mut();
    let camera = state.orbit.camera.unwrap();
    let scene = bimcraft_core::view3d::Scene::new(&state.session.model);
    state.orbit.camera = Some(scene.fit(camera.azimuth, -35.0, camera.width, camera.height));
    h.run();
    shortcut(&mut h, "EW");
    press(&mut h, "Free 3D");
    // The start sits over the ceiling strip in front of the wall, so the camera ray reaches it without crossing the wall.
    stage4_click_world(&mut h, [2000.0, -150.0, 2600.0], true);
    stage4_click_world(&mut h, [5000.0, -100.0, 1500.0], true);
    let wires = ids(&h, "wire");
    assert_eq!(wires.len(), 2, "{}", h.state().status.text);
    let m = &h.state().session.model;
    let ceiling = m.guid(ids(&h, "ceiling")[0]);
    let wall = m.guid(ids(&h, "wall")[0]);
    let first = m.elements.get(wires[0]).unwrap().run().unwrap();
    let second = m.elements.get(wires[1]).unwrap().run().unwrap();
    let mount = first.mount.as_ref().unwrap();
    assert_eq!((mount.host, mount.face.as_str()), (ceiling, "bottom"));
    let mount = second.mount.as_ref().unwrap();
    assert_eq!((mount.host, mount.face.as_str()), (wall, "interior"));
    // The legs share the corner on the planes' intersection: over the wall point at the ceiling's height.
    assert!((first.end.0 - 5000.0).abs() < 1.0 && (first.end.1 + 100.0).abs() < 1.0);
    assert!((first.end - second.start).length() < 1e-6);
    // Clicks land within a pixel's rounding of the aimed point.
    assert!((first.offset - 2600.0).abs() < 1.0);
    assert!((second.offset - 2600.0).abs() < 1.0);
    assert!((second.end_offset.unwrap() - 1500.0).abs() < 1.0);
}

#[test]
fn free_3d_wire_drops_from_its_routing_height_to_a_clicked_device() {
    let mut h = app(r#"wall {"points":[[0,0],[8000,0]]}"#);
    let wall = h.state().session.model.guid(ids(&h, "wall")[0]);
    assert!(
        h.state_mut()
            .run(
                "component",
                json!({"family":"Outlet","type":"Low 300","at":[4000,-100],"offset":0,"mount":{"host":wall,"face":"interior"}})
            )
            .is_some(),
        "{}",
        h.state().status.text
    );
    let device = ids(&h, "component")[0];
    press(&mut h, "Default 3D View");
    shortcut(&mut h, "EW");
    press(&mut h, "Free 3D");
    stage4_click_world(&mut h, [1500.0, -100.0, 2500.0], true);
    stage4_click_world(&mut h, [4000.0, -100.0, 300.0], true);
    let m = &h.state().session.model;
    let main: Vec<_> = ids(&h, "wire").into_iter().filter(|id| m.elements.get(*id).unwrap().run().unwrap().feeder.is_none()).collect();
    assert_eq!(main.len(), 1, "{}", h.state().status.text);
    let run = m.elements.get(main[0]).unwrap().run().unwrap();
    assert!((run.start.0 - 1500.0).abs() < 1.0);
    assert!((run.end.0 - 4000.0).abs() < 1.0 && (run.end.1 + 100.0).abs() < 1.0);
    assert!((run.offset - 2500.0).abs() < 1.0);
    assert_eq!(run.connections.len(), 1);
    assert_eq!(run.connections[0].device, m.guid(device));
    assert_eq!(run.connections[0].end, 1);
    // The owned feeder drops from the routing height to the device's terminal.
    let feeder = ids(&h, "wire").into_iter().find(|id| m.elements.get(*id).unwrap().run().unwrap().feeder.is_some()).unwrap();
    let g = m.run_geom(m.elements.get(feeder).unwrap()).unwrap();
    let low = g.a[2].min(g.b[2]);
    assert!((low - 300.0).abs() < 20.0, "feeder reaches {low}, not the terminal");
}

#[test]
fn stage41_3d_draws_a_wire_in_each_work_plane() {
    for (axis, ortho) in [(0, false), (1, false), (0, true), (1, true), (2, true)] {
        let mut h = app(r#"floor {"boundary":[[0,0],[8000,0],[8000,6000],[0,6000]]}"#);
        press(&mut h, "Default 3D View");
        shortcut(&mut h, "EW");
        h.state_mut().work_axis = axis;
        h.state_mut().work_coordinate = "1000".into();
        h.state_mut().beam_offset = "1000".into();
        h.state_mut().constrain = ortho;
        h.state_mut().run_justify = bimcraft_core::model::Justify::Centre;
        h.run();
        let a = [1000.0, 1000.0, 1000.0];
        let mut b = [1000.0, 1000.0, 2000.0];
        if axis == 2 {
            b = [3000.0, 2000.0, 1000.0];
        } else {
            b[1 - axis] = 3000.0;
        }
        stage4_click_world(&mut h, a, true);
        assert!(ids(&h, "wire").is_empty());
        let clicked = b;
        if ortho {
            b[if axis == 2 { 1 } else { 2 }] = 1000.0;
        }
        let at = h.state().screen3(clicked);
        h.hover_at(at);
        h.run();
        let expected = [h.state().screen3(a), h.state().screen3(b)];
        assert!(
            h.output().shapes.iter().any(|shape| matches!(
                &shape.shape,
                egui::Shape::LineSegment { points, stroke }
                    if (stroke.width - 1.5).abs() < f32::EPSILON
                        && points.iter().zip(expected).all(|(actual, expected)| actual.distance(expected) < 2.0)
            )),
            "missing route preview on axis {axis}, Ortho={ortho}"
        );
        assert!(ids(&h, "wire").is_empty());
        stage4_click_world(&mut h, clicked, true);
        let wire = ids(&h, "wire")[0];
        let m = &h.state().session.model;
        let g = m.run_geom(m.elements.get(wire).unwrap()).unwrap();
        for (actual, expected) in g.a.into_iter().chain(g.b).zip(a.into_iter().chain(b)) {
            assert!((actual - expected).abs() < 20.0, "axis {axis}: {actual} != {expected}");
        }
    }
}

#[test]
fn equipment_height_by_bottom_edge_stands_the_typed_height_on_the_bottom() {
    let mut h = app(r#"wall {"points":[[0,0],[8000,0]],"height":3000}"#);
    h.state_mut().set_tool(Tool::Component);
    // An outlet's plate stands 250..350 at offset 0: its mounting reference (300) is its centre, not its bottom.
    h.state_mut().component = Some(("Outlet".into(), "Low 300".into()));
    h.state_mut().height_by_bottom = true;
    h.state_mut().component_offset = "1000".into();
    h.run();
    click(&mut h, P2(2000.0, -100.0));
    let device = ids(&h, "component")[0];
    let Some(Element::Component(c)) = h.state().session.model.elements.get(device) else { panic!("expected equipment") };
    assert!((c.offset - 750.0).abs() < 1e-6, "1000 over the level minus the 250 bottom: {}", c.offset);
}

#[test]
fn shift_places_equipment_at_its_normative_height() {
    let mut h = app(r#"wall {"points":[[0,0],[8000,0]],"height":3000}"#);
    h.state_mut().set_tool(Tool::Component);
    h.state_mut().component = Some(("Outlet".into(), "Low 300".into()));
    h.state_mut().component_offset = "5000".into();
    h.run();
    click_with(&mut h, P2(2000.0, -100.0), Modifiers::SHIFT);
    let device = ids(&h, "component")[0];
    let Some(Element::Component(c)) = h.state().session.model.elements.get(device) else { panic!("expected equipment") };
    assert!(c.offset.abs() < 1e-6, "the family's Mounting Height is its normative position: {}", c.offset);
}

#[test]
fn shift_places_equipment_without_a_normative_height_with_its_bottom_at_1500() {
    let mut h = app("");
    h.state_mut().set_tool(Tool::Component);
    h.state_mut().component = Some(("Kitchen Sink".into(), "1200 x 550".into()));
    h.state_mut().component_offset = "0".into();
    h.run();
    click_with(&mut h, P2(2000.0, 2000.0), Modifiers::SHIFT);
    let device = ids(&h, "component")[0];
    let m = &h.state().session.model;
    let Some(Element::Component(c)) = m.elements.get(device) else { panic!("expected equipment") };
    let bottom = m.component_local_pieces(c).iter().map(|piece| piece.bottom).min_by(f64::total_cmp).unwrap();
    assert!((m.elevation(c.level) + c.offset + bottom - 1500.0).abs() < 1e-6, "bottom at 1500: {}", c.offset + bottom);
}

#[test]
fn bottom_edge_mode_places_wall_equipment_by_its_bottom_in_3d() {
    let mut h = app(r#"wall {"points":[[0,0],[8000,0]],"height":3000}"#);
    press(&mut h, "Default 3D View");
    h.state_mut().set_tool(Tool::Component);
    h.state_mut().component = Some(("Outlet".into(), "Low 300".into()));
    h.state_mut().height_by_bottom = true;
    h.run();
    press(&mut h, "Place on Face");
    stage4_click_world(&mut h, [4000.0, -100.0, 1000.0], true);
    let device = ids(&h, "component")[0];
    let Some(Element::Component(c)) = h.state().session.model.elements.get(device) else { panic!("expected wall equipment") };
    assert!((c.offset - 750.0).abs() < 15.0, "clicked 1000 minus the 250 bottom: {}", c.offset);
}

#[test]
fn equipment_height_by_bottom_survives_the_settings_file() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("settings.json");
    let mut h = app("");
    h.state_mut().use_settings(path.clone());
    h.state_mut().height_by_bottom = true;
    h.state_mut().reopened();
    h.run();
    let mut restored = BimApp::new(Session::new());
    restored.use_settings(path);
    assert!(restored.height_by_bottom);
}

#[test]
fn a_detector_clicked_on_a_wall_in_3d_fits_its_mounting_base_to_the_face() {
    let mut h = app(r#"wall {"points":[[0,0],[8000,0]],"height":3000}"#);
    press(&mut h, "Default 3D View");
    h.state_mut().set_tool(Tool::Component);
    h.state_mut().component = Some(("Smoke Detector".into(), "3000".into()));
    h.state_mut().height_by_bottom = true;
    h.run();
    press(&mut h, "Place on Face");
    stage4_click_world(&mut h, [4000.0, -100.0, 2200.0], true);
    let id = ids(&h, "component")[0];
    let model = &h.state().session.model;
    let Some(Element::Component(c)) = model.elements.get(id) else { panic!("expected smoke detector") };
    assert!(c.mount.is_some());
    let pieces = model.component_pieces(c);
    let bottom = pieces.iter().map(|piece| piece.bottom).min_by(f64::total_cmp).unwrap();
    assert!((bottom - 2200.0).abs() < 15.0, "wall-mounted bottom: {bottom}");
    let points: Vec<_> = pieces.iter().flat_map(|piece| piece.tris.iter().flatten()).collect();
    assert!(points.iter().all(|p| p[1] <= -100.0 + 0.001));
    assert!(points.iter().any(|p| p[1] < -110.0));
}

#[test]
fn russian_queries_open_project_colors_and_plugins_in_both_interfaces() {
    for minimal in [false, true] {
        let mut h = app("");
        if minimal {
            press(&mut h, "Minimal interface");
        }
        for (query, action) in [("цвет", "Low Voltage Appearance"), ("плагины", "Plugins")] {
            assert!(h.state().find_matches(query).iter().any(|(_, _, f)| matches!(f,crate::find::Found::Action(a) if *a==action)));
            if minimal {
                type_role(&mut h, Role::TextInput, "Search tools", query);
                press(&mut h, action);
            } else {
                assert!(h.state_mut().execute_shortcut_action(action));
            }
            if action == "Plugins" {
                assert!(h.state().plugins_dialog);
                h.state_mut().plugins_dialog = false;
            } else {
                assert!(h.state().low_voltage_appearance.is_some());
                h.state_mut().low_voltage_appearance = None;
            }
            h.run();
        }
    }
}

#[test]
fn a_click_on_a_thin_trunk_in_3d_makes_one_tee() {
    let mut h = app(r#"wire {"points":[[500,1000],[3500,1000]],"system":"sps","offset":900}"#);
    press(&mut h, "Default 3D View");
    shortcut(&mut h, "EW");
    h.state_mut().beam_offset = "900".into();
    h.run();
    stage4_click_world(&mut h, [2000.0, 1500.0, 900.0], true);
    stage4_click_world(&mut h, [2000.0, 1000.0, 900.0], true);
    assert_eq!(ids(&h, "component").len(), 1);
}

#[test]
fn ios5_places_four_devices_on_one_floor_and_uses_the_selected_port() {
    let mut h = app(BOX);
    let level = h.state().plan_level().unwrap();
    h.state_mut().run("modify", json!({"id":level,"view_range":{"top":4000,"cut":3500,"bottom":0,"depth":0}})).unwrap();
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    for (i, label) in ["Camera", "Smoke Detector", "Card Reader", "Fire Alarm Panel"].into_iter().enumerate() {
        press(&mut h, "Device");
        press(&mut h, label);
        let y = if i == 2 { 3500.0 } else { 2000.0 };
        click(&mut h, P2(1200.0 + 1400.0 * i as f64, y));
        assert_eq!(ids(&h, "component").len(), i + 1, "{}", h.state().status.text);
    }
    let devices = ids(&h, "component");
    let m = &h.state().session.model;
    for &id in &devices {
        let Some(Element::Component(c)) = m.elements.get(id) else { panic!("expected a device") };
        assert!(!m.component_marks(c).is_empty(), "{}", c.family);
    }
    let terms = |device| {
        m.elements
            .with_guids()
            .filter_map(|(_, g, e)| match e {
                Element::ElectricalTerminal(t) if t.device == m.guid(device) => Some((t.name.clone(), g)),
                _ => None,
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let panel = terms(devices[3]);
    let detector = terms(devices[1]);
    let als = panel["АЛС 2"];
    let power = panel["L/N"];
    let spare = panel["АЛС 1"];
    let input = detector["АЛС"];
    let level = m.level_of(m.elements.get(devices[0]).unwrap()).unwrap();
    assert!(devices.iter().all(|id| m.level_of(m.elements.get(*id).unwrap()) == Some(level)));
    let camera_data = terms(devices[0])["Ethernet"];
    let reader_data = terms(devices[2])["Data"];
    assert_eq!(h.state().engineer_port_check(camera_data), Some(crate::engineer::PortCheck::CableLength));
    assert_eq!(h.state().engineer_port_check(reader_data), Some(crate::engineer::PortCheck::CableLength));
    let guid = m.guid(devices[3]);
    let det = m.guid(devices[1]);
    key(&mut h, Key::Escape);
    click(&mut h, P2(5400.0, 2000.0));
    h.get_by_role_and_label(Role::Button, "АЛС 2   ·   sps").click();
    h.run();
    press(&mut h, "Draw cable from port");
    assert_eq!(h.state().wire_start_connection.map(|(device, _)| device), Some(guid));
    click(&mut h, P2(2600.0, 2000.0));
    press(&mut h, "Place cable");
    let app = h.state_mut();
    assert!(app.session.model.elements.values().any(|e| matches!(e, Element::Wire(w) if w.system == "sps" && w.connections.iter().any(|c| c.terminal == Some(als)) && w.connections.iter().any(|c| c.device == det && c.terminal == Some(input)))), "{}",app.status.text);
    for (i, port, system) in [(3, power, "power"), (0, camera_data, "sot"), (2, reader_data, "skud")] {
        let x = 1200 + i * 1400;
        let device = app.session.model.guid(devices[i]);
        app.wire_ports.insert(device, port);
        let connection = app.wire_port_connection(device, 0.0);
        let y = if i == 2 { 3500 } else { 2000 };
        let made = app.run("wire", json!({"points":[[x,y],[x,y+1000]],"start_connection":connection})).unwrap();
        let id = made["ids"][0].as_u64().unwrap();
        assert_eq!(app.session.model.run_of(id).unwrap().system, system);
    }
    assert_eq!(app.engineer_port_check(als), Some(crate::engineer::PortCheck::Current));
    assert_eq!(app.engineer_port_check(power), Some(crate::engineer::PortCheck::ApparentPower));
    app.set_tool(Tool::Modify);
    app.selection = vec![devices[3]];
    h.run();
    for (label, value) in [("Apparent power (VA)", "460"), ("Voltage (V)", "230")] {
        h.get_by_role_and_label(Role::TextInput, label).focus();
        h.run();
        h.get_by_role_and_label(Role::TextInput, label).type_text(value);
        h.run();
    }
    assert!(h.query_by_label("I = 2.000 A").is_some());
    press(&mut h, "АЛС 2   ·   sps");
    let summary = crate::engineer::connected_load(&h.state().session.model, als);
    assert_eq!(summary.missing.len(), 1);
    assert!(crate::engineer::connected_load(&h.state().session.model, spare).devices.is_empty());
    h.state_mut().run("electrical_terminal", json!({"id":input,"load_ma":30})).unwrap();
    h.run();
    {
        let (label, value) = ("Limit (mA)", "100");
        h.get_by_role_and_label(Role::TextInput, label).focus();
        h.run();
        h.get_by_role_and_label(Role::TextInput, label).type_text(value);
        h.run();
    }
    assert!(h.query_by_label("Available current: 70.0 mA").is_some());
    h.set_size(vec2(1920.0, 1080.0));
    h.run();
    assert!(h.state().options_rect.contains(h.get_by_label("Available current: 70.0 mA").rect().center()));
    let app = h.state_mut();
    app.run("electrical_terminal", json!({"id":als,"limit_ma":100})).unwrap();
    assert_eq!(crate::engineer::connected_load(&app.session.model, als).known, 30.0);
    app.session.model.check().unwrap();
    if let Some(dir) = std::env::var_os("BIMCRAFT_IOS5_REVIEW") {
        let path = std::path::PathBuf::from(dir).join("Этаж ИОС5.bimc");
        app.run("save", json!({"path":path})).unwrap();
    }
    let wire = app
        .session
        .model
        .elements
        .iter()
        .find_map(|(&id, e)| matches!(e,Element::Wire(w) if w.connections.iter().any(|c|c.terminal==Some(als))).then_some(id))
        .unwrap();
    app.run("delete", json!({"ids":[wire]})).unwrap();
    assert!(crate::engineer::connected_load(&app.session.model, als).devices.is_empty());
    app.run("undo", json!({})).unwrap();
    assert_eq!(crate::engineer::connected_load(&app.session.model, als).known, 30.0);
}

#[test]
fn focus_line_counts_each_branch_load_once_and_keeps_ports_separate() {
    let mut s = Session::new();
    let made=s.script(r#"
        @panel = component {"family":"Fire Alarm Panel","at":[0,0]}
        @first = component {"family":"Smoke Detector","at":[2500,0]}
        @second = component {"family":"Smoke Detector","at":[2500,1200]}
        @out = electrical_terminal {"device":"@panel","name":"1","purpose":"als","system":"sps","limit_ma":40}
        @a = electrical_terminal {"device":"@first","name":"IN","purpose":"als","system":"sps","load_ma":12}
        @b = electrical_terminal {"device":"@second","name":"IN","purpose":"als","system":"sps","load_ma":19}
        electrical_terminal {"device":"@second","name":"DC","purpose":"dc","system":"dc","load_ma":150}
        wire {"points":[[0,0],[2500,0]],"start_connection":{"device":"@panel","terminal":"@out","free_port":true,"point":[0,0,0]},"end_connection":{"device":"@first","terminal":"@a","free_port":true,"point":[0,0,0]}}
        electrical_line {"source":"@panel","devices":["@first"],"system":"sps","terminals":["@out","@a","@b"],"branches":[{"from":"@first","devices":["@second"]}]}
    "#).unwrap();
    let guid = s.model.guid(made[3]["id"].as_u64().unwrap());
    let load = crate::engineer::connected_load(&s.model, guid);
    assert_eq!(load.devices.len(), 2);
    assert_eq!(load.known, 31.0);
    assert!(load.missing.is_empty());
    s.execute("electrical_terminal", &json!({"id":made[5]["id"],"load_ma":null})).unwrap();
    let load = crate::engineer::connected_load(&s.model, guid);
    assert_eq!(load.known, 12.0);
    assert_eq!(load.missing.len(), 1);
}

fn wall_pointer_path(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    let wall = h.get_by_role_and_label(Role::Button, "Стена").rect().center();
    click_at(h, wall);
    assert!(matches!(h.state().tool, Tool::Wall(_)));
    let offset = h.get_by_role_and_label(Role::TextInput, "Смещение:").rect();
    let label = h.get_by_role_and_label(Role::Label, "Смещение:").rect();
    let view = h.state().view_rect;
    let fields = h.state().options_rect;
    assert!(fields.contains_rect(offset) && fields.contains_rect(label), "{fields:?} {offset:?} {label:?}");
    assert!((label.center().y - offset.center().y).abs() < 2.);
    for x in [1280. / 3., 640., 2560. / 3.] {
        let start = egui::pos2(x, 400.);
        let a = start.distance(wall);
        let b = wall.distance(offset.center());
        let c = offset.center().distance(start);
        if x == 640. {
            // 02Б, docs/ergonomics/tasks.md. Logical distances between targets, not elapsed time.
            assert!(a + b + c <= 1385.9, "{wall:?} {offset:?} {}", a + b + c);
        }
        eprintln!(
            "{start:?} → {wall:?} → {:?} → {start:?}: {a:.1} + {b:.1} + {c:.1} = {:.1}, direct {:.1}",
            offset.center(),
            a + b + c,
            2. * a
        );
    }
    if let Some(out) = out {
        h.render().unwrap().save(out.join("wall.png")).unwrap();
    }
    click_at(h, offset.center());
    assert!(h.get_by_role_and_label(Role::TextInput, "Смещение:").is_focused());
    h.hover_at(egui::pos2(640., 400.));
    h.run();
    assert_eq!(view, h.state().view_rect);
}

#[test]
fn focus_wall_chain_stays_visible_and_changes_only_the_next_segment() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.run();
    press(&mut h, "Стена");
    let field = |h: &Harness<BimApp>| h.get_by_role_and_label(Role::TextInput, "Смещение:").rect();
    let offset = field(&h);
    let chain = h.get_by_role_and_label(Role::CheckBox, "Цепь").rect();
    assert!(h.state().options_rect.contains_rect(chain) && chain.bottom() <= offset.top());
    press(&mut h, "Прямоугольник");
    assert!(h.query_by_label("Цепь").is_none());
    assert_eq!(field(&h), offset);
    press(&mut h, "Линия");
    let before = walls(&h);
    click_at(&mut h, chain.center());
    assert!(!h.state().chain);
    for point in [P2(2000., 2000.), P2(5000., 2000.), P2(5000., 4000.)] {
        click(&mut h, point);
    }
    assert_eq!(walls(&h).len(), before.len() + 1);
    assert!(matches!(&h.state().tool, Tool::Wall(points) if points.len() == 1));
    key(&mut h, Key::Escape);
    press(&mut h, "Отменить");
    assert_eq!(walls(&h), before);
}

#[test]
fn focus_wall_pointer_path() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.run();
    wall_pointer_path(&mut h, None);
}

#[test]
#[ignore]
fn focus_wall_pointer_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    wall_pointer_path(&mut focus_render_plan(BOX), Some(&out));
}

#[test]
fn focus_reference_layout_keeps_direct_paths_outside_the_drawing() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().lang = crate::lang::Lang::Russian;
    for (width, height, side) in [(1280., 800., 240.), (903., 900., 240.)] {
        h.set_size(vec2(width, height));
        h.run();
        let view = h.state().view_rect;
        // egui_kittest gives the root UI an outer margin. Measure inside that margin.
        assert!((view.width() - (width - 2. * view.left() - side)).abs() < 1., "{view:?}");
        assert!((view.height() - (height - 2. * view.left() - 128.)).abs() < 1., "{view:?}");
        for name in ["Стена", "Дверь", "Окно", "Прибор", "КНС", "Трасса"] {
            let r = h.get_by_label(name).rect();
            assert!(r.left() >= view.right() && r.right() <= width && r.bottom() <= view.bottom(), "{name} {r:?}");
        }
        press(&mut h, "Стена");
        press(&mut h, "Прямоугольник");
        assert_eq!(h.state().shape(), crate::draw::Shape::Rectangle);
        assert_eq!(view, h.state().view_rect);
        let offset = h.get_by_role_and_label(Role::TextInput, "Смещение:").rect();
        assert!(offset.top() > view.top() && offset.bottom() < view.bottom(), "{offset:?}");
        press(&mut h, "Прибор");
        press(&mut h, "Камера");
        let height_field = h.get_by_role_and_label(Role::TextInput, "Высота от этажа").rect();
        assert!(height_field.left() >= view.right() && height_field.bottom() < view.bottom());
        let mount = h.get_by_label("Привязка к стене стороной крепления").rect();
        assert!(h.state().options_rect.contains_rect(mount), "{mount:?}");
        h.get_by_role_and_label(Role::Button, "Уровень 1");
        assert_eq!(view, h.state().view_rect);
        press(&mut h, "Выбор");
    }
}

#[test]
fn focus_docks_tools_outside_the_plan_and_keeps_carriers_available() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    let tool = h.get_by_label("Device").rect();
    let plan = h.state().view_rect;
    assert!(tool.left() >= plan.right());
    assert!(h.get_by_label("Save").rect().bottom() <= plan.top());
    press(&mut h, "Cable Carrier");
    assert_eq!(h.state().tool, Tool::Run("cablecarrier", None));
    press(&mut h, "Select");
    assert_eq!(h.state().tool, Tool::Modify);
}

#[test]
fn focus_device_choices_stay_under_the_device_in_the_tools_palette() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    press(&mut h, "Device");
    let device = h.get_by_label("Device").rect();
    let camera = h.get_by_label("Camera").rect();
    assert!(camera.top() >= device.bottom());
    assert!(camera.left() >= device.right() - 145.);
    press(&mut h, "Camera");
    assert_eq!(h.state().tool, Tool::Component);
    assert!(!h.state().focus_device_choices);
}

#[test]
fn focus_palette_keeps_primary_tools_and_parameter_column_stable() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().lang = crate::lang::Lang::Russian;
    for (size, expected) in [(vec2(1280., 800.), "2700 мм"), (vec2(903., 900.), "2800 мм")] {
        h.set_size(size);
        h.run();
        let tools = |h: &Harness<BimApp>| ["Стена", "Прибор", "Трасса", "КНС"].map(|name| h.get_by_label(name).rect());
        let before = tools(&h);
        let mut bottom = 0.;
        let mut columns = [0.; 5];
        for names in [
            ["Выбор", "Ось", "Уровень", "Разрез", "Фасад"],
            ["Стена", "Колонна", "Балка", "Перекрытие", "Потолок"],
            ["Крыша", "Лестница", "Окно", "Дверь", "Помещение"],
            ["Прибор", "Трасса", "КНС", "Труба", "Трубопровод"],
            ["ЗКПС", "Зона СОУЭ", "Отказы АЛС", "Матрица СПС и СОУЭ", "Акустика СОУЭ"],
            ["Измерить", "Параллельный размер", "Марка по категории", "Текст", "Линия детализации"],
        ] {
            let row = names.map(|name| h.get_by_role_and_label(Role::Button, name).rect());
            if bottom == 0. {
                columns = row.map(|r| r.left());
            }
            assert_eq!(columns, row.map(|r| r.left()));
            assert!(row.windows(2).all(|pair| pair[0].right() + 5. <= pair[1].left()));
            for rect in row {
                assert_eq!(rect.size(), before[0].size());
                assert_eq!(rect.top(), row[0].top());
                assert!(rect.top() > bottom && rect.bottom() <= h.state().options_rect.top(), "{names:?} {rect:?}");
                assert!(rect.height() >= 28. && rect.width() >= 36.);
            }
            bottom = row[0].bottom();
        }
        press(&mut h, "Прибор");
        assert_eq!(tools(&h), before);
        let camera = h.get_by_role_and_label(Role::Button, "Камера").rect();
        let families = h.get_by_role_and_label(Role::Button, "Семейства проекта").rect();
        assert!(families.right() <= h.state().options_rect.right() && families.bottom() < h.state().options_rect.top());
        assert!(camera.top() > before[1].bottom() && camera.bottom() < h.state().options_rect.top());
        press(&mut h, "Камера");
        let device = h.state().options_rect;
        assert!(device.contains_rect(h.get_by_role_and_label(Role::Label, "Тип:").rect()));
        let height = h.get_by_role_and_label(Role::TextInput, "Высота от этажа");
        // Reusing the same type keeps the last mounting height.
        assert_eq!(height.value().as_deref(), Some(expected));
        type_into(&mut h, "Высота от этажа", "2,8 м");
        assert_eq!(h.get_by_role_and_label(Role::TextInput, "Высота от этажа").value().as_deref(), Some("2,8 м"));
        assert!(h.query_by_label("Z  2800 мм").is_some());
        press(&mut h, "Стена");
        press(&mut h, "Прямоугольник");
        let wall = h.state().options_rect;
        assert!((wall.left() - device.left()).abs() < 1., "{wall:?} / {device:?}");
        let label = h.get_by_role_and_label(Role::Label, "Смещение:").rect();
        let offset = h.get_by_role_and_label(Role::TextInput, "Смещение:").rect();
        assert!(wall.contains_rect(offset) && offset.left() > label.right());
        assert!((offset.center().y - label.center().y).abs() < 2.);
        assert_eq!(tools(&h), before);
        press(&mut h, "Выбор");
    }
}

#[test]
fn focus_header_keeps_the_current_tab_visible_and_filters_open_views() {
    let mut script = BOX.to_owned();
    for i in 1..=9 {
        script.push_str(&format!(
            r#"
sheet {{"name":"Drawing number {i} with a long title","number":"A10{i}"}}"#
        ));
    }
    let mut h = app(&script);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    let plan = h.state().sheet;
    let title = h.state().view_title(plan);
    for id in ids(&h, "sheet") {
        h.state_mut().open_sheet(Sheet::Paper(id));
    }
    for width in [1280., 903., 650.] {
        h.set_size(vec2(width, 800.));
        h.run();
        let app = h.state();
        let rect = app.tab_rects.iter().find(|(sheet, _)| *sheet == app.front).unwrap().1;
        let menu = h.get_by_role_and_label(Role::Button, "Views").rect();
        assert!(rect.left() >= 0. && rect.right() <= menu.left(), "{rect:?} {menu:?}");
        assert!(menu.right() <= h.get_by_label("Find").rect().left());
    }
    press(&mut h, "Views");
    type_into(&mut h, "Search open views", "FLOOR PLAN");
    assert!(h.query_by_label(&title).is_some());
    press(&mut h, &title);
    assert_eq!(h.state().sheet, plan);
    assert!(h.query_by_label("Search open views").is_none());
    press(&mut h, "Views");
    type_into(&mut h, "Search open views", "A107");
    key(&mut h, Key::Enter);
    assert_eq!(h.state().sheet, Sheet::Paper(ids(&h, "sheet")[6]));
    press(&mut h, "Find");
    assert!(h.state().find.is_some());
}

#[test]
fn focus_colors_follow_the_design_and_preserve_user_overrides() {
    use crate::style;
    use bimcraft_core::render::PAPER;
    use egui::Color32 as C;
    let mut h = app("");
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().theme_wanted = Some(egui::ThemePreference::Dark);
    h.run();
    assert_eq!(crate::canvas::color(PAPER), C::from_rgb(17, 24, 32));
    assert_eq!(style::pal().panel, C::from_rgb(28, 38, 49));
    assert_eq!(style::pal().accent, C::from_rgb(128, 191, 255));
    h.state_mut().light_canvas = true;
    h.run();
    assert_eq!(crate::canvas::color(PAPER), C::from_rgb(238, 242, 245));
    assert!(style::dark() && !style::canvas_dark());
    assert_eq!(style::snap_ink(), Some(C::from_rgb(0, 109, 97)));
    assert_eq!(style::snap_label_ink(), C::from_rgb(98, 225, 201));
    h.state_mut().theme_wanted = Some(egui::ThemePreference::Light);
    h.run();
    assert_eq!(style::pal().panel, C::WHITE);
    assert_eq!(style::pal().accent, C::from_rgb(7, 92, 176));
    h.state_mut().canvas_colour = Some([40, 50, 60]);
    h.state_mut().panel_colour = Some([21, 31, 41]);
    h.run();
    assert_eq!(crate::canvas::color(PAPER), C::from_rgb(40, 50, 60));
    assert_eq!(style::pal().panel, C::from_rgb(21, 31, 41));
    h.state_mut().canvas_colour = None;
    h.state_mut().panel_colour = None;
    h.state_mut().interface = crate::settings::Interface::Full;
    h.run();
    assert_eq!(style::pal(), style::LIGHT);
    assert_eq!(crate::canvas::color(PAPER), C::WHITE);
}

// Run the desktop Tab routing before egui sees the event, including when the cursor stays on the plan.
fn desktop_key(h: &mut Harness<BimApp>, key: Key) {
    let ctx = h.ctx.clone();
    let mut raw = egui::RawInput::default();
    for pressed in [true, false] {
        raw.events.push(Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: Modifiers::NONE });
    }
    eframe::App::raw_input_hook(h.state_mut(), &ctx, &mut raw);
    h.input_mut().events.append(&mut raw.events);
    h.run();
}

#[test]
fn focus_keyboard_reaches_tools_over_a_door_and_returns_tab_to_the_plan() {
    for width in [1280., 800.] {
        let mut h = app(SAMPLE);
        h.state_mut().use_desktop_settings(None);
        h.state_mut().lang = crate::lang::Lang::Russian;
        h.set_size(vec2(width, 800.));
        h.run();
        if width < 840. {
            press(&mut h, "Свернуть панель инструментов");
        }
        h.hover_at(h.state().screen(P2(2000., 0.)));
        h.run();
        let before = h.state().canvas.pick_position().unwrap();
        assert!(before.2 > 1);
        desktop_key(&mut h, Key::F6);
        assert!(h.get_by_role_and_label(Role::Button, "Выбор").is_focused(), "{width}");
        h.get_by_label("F6 · Вид");
        for _ in 0..5 {
            desktop_key(&mut h, Key::Tab);
        }
        assert!(h.get_by_role_and_label(Role::Button, "Стена").is_focused(), "{width}");
        assert_eq!(h.state().canvas.pick_position(), Some(before));
        desktop_key(&mut h, Key::F6);
        assert!(!h.ctx.egui_wants_keyboard_input());
        desktop_key(&mut h, Key::Tab);
        assert_eq!(h.state().canvas.pick_position().unwrap().1, before.1 + 1);
        assert_eq!(h.state().tool, Tool::Modify);
    }
}

#[test]
fn focus_keyboard_names_the_button_before_activation_and_tracks_shortcuts() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.run();
    h.get_by_label("F6 · Инструменты");
    desktop_key(&mut h, Key::F6);
    desktop_key(&mut h, Key::ArrowDown);
    assert!(painted_text(&h).iter().any(|s| s == "Стена · Ctrl+WA"));
    assert_eq!(h.state().tool, Tool::Modify);
    h.state_mut().custom_shortcuts.insert("ZZ".into(), "Wall".into());
    h.run();
    assert!(painted_text(&h).iter().any(|s| s == "Стена · Ctrl+ZZ"));
    key(&mut h, Key::Enter);
    assert!(matches!(h.state().tool, Tool::Wall(_)));
    key(&mut h, Key::Tab);
    assert!(h.get_by_role_and_label(Role::Button, "Колонна").is_focused());
    assert!(matches!(h.state().tool, Tool::Wall(_)));
    key(&mut h, Key::Space);
    assert_eq!(h.state().tool, Tool::Column);
}

#[test]
#[ignore]
fn focus_keyboard_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    let mut h = focus_render_plan(BOX);
    press(&mut h, "Стена");
    desktop_key(&mut h, Key::F6);
    for k in [Key::ArrowDown, Key::ArrowDown, Key::ArrowRight, Key::ArrowRight] {
        desktop_key(&mut h, k);
    }
    assert!(h.get_by_role_and_label(Role::Button, "Окно").is_focused());
    h.render().unwrap().save(out.join("keyboard.png")).unwrap();
}

#[test]
fn focus_fire_icons_keep_their_labels_and_slots_when_the_palette_narrows() {
    let mut h = app("");
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().lang = crate::lang::Lang::Russian;
    for width in [1280., 903.] {
        h.set_size(vec2(width, 800.));
        h.run();
        let slot = |label| h.get_by_role_and_label(Role::Button, label).rect();
        let size = slot("Стена").size();
        let [detection, notification, faults, matrix, sound] =
            ["ЗКПС", "Зона СОУЭ", "Отказы АЛС", "Матрица СПС и СОУЭ", "Акустика СОУЭ"].map(slot);
        for rect in [detection, notification, faults, matrix, sound] {
            assert_eq!(rect.size(), size);
            assert!(rect.left() >= h.state().view_rect.right() && rect.right() <= width);
        }
        for pair in [detection, notification, faults, matrix, sound].windows(2) {
            assert_eq!(pair[0].top(), pair[1].top());
            assert!(pair[0].right() < pair[1].left());
        }
    }
}

fn check_dark_status(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    assert!(crate::style::dark() && crate::style::canvas_dark());
    assert_eq!(h.state().interface, crate::settings::Interface::Engineer);
    let view = h.state().view_rect;
    let check = |h: &Harness<BimApp>, starts: &str| {
        assert_eq!(view, h.state().view_rect);
        let text = h
            .output()
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.pos.y >= view.bottom() && t.galley.text().starts_with(starts) => Some(t),
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {starts} in {:?}", painted_text(h)));
        assert!(!text.galley.elided, "{}", text.galley.text());
        assert!(text.galley.rows.len() <= 2);
        assert!(text.pos.y + text.galley.size().y <= view.bottom() + 40.);
    };
    check(h, "Щелчок — выбор");
    desktop_key(h, Key::F6);
    check(h, "Tab или стрелки");
    desktop_key(h, Key::F6);
    check(h, "Щелчок — выбор");
    for (tool, first, second) in [
        ("Ось", "Укажите начало оси.", "Укажите конец оси."),
        ("Балка", "Укажите начало балки.", "Укажите конец балки."),
        ("Стена", "Укажите начало стены.", "Укажите следующую точку стены."),
    ] {
        press(h, tool);
        check(h, first);
        click_at(h, view.left_center() + vec2(120., 0.));
        check(h, second);
        if tool == "Стена" && view.width() < 600. {
            let reading = |prefix: &str| {
                h.output()
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(t) if t.galley.text().starts_with(prefix) => {
                            Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("Missing {prefix}: {:?}", painted_text(h)))
            };
            let length = reading("0 мм");
            let snap = reading("Конечная точка");
            let offset = reading("Смещение: 0 мм");
            assert!(view.contains_rect(length) && view.contains_rect(snap) && view.contains_rect(offset));
            assert!(length.bottom() < snap.top() && snap.bottom() < offset.top());
        }
        if tool == "Стена" {
            if let Some(dir) = out {
                h.render().unwrap().save(dir.join(format!("wall-{}.png", view.width()))).unwrap();
            }
        }
        key(h, Key::Escape);
        check(h, first);
        if h.query_by_label("Развернуть панель инструментов").is_some() {
            press(h, "Развернуть панель инструментов");
        }
    }
    press(h, "Колонна");
    check(h, "Укажите точку установки колонны.");
}

#[test]
fn focus_dark_status_tracks_plan_tools_without_clipping() {
    for (width, height) in [(602., 600.), (903., 900.), (1280., 800.)] {
        let mut h = app(BOX);
        h.state_mut().use_desktop_settings(None);
        h.state_mut().lang = crate::lang::Lang::Russian;
        h.set_size(vec2(width, height));
        h.run();
        check_dark_status(&mut h, None);
    }
}

#[test]
#[ignore]
fn focus_dark_status_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    for (width, height) in [(602., 600.), (903., 900.), (1280., 800.)] {
        let mut h = focus_render_plan(BOX);
        h.set_size(vec2(width, height));
        h.run();
        h.render().unwrap().save(out.join(format!("plan-{width}.png"))).unwrap();
        check_dark_status(&mut h, Some(&out));
    }
}

#[test]
fn focus_status_tracks_wall_steps_and_route_shortcuts_without_moving_the_plan() {
    let mut h = app("");
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 900.));
    h.run();
    let view = h.state().view_rect;
    press(&mut h, "Стена");
    assert!(h.get_by_label("Укажите начало стены.").rect().top() >= view.bottom());
    click(&mut h, P2(-3000., -3000.));
    assert!(h.query_by_label("Укажите следующую точку стены. Enter или Esc завершает цепочку. Shift удерживает прямой угол.").is_some());
    key(&mut h, Key::Escape);
    assert!(h.query_by_label("Укажите начало стены.").is_some());
    h.state_mut().set_tool(Tool::Run("wire", None));
    h.run();
    assert!(h.query_by_label("Укажите порт прибора или начало трассы").is_some());
    assert!(h.query_by_label("Tab · Точный ввод").is_none());
    h.state_mut().set_tool(Tool::Run("wire", Some(P2(0., 0.))));
    h.run();
    assert!(h.query_by_label("Tab · Точный ввод").is_some());
    press(&mut h, "Точный ввод · Tab");
    assert!(h.query_by_label("Enter · Применить    Esc · Отмена").is_some());
    key(&mut h, Key::Escape);
    assert!(h.query_by_label("Enter · Применить    Esc · Отмена").is_none());
    assert_eq!(h.state().view_rect, view);
}

#[test]
fn focus_wall_layer_picker_changes_only_the_next_wall() {
    use bimcraft_core::model::Location;
    let mut h = app("");
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    press(&mut h, "Wall");
    let before = h.state().session.model.clone();
    let rect = h.get_by_label("Wall layers").rect();
    assert!(h.query_by_label("Apply").is_none());
    assert!(h.get_by_label("Edit Type").rect().bottom() < h.get_by_label("Location Line:").rect().top());
    for (x, loc) in [(0.02, Location::ExteriorFinish), (0.5, Location::Centre), (0.98, Location::InteriorFinish)] {
        click_at(&mut h, rect.left_center() + vec2(rect.width() * x, 0.));
        assert_eq!(h.state().wall_location, loc);
        assert_eq!(h.state().session.model, before);
    }
    click(&mut h, P2(-3000., -3000.));
    click(&mut h, P2(1000., -3000.));
    let wall = ids(&h, "wall")[0];
    assert_eq!(field(&h, wall, "location"), json!("interior-finish"));
    assert_eq!(h.state().session.history().len(), 1);
}

#[test]
fn focus_wall_construction_methods_follow_the_active_tool() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    press(&mut h, "Wall");
    press(&mut h, "Rectangle");
    assert_eq!(h.state().shape(), crate::draw::Shape::Rectangle);
    assert!(matches!(h.state().tool, Tool::Wall(_)));
    press(&mut h, "Select");
    assert!(h.query_by_label("Rectangle").is_none());
}

#[test]
fn focus_room_numbers_change_only_on_the_plan_and_undo_once() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 900.));
    h.run();
    let before = h.state().session.model.clone();
    press(&mut h, "Подписи помещений");
    press(&mut h, "План этажа");
    assert!(h.state().options_rect.contains_rect(h.get_by_label("Только номер").rect()));
    press(&mut h, "Только номер");
    let labels = h.state().session.model.low_voltage_graphics.room_labels;
    assert_eq!(labels.plan, bimcraft_core::low_voltage::systems::RoomLabel::Number);
    assert_eq!(labels.sheet, before.low_voltage_graphics.room_labels.sheet);
    assert_eq!(labels.model_3d, before.low_voltage_graphics.room_labels.model_3d);
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_room_label_settings_apply_from_parameters() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    press(&mut h, "Room labels");
    press(&mut h, "Floor plan");
    let mode = h.get_by_label("Number and name").rect().center();
    assert!(h.state().options_rect.contains(mode));
    press(&mut h, "Number and name");
    assert_eq!(h.state().session.model.low_voltage_graphics.room_labels.plan, bimcraft_core::low_voltage::systems::RoomLabel::NumberName);
}

#[test]
fn focus_sheet_diagram_commands_expand_in_the_browser() {
    for size in [vec2(903., 900.), vec2(1280., 800.)] {
        let mut h = app(BOX);
        h.state_mut().use_desktop_settings(None);
        h.state_mut().lang = crate::lang::Lang::Russian;
        h.set_size(size);
        h.run();
        let before = h.state().session.model.clone();
        press(&mut h, "Листы");
        press(&mut h, "Схемы");
        let header = h.get_by_label("Схемы").rect();
        let action = h.get_by_label("Узлы оборудования").rect();
        assert!(action.top() >= header.bottom() && action.bottom() <= size.y);
        press(&mut h, "Узлы оборудования");
        assert!(h.state().electrical_nodes.is_some());
        press(&mut h, "Close window");
        assert!(h.state().electrical_nodes.is_none());
        assert_eq!(h.get_by_label("Узлы оборудования").rect(), action);
        assert_eq!(h.state().session.model, before);
    }
}

#[test]
fn focus_sheet_specification_shows_system_and_work_tab() {
    let mut h = app(r#"spec_structure {"groups":[{"name":"СОТ · Видеонаблюдение","systems":["sot"]}]}
wire {"points":[[0,0],[2500,0]],"system":"sot"}"#);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 900.));
    h.run();
    let before = h.state().session.model.clone();
    press(&mut h, "Листы");
    press(&mut h, "Спецификация и ВОР");
    h.get_by_label("СОТ · Видеонаблюдение");
    press(&mut h, "ВОР");
    assert!(h.state().focus_layout.bill_of_quantities);
    press(&mut h, "Close window");
    assert!(h.state().specification.is_none());
    assert_eq!(h.state().session.model, before);
}

#[test]
#[ignore = "renders the Russian Focus tool panels for visual acceptance"]
fn focus_tool_panels_visual_acceptance() {
    let output = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").expect("screenshot directory"));
    let mut session = Session::new();
    session.script(BOX).unwrap();
    session.execute("family", &json!({"name":"Camera","types":{"2700":{},"3200":{"Mounting Height":3200}}})).unwrap();
    let mut state = BimApp::new(session);
    state.use_desktop_settings(None);
    state.lang = crate::lang::Lang::Russian;
    let mut h = Harness::builder()
        .with_size([1280., 800.])
        .with_step_dt(0.25)
        .with_max_steps(32)
        .renderer(egui_kittest::wgpu::WgpuTestRenderer::new())
        .build_ui_state(|ui, state: &mut BimApp| state.show(ui), state);
    h.run();
    let save = |h: &mut Harness<BimApp>, name: &str| {
        h.render().unwrap().save(output.join(name)).unwrap();
    };
    assert!(crate::style::dark() && crate::style::canvas_dark());
    save(&mut h, "dark-default.png");
    h.state_mut().theme_wanted = Some(egui::ThemePreference::Light);
    h.run();
    press(&mut h, "Прибор");
    save(&mut h, "device-types.png");
    press(&mut h, "Камера");
    assert_eq!(h.state().tool, Tool::Component);
    save(&mut h, "device-parameters.png");
    press(&mut h, "Стена");
    press(&mut h, "Прямоугольник");
    assert_eq!(h.state().shape(), crate::draw::Shape::Rectangle);
    save(&mut h, "wall-parameters.png");
    press(&mut h, "Выбор");
    press(&mut h, "Подписи помещений");
    press(&mut h, "План этажа");
    save(&mut h, "room-labels.png");
    press(&mut h, "Листы");
    press(&mut h, "Схемы");
    let action = h.get_by_label("Узлы оборудования").rect();
    assert!(action.height() <= h.get_by_label("Схемы").rect().height() * 2., "diagram action wraps to more than two lines");
    save(&mut h, "sheet-diagrams.png");
    press(&mut h, "Листы");
    h.state_mut().theme_wanted = Some(egui::ThemePreference::Dark);
    h.state_mut().focus_room_labels = false;
    h.run();
    press(&mut h, "Прибор");
    save(&mut h, "dark-devices.png");
    press(&mut h, "Камера");
    assert!(!painted_text(&h).iter().any(|s| s == "Level 1"));
    save(&mut h, "dark-camera.png");
    let level = h.state().plan_level().unwrap();
    h.state_mut().place_component(level, P2(1500., 1500.), false);
    let camera = ids(&h, "component")[0];
    h.state_mut().set_tool(Tool::Modify);
    h.state_mut().selection = vec![camera];
    h.run();
    type_into(&mut h, "Высота от этажа", "2,8 м");
    type_into(&mut h, "Поворот (°)", "37,5°");
    save(&mut h, "dark-camera-edit.png");
    press(&mut h, "Применить");
    h.run();
    assert!(matches!(h.state().session.model.elements.get(camera), Some(Element::Component(c)) if c.angle == 37.5 && c.offset == 100.));
    save(&mut h, "committed.png");
    h.get_by_role_and_label(Role::ComboBox, "Выбор типа").click();
    h.run();
    h.get_by_label("Камера: 3200").click();
    h.run();
    save(&mut h, "camera-type-change.png");
    key(&mut h, Key::Escape);
    press(&mut h, "Паспорт типа");
    save(&mut h, "camera-passport.png");
    press(&mut h, "Корпус и УГО");
    save(&mut h, "camera-symbol.png");
    key(&mut h, Key::Escape);
    let wall = ids(&h, "wall")[0];
    h.state_mut().selection = vec![wall];
    h.run();
    save(&mut h, "wall-selected.png");
    press(&mut h, "Дверь");
    h.hover_at(h.state().screen(P2(3000., 60.)));
    h.run();
    save(&mut h, "door-preview.png");
    key(&mut h, Key::Escape);
    h.set_size(vec2(903., 900.));
    h.run();
    press(&mut h, "Стена");
    press(&mut h, "Прямоугольник");
    save(&mut h, "dark-wall-compact.png");
    let strip = h.get_by_label("Слои стены").rect();
    click_at(&mut h, strip.right_center() - vec2(3., 0.));
    let location = h.get_by_role_and_label(Role::ComboBox, "Линия привязки:").rect();
    let options = h.state().options_rect;
    assert!(location.width() >= options.width() - 18. && options.contains_rect(location), "{location:?} / {options:?}");
    assert!(options.contains_rect(h.get_by_role_and_label(Role::ComboBox, "Высота:").rect()));
    save(&mut h, "wall-inside.png");
    click(&mut h, P2(1800., 1200.));
    h.hover_at(egui::pos2(445., 355.));
    h.run();
    assert!(h.query_by_label("Укажите противоположный угол. Esc отменяет ввод.").is_some());
    save(&mut h, "wall-next.png");
    key(&mut h, Key::Escape);

    press(&mut h, "Прибор");
    press(&mut h, "Камера");
    let group = camera_group(&mut h, level);
    save(&mut h, "group-start.png");
    for field in [h.get_by_label_contains("2700 мм … 2900 мм").rect(), h.get_by_role_and_label(Role::TextInput, "ΔZ").rect()] {
        assert!(h.state().options_rect.contains_rect(field), "{field:?} in {:?}", h.state().options_rect);
    }
    type_into(&mut h, "ΔZ", "0,1 м");
    assert!(h.query_by_label("Доступно для правки 2 · Закреплено 1").is_some());
    save(&mut h, "group-preview.png");
    key(&mut h, Key::Escape);
    assert_eq!(h.state().selection, group);
    h.set_size(vec2(1280., 800.));
    h.run();
    let floor = h.state().sheet;
    for (number, name) in [("01", "Общие данные"), ("02", "План первого этажа"), ("03", "План второго этажа")]
    {
        let sheet = h.state_mut().run("sheet", json!({"name":name,"number":number})).unwrap()["id"].as_u64().unwrap();
        h.state_mut().open_sheet(Sheet::Paper(sheet));
    }
    h.state_mut().open_sheet(floor);
    h.run();
    press(&mut h, "Виды");
    save(&mut h, "open-views.png");
    key(&mut h, Key::Escape);
    h.state_mut().session.execute("parameter", &json!({"name":"Mark","kind":"text","categories":["component"]})).unwrap();
    h.state_mut().run("modify", json!({"id":camera,"params":{"Mark":"К-07"}})).unwrap();
    h.state_mut().selection = vec![camera];
    h.run();
    press(&mut h, "Показать в 3D");
    save(&mut h, "marked-3d.png");
    press(&mut h, "Вернуться на план");
    save(&mut h, "marked-plan.png");
    let id = h.state_mut().run("floor", json!({})).unwrap()["id"].as_u64().unwrap();
    h.state_mut().selection = vec![id];
    h.run();
    press(&mut h, "Редактировать контур");
    save(&mut h, "floor-grips.png");
    click(&mut h, P2(4000., 6000.));
    key(&mut h, Key::Delete);
    press(&mut h, "Применить");
    save(&mut h, "floor-gap.png");
    press(&mut h, "Отмена");
    let level = h.state().plan_level().unwrap();
    let wall = ids(&h, "wall")[0];
    h.state_mut().run("schedule", json!({"name":"Стены по типу","category":"walls","fields":["Type",{"name":"Count","total":true}],"sort":["Type"],"grouped":true})).unwrap();
    let schedule = ids(&h, "schedule")[0];
    h.state_mut().run("graphics", json!({"view":level,"hide_elements":[wall]})).unwrap();
    h.state_mut().open_sheet(Sheet::Table(schedule));
    h.run();
    save(&mut h, "schedule.png");
    press(&mut h, "На плане");
    save(&mut h, "row-plan.png");
    h.set_size(vec2(903., 900.));
    h.state_mut().run("cable_carrier", json!({"points":[[1000,3000],[5000,3000]],"offset":2400,"type":"Tray 200 x 50"})).unwrap();
    h.state_mut().selection = ids(&h, "cablecarrier");
    h.run();
    press(&mut h, "Комплектующие КНС");
    save(&mut h, "support-pitch.png");
    h.state_mut().run("wire", json!({"points":[[1000,1000],[3500,1000]],"offset":1000})).unwrap();
    h.state_mut().selection = ids(&h, "wire");
    h.run();
    press(&mut h, "Правка под 90°");
    drag(&mut h, P2(2250., 1000.), P2(2250., 1600.));
    save(&mut h, "cable-turn.png");
    let mut sample = Session::new();
    sample.script(SAMPLE).unwrap();
    sample.execute("fire_standard", &json!({"set":"ru_sp484_2020_a1_sp486_2020_a1"})).unwrap();
    let level = sample.model.levels()[0].0;
    let plan = bimcraft_core::render::plan(&sample.model, level, 1440, 1000);
    std::fs::write(output.join("sample-plan-spds.png"), bimcraft_core::render::png(&plan).unwrap()).unwrap();
}

#[test]
fn focus_tool_parameter_labels_in_russian() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().lang = crate::lang::Lang::Russian;
    for (tool, labels) in [
        (Tool::Wall(vec![]), &["Высота:", "Линия привязки:", "Построение стены", "Толщина", "Снаружи", "Внутри"][..]),
        (Tool::Run("beam", None), &["Привязка:"][..]),
        (Tool::Stair(vec![]), &["Ширина:", "Ограждения"][..]),
        (Tool::Tag, &["Метка:", "Выноска"][..]),
        (Tool::Dimension(crate::DimMode::Aligned, vec![]), &["Размещение:", "Параллельный"][..]),
    ] {
        h.state_mut().set_tool(tool);
        h.run();
        for label in labels {
            assert!(h.query_all_by_label(label).next().is_some(), "{label}");
        }
    }
}

#[test]
fn focus_selection_keeps_construction_tools_in_place() {
    let mut h = app(r#"grid {"start":[0,-4000],"end":[0,4000]}"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    let grid = h.get_by_label("Wall").rect();
    let axes = ids(&h, "grid");
    h.state_mut().selection = axes;
    h.run();
    assert_eq!(grid, h.get_by_label("Wall").rect());
    assert!(h.state().options_rect.contains(h.get_by_label("Move at angle").rect().center()));
    h.state_mut().selection.clear();
    h.run();
    assert!(h.query_by_label("Move at angle").is_none());
}

#[test]
fn focus_3d_turns_with_the_right_button_and_preserves_middle_pan() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    press(&mut h, "Switch to 3D");
    let at = h.state().view_rect.center();
    let start = h.state().orbit.camera.unwrap();
    drag_screen(&mut h, at, at + vec2(60.0, 20.0), PointerButton::Secondary);
    let turned = h.state().orbit.camera.unwrap();
    assert_ne!(start.azimuth, turned.azimuth);
    drag_screen(&mut h, at, at + vec2(60.0, 20.0), PointerButton::Middle);
    let moved = h.state().orbit.camera.unwrap();
    assert_eq!(turned.azimuth, moved.azimuth);
    assert_ne!(turned.target, moved.target);
    assert!(h.state().selection.is_empty());
}

#[test]
fn focus_3d_can_hide_the_lattice_and_axes_independently() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    press(&mut h, "Switch to 3D");
    press(&mut h, "Background Grids");
    assert!(!h.state().graphics_shown().background_grid.visible);
    press(&mut h, "Grids");
    assert!(h.state().graphics_shown().hides("grid"));
    press(&mut h, "Background Grids");
    assert!(h.state().graphics_shown().background_grid.visible);
    assert!(h.state().graphics_shown().hides("grid"));
    press(&mut h, "Grids");
    assert!(!h.state().graphics_shown().hides("grid"));
}

#[test]
fn focus_network_review_lists_unfinished_routes_without_creating_lines() {
    let mut h = app(r#"wire {"points":[[0,0],[1200,0]],"system":"sps"}"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    let before = h.state().session.model.clone();
    press(&mut h, "Cable network");
    assert!(h.query_by_label("Open end").is_some());
    assert!(std::sync::Arc::ptr_eq(&before, &h.state().session.model));
}

#[test]
fn focus_custom_passport_replaces_starter_ports() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    press(&mut h, "Device");
    press(&mut h, "Smoke Detector");
    let (family, ty) = h.state().placing().unwrap();
    press(&mut h, "Type passport");
    press(&mut h, "Housing and symbol");
    press(&mut h, "Use envelope");
    press(&mut h, "Save passport");
    assert_eq!(h.state().session.model.families[&family].device_passports[&ty].body.len(), 1);
    assert_eq!(h.state().session.model.families[&family].device_passports[&ty].ports.len(), 1);
    h.state_mut().run("family",json!({"name":family,"device_passports":{(ty):{"systems":["ots"],"ports":[{"name":"Custom","system":"ots","purpose":"data"}]}}})).unwrap();
    click(&mut h, P2(1200.0, 2000.0));
    let m = &h.state().session.model;
    let ports: Vec<_> = m
        .elements
        .with_guids()
        .filter_map(|(_, _, e)| match e {
            Element::ElectricalTerminal(p) => Some(p.name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(ports, ["Custom"]);
    let device = m.guid(ids(&h, "component")[0]);
    assert_eq!(h.state().wire_port_connection(device, 0.)["dynamic"], true);
}

#[test]
fn focus_library_searches_bound_products_and_transfers_passports() {
    let temp = tempfile::tempdir().unwrap();
    let workbook = temp.path().join("equipment.ods");
    let path = temp.path().join("Unit.bimf");
    let mut h = app(
        r#"family {"name":"Unit","category":"equipment","types":{"A":{},"B":{}},"device_passports":{"A":{"manufacturer":"Тест","article":"XZ-713","ports":[{"name":"Loop","system":"sps","purpose":"als"}]}}}"#,
    );
    let project = temp.path().join("first.bimc");
    h.state_mut().use_settings(temp.path().join("settings.json"));
    h.state_mut().run("catalogue_link", json!({"path":workbook})).unwrap();
    assert!(h.state_mut().save_to(&project));
    h.run();
    let mut rows = bimcraft_core::ods::read(&std::fs::read(&workbook).unwrap()).unwrap();
    rows.iter_mut().find(|r| r[2] == "Unit: A").unwrap()[9] = "XZ-713-new".into();
    std::fs::write(&workbook, bimcraft_core::ods::write(&rows).unwrap()).unwrap();
    h.state_mut().run("catalogue_sync", json!({"read_only":true})).unwrap();
    assert_eq!(h.state().session.model.families["Unit"].device_passports["A"].article, "XZ-713");
    assert!(h.state_mut().open_path(&project));
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    press(&mut h, "Device");
    press(&mut h, "Project families");
    type_role(&mut h, Role::TextInput, "Find device", "тест xz-713-new");
    press(&mut h, "Export family");
    crate::dialog::BEGUN.with(|b| b.borrow_mut().pop()).unwrap().send(Some(vec![path.clone()])).unwrap();
    h.run();
    assert_eq!(h.state().session.catalogue_path(), Some(workbook.as_path()));
    let mut other = app("");
    let second = temp.path().join("second.ods");
    other.state_mut().run("catalogue_link", json!({"path":second})).unwrap();
    other.state_mut().interface = crate::settings::Interface::Engineer;
    other.run();
    press(&mut other, "Device");
    press(&mut other, "Project families");
    press(&mut other, "Load Family");
    crate::dialog::BEGUN.with(|b| b.borrow_mut().pop()).unwrap().send(Some(vec![path])).unwrap();
    other.run();
    assert_eq!(other.state().session.model.families["Unit"].device_passports["A"].ports[0].name, "Loop");
    assert_eq!(other.state().session.model.families["Unit"].device_passports["A"].article, "XZ-713-new");
    assert_eq!(other.state().session.catalogue_path(), Some(second.as_path()));
    press(&mut h, "Device");
    press(&mut h, "Project families");
    type_role(&mut h, Role::TextInput, "Find device", "XZ-713");
    press(&mut h, "Place device");
    assert_eq!(h.state().placing(), Some(("Unit".into(), "A".into())));
}

#[test]
fn focus_plan_prompts_at_the_panel_and_preserves_the_bend_on_escape() {
    let mut h = app(BOX);
    let level = h.state().plan_level().unwrap();
    h.state_mut().run("modify", json!({"id":level,"view_range":{"top":4000,"cut":3500,"bottom":0,"depth":0}})).unwrap();
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    let panel = P2(4400., 2000.);
    let detector = P2(1300., 2000.);
    for (label, point) in [("Fire Alarm Panel", panel), ("Smoke Detector", detector)] {
        press(&mut h, "Device");
        press(&mut h, label);
        click(&mut h, point);
    }
    let devices = ids(&h, "component");
    let desk =
        h.state_mut().run("component", json!({"family":"Desk","type":"1200 x 600","at":[1300,2000]})).unwrap()["id"].as_u64().unwrap();
    let mut overlap = vec![desk, devices[1]];
    crate::engineer::pick::prefer_devices(&h.state().session.model, &mut overlap);
    assert_eq!(overlap, [devices[1], desk]);
    press(&mut h, "Wire");
    click(&mut h, panel);
    assert!(h.query_by_label("Select terminal").is_some());
    assert!(h.query_by_label("L/N   ·   power").is_some());
    key(&mut h, Key::Escape);
    assert_eq!(h.state().tool, Tool::Run("wire", None));
    click(&mut h, detector);
    assert!(h.state().wire_start_connection.is_some());
    let bend = P2(2600., 3100.);
    click(&mut h, bend);
    let started = h.state().tool.clone();
    assert!(!ids(&h, "wire").is_empty());
    click(&mut h, panel);
    assert!(h.query_by_label("АЛС 1   ·   sps").is_some());
    assert!(h.get_by_label("L/N   ·   power").accesskit_node().is_disabled());
    key(&mut h, Key::Escape);
    assert_eq!(h.state().tool, started);
    click(&mut h, panel);
    press(&mut h, "АЛС 2   ·   sps");
    let m = &h.state().session.model;
    assert!(m.elements.values().any(|e|matches!(e,Element::Wire(w) if w.system=="sps" && w.connections.iter().any(|c|matches!(c.terminal.and_then(|g|m.elements.get(g)),Some(Element::ElectricalTerminal(p)) if p.name=="АЛС 2")))), "{}",h.state().status.text);
    m.check().unwrap();
}

#[test]
fn focus_navigator_opens_sheets_without_selection_and_keeps_the_active_tool() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    press(&mut h, "Sheets");
    assert!(h.query_by_label("Symbol plan").is_some());
    press(&mut h, "Navigator");
    assert_eq!(h.state().browser_tab, crate::browser::Tab::All);
    press(&mut h, "Navigator");
    press(&mut h, "Device");
    press(&mut h, "Camera");
    assert!(h.query_by_label("Type passport").is_some());
    assert!(h.query_by_label("Edit Type").is_none());
    assert_eq!(h.state().tool, Tool::Component);
}

#[test]
fn focus_navigator_keeps_diagrams_in_place_when_switching_views() {
    let mut h = app(&format!(
        r#"{BOX}
sheet {{"name":"Fire alarm plan","number":"A101"}}"#
    ));
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    let floor = h.state().sheet;
    let paper = Sheet::Paper(ids(&h, "sheet")[0]);
    press(&mut h, "Sheets");
    let diagrams = h.get_by_label("Diagrams").rect();
    for view in [paper, floor] {
        h.state_mut().open_sheet(view);
        h.run();
        assert_eq!(h.get_by_label("Diagrams").rect(), diagrams);
    }
    press(&mut h, "Navigator");
    assert!(h.query_by_label("Minimap").is_some());
}

#[test]
fn focus_plan_moves_segment_bends_and_cancels_without_changing_model() {
    let mut h = app(&format!("{BOX}\nwire {{\"points\":[[1000,1000],[4000,1000],[4000,3000]],\"offset\":1000}}"));
    h.state_mut().interface = crate::settings::Interface::Engineer;
    let wires = ids(&h, "wire");
    h.state_mut().selection = vec![wires[0]];
    h.run();
    drag(&mut h, P2(2500., 1000.), P2(2500., 1600.));
    let m = &h.state().session.model;
    let joint = m.run_of(wires[0]).unwrap().end;
    assert!((joint.1 - 1600.).abs() < 20.);
    assert_eq!(joint, m.run_of(wires[1]).unwrap().start);
    let before = m.clone();
    press(&mut h, "Add bend");
    key(&mut h, Key::Escape);
    assert_eq!(h.state().tool, Tool::Modify);
    assert_eq!(h.state().session.model, before);
    press(&mut h, "Add bend");
    click(&mut h, P2(2500., 2300.));
    assert_eq!(ids(&h, "wire").len(), 3);
    assert_eq!(h.state().tool, Tool::Modify);
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_plan_drag_end_requires_port_confirmation_and_reconnects_in_one_step() {
    let mut h = app(&format!(
        r#"{BOX}
family {{"name":"Smoke Detector","symbols":[{{"line":[[-180,0],[180,0]]}},{{"line":[[0,-180],[0,180]]}}]}}
@panel = component {{"family":"Fire Alarm Panel","at":[4200,2000],"offset":1000}}
@first = component {{"family":"Smoke Detector","at":[1300,2000],"offset":1000}}
@second = component {{"family":"Smoke Detector","at":[2200,3500],"offset":1000}}
@out = electrical_terminal {{"device":"@panel","name":"OUT","system":"sps"}}
@input = electrical_terminal {{"device":"@first","name":"IN","system":"sps"}}
electrical_terminal {{"device":"@second","name":"TARGET","system":"sps"}}
wire {{"points":[[4200,2000],[1300,2000]],"offset":1000,"start_connection":{{"device":"@panel","terminal":"@out","point":[4200,2000,1000]}},"end_connection":{{"device":"@first","terminal":"@input","point":[1300,2000,1000]}}}}"#
    ));
    let level = h.state().plan_level().unwrap();
    h.state_mut().run("modify", json!({"id":level,"view_range":{"top":4000,"cut":3500,"bottom":0,"depth":0}})).unwrap();
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    let before = h.state().session.model.clone();
    let wire = ids(&h, "wire").into_iter().find(|&id| before.run_of(id).unwrap().feeder.is_none()).unwrap();
    let end = before.run_of(wire).unwrap().end;
    let target = before.guid(ids(&h, "component")[2]);
    let Some(Element::Component(detector)) = before.elements.get(target) else { panic!() };
    let next = detector.at;
    h.state_mut().selection = vec![wire];
    h.run();
    drag(&mut h, end, next);
    assert!(
        h.state().port_pick.is_some(),
        "drag {end:?} -> {next:?}, ended at {:?}, {}",
        h.state().session.model.run_of(wire).unwrap().end,
        h.state().status.text
    );
    key(&mut h, Key::Escape);
    assert_eq!(h.state().session.model, before);
    drag(&mut h, end, next);
    press(&mut h, "TARGET   ·   sps");
    let m = &h.state().session.model;
    assert!(m.run_of(wire).unwrap().connections.iter().any(|c| c.device == target && c.end == 1), "{}", h.state().status.text);
    assert!(m.run_of(wire).unwrap().end.dist(next) < 1.);
    m.check().unwrap();
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_orthogonal_group_drag_is_previewed_cancelled_and_applied_once() {
    let mut h = app(&format!("{BOX}\nwire {{\"points\":[[1000,1000],[3500,1000],[3500,3000]],\"offset\":1000}}"));
    h.state_mut().interface = crate::settings::Interface::Engineer;
    let wires = ids(&h, "wire");
    h.state_mut().selection = wires.clone();
    h.run();
    let before = h.state().session.model.clone();
    for apply in [false, true] {
        press(&mut h, "Edit at 90°");
        drag(&mut h, P2(2250., 1000.), P2(2550., 1500.));
        assert_eq!(h.state().session.model, before);
        if apply {
            press(&mut h, "Apply route edit");
        } else {
            key(&mut h, Key::Escape);
            assert_eq!(h.state().session.model, before);
        }
    }
    let m = &h.state().session.model;
    let a = m.run_of(wires[0]).unwrap();
    let b = m.run_of(wires[1]).unwrap();
    assert!((a.start.1 - 1500.).abs() < 20.);
    assert!((b.start.0 - 3800.).abs() < 20.);
    assert_eq!(a.end, b.start);
    assert_eq!(a.start.1, a.end.1);
    assert_eq!(b.start.0, b.end.0);
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_carrier_edit_moves_contents_in_one_step() {
    let mut h = app(&format!("{BOX}\ncable_carrier {{\"points\":[[1000,1000],[3500,1000]],\"offset\":1000,\"type\":\"Tray 100 x 50\"}}"));
    h.state_mut().interface = crate::settings::Interface::Engineer;
    let host = ids(&h, "cablecarrier")[0];
    h.state_mut().run("wire", json!({"in_carrier":host,"system":"sps"})).unwrap();
    let wire = ids(&h, "wire")[0];
    h.state_mut().selection = vec![host];
    h.run();
    let before = h.state().session.model.clone();
    press(&mut h, "Edit carrier with cables");
    drag(&mut h, P2(2250., 1000.), P2(2550., 1500.));
    assert_eq!(h.state().session.model, before);
    press(&mut h, "Apply route edit");
    let m = &h.state().session.model;
    let w = m.run_of(wire).unwrap();
    assert!((w.start.1 - 1500.).abs() < 20.);
    assert_eq!(w.start, m.run_of(host).unwrap().start);
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_carrier_hardware_opens_on_plan_and_in_3d() {
    let mut h = app("cable_carrier {\"points\":[[0,0],[4000,0],[4000,2500]],\"offset\":2400,\"type\":\"Tray 200 x 50\"}");
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 900.));
    let host = ids(&h, "cablecarrier")[0];
    h.state_mut().selection = vec![host];
    h.run();
    press(&mut h, "Комплектующие КНС");
    h.get_by_label(&format!("Только участок №{host}"));
    let pitch = h.get_by_label("Шаг опор (мм)").rect();
    assert!(h.state().options_rect.contains_rect(pitch), "{pitch:?} {:?}", h.state().options_rect);
    press(&mut h, "Перейти в 3D");
    assert_eq!(h.state().sheet, Sheet::View3D);
    h.state_mut().selection = vec![host];
    h.run();
    h.get_by_label("Комплектующие КНС");
}

#[test]
fn focus_carrier_clash_review_is_read_only() {
    let mut h = app("cable_carrier {\"points\":[[0,0],[4000,0]],\"offset\":1800,\"type\":\"Tray 100 x 50\"}");
    h.state_mut().interface = crate::settings::Interface::Engineer;
    let host = ids(&h, "cablecarrier")[0];
    h.state_mut().selection = vec![host];
    h.run();
    let before = h.state().session.model.clone();
    press(&mut h, "Check carrier clashes");
    h.get_by_label("No structural clashes found");
    assert_eq!(before, h.state().session.model);
}

#[test]
fn focus_carrier_bypass_previews_before_commit() {
    let mut h = app(
        "cable_carrier {\"points\":[[0,0],[6000,0]],\"offset\":1800,\"type\":\"Tray 100 x 50\"}\ncolumn {\"at\":[3000,0],\"type\":\"Round 300\"}",
    );
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 900.));
    let host = ids(&h, "cablecarrier")[0];
    h.state_mut().run("wire", json!({"in_carrier":host,"system":"sps"})).unwrap();
    let wire = ids(&h, "wire")[0];
    h.state_mut().selection = vec![host];
    h.run();
    let before = h.state().session.model.clone();
    press(&mut h, "Проверить коллизии КНС");
    press(&mut h, "Предпросмотр обхода");
    h.run();
    assert_eq!(before, h.state().session.model);
    h.get_by_label_contains("Δ +");
    h.get_by_label("Кабели · 1");
    let row = h.get_by_label_contains(&format!("Кабель #{wire} ·")).rect();
    assert!(h.state().options_rect.contains_rect(row));
    press(&mut h, "Применить правку");
    assert!(ids(&h, "cablecarrier").len() >= 3);
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(before, h.state().session.model);
}

#[test]
fn focus_vertical_preview_and_catalogue_are_read_only_until_apply() {
    let mut h = app(
        "cable_carrier {\"points\":[[0,0],[6000,0]],\"offset\":1800,\"type\":\"Tray 100 x 50\"}\nwall {\"points\":[[3000,-1500],[3000,1500]],\"height\":2000}",
    );
    h.state_mut().interface = crate::settings::Interface::Engineer;
    let host = ids(&h, "cablecarrier")[0];
    h.state_mut().selection = vec![host];
    h.run();
    let before = h.state().session.model.clone();
    press(&mut h, "Support loads");
    h.get_by_label("Support catalogue");
    press(&mut h, "Support loads");
    press(&mut h, "Check carrier clashes");
    press(&mut h, "Vertical bypass");
    h.run();
    assert_eq!(before, h.state().session.model);
    press(&mut h, "Apply vertical bypass");
    assert_eq!(ids(&h, "cablecarrier").len(), 5);
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(before, h.state().session.model);
}

#[test]
fn focus_passage_changes_only_opening_album() {
    let mut h = app(r#"cable_carrier {"points":[[0,0],[6000,0]],"offset":1800,"type":"Tray 100 x 50"}
wall {"points":[[3000,-1500],[3000,1500]],"height":3000}"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    let carrier = ids(&h, "cablecarrier")[0];
    h.state_mut().selection = vec![carrier];
    h.run();
    press(&mut h, "Create penetration");
    h.run();
    assert_eq!(h.state().session.model.passages[0].album, "АР");
    press(&mut h, "КР");
    let row = &h.state().session.model.passages[0];
    assert_eq!(row.album, "КР");
    assert_eq!(row.installer, "ИОС5");
}

#[test]
fn focus_auto_passage_previews_until_creation() {
    let mut h = app(r#"cable_carrier {"points":[[0,0],[6000,0]],"offset":1800,"type":"Tray 100 x 50"}
wire {"in_carrier":100002,"system":"sps"}
wall {"points":[[3000,-1500],[3000,1500]],"height":3000}"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    let carrier = ids(&h, "cablecarrier")[0];
    h.state_mut().selection = vec![carrier];
    h.run();
    press(&mut h, "Auto-select penetration");
    assert!(h.state().session.model.passages.is_empty());
    press(&mut h, "Create penetration");
    assert!(h.state().session.model.passages[0].product.is_some());
}

#[test]
fn focus_spec_structure_is_available_from_sheets_and_edits_are_explicit() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    press(&mut h, "Sheets");
    press(&mut h, "Specification structure");
    press(&mut h, "Add group");
    assert!(h.state().session.model.spec_groups.is_empty());
    press(&mut h, "Restore defaults");
    assert!(h.query_by_label("Apply structure").is_some());
}

#[test]
fn focus_assembly_catalogue_opens_from_sheets() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    press(&mut h, "Sheets");
    press(&mut h, "Installation assemblies");
    assert!(h.query_by_label("Add part").is_some());
}

#[test]
fn focus_3d_ports_filter_cancel_connect_and_route_power() {
    let mut h = app(BOX);
    let level = h.state().plan_level().unwrap();
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    for (label, at) in [("Fire Alarm Panel", P2(4400., 2000.)), ("Smoke Detector", P2(1300., 2000.))] {
        press(&mut h, "Device");
        press(&mut h, label);
        click(&mut h, at);
    }
    let dev = ids(&h, "component");
    key(&mut h, Key::Escape);
    h.state_mut().open_sheet(Sheet::View3D);
    h.state_mut().set_tool(Tool::Run("wire", None));
    h.run();
    let at = egui::pos2(260., 200.);
    let before = h.state().session.model.clone();
    assert!(h.state_mut().focus_wire_pick(level, Some(dev[0]), at));
    h.run();
    assert!(h.query_by_label("L/N   ·   power").is_some());
    key(&mut h, Key::Escape);
    assert_eq!(h.state().session.model, before);
    assert!(h.state_mut().focus_wire_pick(level, Some(dev[0]), at));
    h.run();
    press(&mut h, "L/N   ·   power");
    assert!(h.state_mut().focus_wire_pick(level, Some(dev[1]), at));
    assert!(h.state().status.error);
    assert!(ids(&h, "wire").is_empty());
    h.state_mut().place_run(level, P2(5000., 2000.));
    assert!(h.state().session.model.elements.values().any(|e| matches!(e,Element::Wire(w) if w.system=="power")));
    h.state_mut().set_tool(Tool::Run("wire", None));
    h.run();
    press(&mut h, "Free 3D");
    assert!(h.state_mut().focus_wire_pick(level, Some(dev[1]), at));
    let start = h.state().free_run_start.clone();
    assert!(start.is_some());
    assert!(h.state_mut().focus_wire_pick(level, Some(dev[0]), at));
    h.run();
    assert!(h.get_by_label("L/N   ·   power").accesskit_node().is_disabled());
    key(&mut h, Key::Escape);
    assert_eq!(h.state().free_run_start.as_ref().map(|s| s.0), start.map(|s| s.0));
    assert!(h.state_mut().focus_wire_pick(level, Some(dev[0]), at));
    h.run();
    press(&mut h, "АЛС 2   ·   sps");
    h.run();
    press(&mut h, "Place cable");
    assert!(
        h.state().session.model.elements.values().any(|e| matches!(e,Element::Wire(w) if w.system=="sps" && w.connections.len()==2)),
        "{}",
        h.state().status.text
    );
    assert!(h.state().free_run_start.is_none());
    h.state().session.model.check().unwrap();
}

#[test]
fn focus_3d_continue_carrier_keeps_axis_and_resets_the_draft_only() {
    let mut h =
        app(r#"cable_carrier {"points":[[0,0],[3600,0]],"type":"Tray 100 x 50","offset":2450,"end_offset":2700,"justify":"centre"}"#);
    let id = ids(&h, "cablecarrier")[0];
    let before = h.state().session.model.clone();
    let level = h.state().plan_level().unwrap();
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().open_sheet(Sheet::View3D);
    h.state_mut().selection = vec![id];
    h.run();
    press(&mut h, "Continue from end");
    assert_eq!(h.state().tool, Tool::Run("cablecarrier", Some(P2(3600., 0.))));
    assert_eq!(before.units.parse(&h.state().beam_offset), Some(2700.));
    assert_eq!(h.state().types["cablecarrier"], "Tray 100 x 50");
    h.state_mut().place_run(level, P2(3600., 1200.));
    let m = &h.state().session.model;
    let made = m.run_of(ids(&h, "cablecarrier")[1]).unwrap();
    assert_eq!(made.offset, 2700.);
    assert_eq!(made.type_name, "Tray 100 x 50");
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, before);
    h.state_mut().set_tool(Tool::Run("cablecarrier", None));
    h.run();
    press(&mut h, "Free 3D");
    h.state_mut().free_run_start = Some(([1., 2., 3.], None));
    press(&mut h, "XZ");
    assert!(h.state().free_run_start.is_none());
    assert_eq!(h.state().work_axis, 1);
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_spatial_handles_move_loaded_tray_preview_and_undo() {
    use crate::engineer::grips3d::*;
    use bimcraft_core::handles::Handle;
    let mut h = app(r#"cable_carrier {"points":[[0,0],[6000,0]],"offset":1800,"type":"Tray 100 x 50"}
wire {"in_carrier":100002,"system":"sps"}
wall {"points":[[3000,500],[3000,2500]],"height":3000}"#);
    let id = ids(&h, "cablecarrier")[0];
    let wire = ids(&h, "wire")[0];
    let before = h.state().session.model.clone();
    assert!(grips(&before, wire).is_empty());
    let mid = grips(&before, id).into_iter().find(|v| v.0 == Handle::Place).unwrap().1;
    let op = edit(&before, id, Handle::Place, mid, P2(3000., 1200.), mid[2]).unwrap();
    let draft = review(&before, id, &op).unwrap();
    assert!(!draft.openings.is_empty());
    assert!(draft.lines.len() >= 2);
    assert_eq!(h.state().session.model, before);
    h.state_mut().run(op.0, op.1).unwrap();
    assert_eq!(h.state().session.model.run_of(wire).unwrap().start.1, 1200.);
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, before);
    let up = edit(&before, id, Handle::Top, mid, P2(3000., 0.), mid[2] + 300.).unwrap();
    h.state_mut().run(up.0, up.1).unwrap();
    let m = &h.state().session.model;
    for k in [id, wire] {
        assert_eq!(m.run_of(k).unwrap().offset - before.run_of(k).unwrap().offset, 300.);
    }
    m.check().unwrap();
}

#[test]
fn focus_spatial_cable_end_snaps_to_tray_and_checks_wall() {
    use crate::engineer::grips3d::*;
    use bimcraft_core::handles::Handle;
    let h = app(r#"wire {"points":[[0,0],[1000,0]],"offset":1800}
cable_carrier {"points":[[3500,-1000],[3500,1000]],"offset":1800,"type":"Tray 100 x 50","justify":"centre"}
wall {"points":[[2000,-500],[2000,500]],"height":3000}"#);
    let m = &h.state().session.model;
    let id = ids(&h, "wire")[0];
    let tray = ids(&h, "cablecarrier")[0];
    let tip = grips(m, id).into_iter().find(|v| v.0 == Handle::End).unwrap().1;
    let target = axis(m, tray, [3540., 0., 1810.]).unwrap();
    assert_eq!(target, [3500., 0., 1800.]);
    let op = edit(m, id, Handle::End, tip, P2(target[0], target[1]), target[2]).unwrap();
    let draft = review(m, id, &op).unwrap();
    assert_eq!(draft.openings.len(), 1);
    assert_eq!(m.run_of(id).unwrap().end, P2(1000., 0.));
}

#[test]
fn focus_spatial_face_snap_accounts_for_section_size() {
    use crate::engineer::grips3d::*;
    use bimcraft_core::{handles::Handle, view3d::SurfaceHit};
    let h = app(r#"cable_carrier {"points":[[0,0],[4000,0]],"offset":1800,"type":"Tray 100 x 50","justify":"centre"}
wall {"points":[[0,900],[4000,900]]}
floor {"boundary":[[0,0],[5000,0],[5000,3000],[0,3000]]}"#);
    let m = &h.state().session.model;
    let id = ids(&h, "cablecarrier")[0];
    let mid = [2000., 0., 1800.];
    let wall = SurfaceHit { host: ids(&h, "wall")[0], face: "interior", point: [1400., 800., 1000.], normal: [0., -1., 0.], distance: 1. };
    let slab = SurfaceHit { host: ids(&h, "floor")[0], face: "top", point: [1200., 800., 0.], normal: [0., 0., 1.], distance: 1. };
    assert_eq!(snap(m, id, Handle::Place, mid, &wall).unwrap().0, P2(2000., 750.));
    assert_eq!(snap(m, id, Handle::Top, mid, &slab).unwrap().1, 25.);
    assert!(snap(m, id, Handle::Top, mid, &wall).is_none());
}

#[test]
fn focus_exact_height_moves_group_without_flattening_or_double_lifting() {
    use crate::engineer::grips3d::{elevation_edit, review};
    let mut h = app(r#"cable_carrier {"points":[[0,0],[4000,0]],"offset":1800,"type":"Tray 100 x 50","justify":"centre"}
wire {"in_carrier":100002,"system":"sps"}
wire {"points":[[0,1200],[4000,1200]],"offset":2100,"end_offset":2400}"#);
    let tray = ids(&h, "cablecarrier")[0];
    let wires = ids(&h, "wire");
    let m = h.state().session.model.clone();
    assert!(elevation_edit(&m, &[wires[0]], "2200 mm").is_none());
    assert!(elevation_edit(&m, &[tray], "abc").is_none());
    let op = elevation_edit(&m, &[tray], "2250 mm").unwrap();
    assert_eq!(op.1["dz"], 450.);
    let group = [tray, wires[0], wires[1]];
    let op = elevation_edit(&m, &group, "300 mm").unwrap();
    assert_eq!(op.1["ids"], json!([tray, wires[1]]));
    let draft = review(&m, tray, &op).unwrap();
    assert_eq!(draft.lines.len(), 3);
    assert_eq!(h.state().session.model, m);
    h.state_mut().run(op.0, op.1).unwrap();
    let after = &h.state().session.model;
    assert_eq!(after.run_of(wires[0]).unwrap().offset, 2100.);
    let slope = after.run_of(wires[1]).unwrap();
    assert_eq!((slope.offset, slope.end_offset), (2400., Some(2700.)));
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, m);
}

#[test]
fn focus_elevation_report_distinguishes_penetration_and_partial_clash() {
    use crate::engineer::grips3d::{elevation_edit, review};
    let h = app(r#"cable_carrier {"points":[[0,0],[6000,0]],"offset":1800,"type":"Tray 100 x 50","justify":"centre"}
wall {"points":[[3000,-1500],[3000,1500]],"height":3000}
wall {"points":[[6000,-1500],[6000,1500]],"height":3000}"#);
    let id = ids(&h, "cablecarrier")[0];
    let walls = ids(&h, "wall");
    let m = &h.state().session.model;
    let op = elevation_edit(m, &[id], "2100 mm").unwrap();
    let d = review(m, id, &op).unwrap();
    let notes: Vec<_> = d.notes(m).collect();
    assert!(notes.iter().any(|n| n.contains("Penetration") && n.contains(&format!("№{}", walls[0]))));
    assert!(notes.iter().any(|n| n.contains("Cable Carrier") && n.contains(&format!("№{}", walls[1]))));
    assert!(m.passages.is_empty());
}

#[test]
fn focus_height_panel_previews_then_commits_once_in_3d() {
    let mut h = app(r#"cable_carrier {"points":[[0,0],[4000,0]],"offset":1800,"type":"Tray 100 x 50","justify":"centre"}
wire {"points":[[0,1200],[4000,1200]],"offset":2100,"end_offset":2400}"#);
    let tray = ids(&h, "cablecarrier")[0];
    let wire = ids(&h, "wire")[0];
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().open_sheet(Sheet::View3D);
    h.state_mut().selection = vec![tray];
    h.run();
    let m = h.state().session.model.clone();
    type_role(&mut h, Role::TextInput, "Start axis elevation", "2200 mm");
    press(&mut h, "Preview height");
    assert_eq!(h.state().session.model, m);
    assert!(h.query_by_label("Apply height").is_some());
    h.state_mut().selection = vec![tray, wire];
    h.run();
    assert!(h.query_by_label("Apply height").is_none());
    type_role(&mut h, Role::TextInput, "Shift selection vertically", "-250 mm");
    press(&mut h, "Preview height");
    assert_eq!(h.state().session.model, m);
    press(&mut h, "Apply height");
    assert_eq!(h.state().session.model.run_of(tray).unwrap().offset, 1550.);
    assert_eq!(h.state().session.model.run_of(wire).unwrap().end_offset, Some(2150.));
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, m);
}

#[test]
fn focus_inspector_switches_without_altering_architecture_or_cable() {
    let mut h = app(r#"wall {"points":[[0,0],[5000,0]]}
wire {"points":[[0,500],[4000,500]],"offset":2000}"#);
    let m = h.state().session.model.clone();
    h.state_mut().interface = crate::settings::Interface::Engineer;
    for cat in ["wall", "wire"] {
        let id = ids(&h, cat)[0];
        h.state_mut().selection = vec![id];
        h.run();
        press(&mut h, "Object info");
        assert!(h.query_by_label(&format!("№{id}")).is_some());
        press(&mut h, "Object properties");
        press(&mut h, "Object actions");
        assert_eq!(h.state().selection, [id]);
        assert_eq!(h.state().session.model, m);
    }
}

#[test]
fn focus_handle_click_offers_a_bend_and_continues_without_an_edit() {
    use bimcraft_core::handles::Handle;
    let mut h = app(r#"cable_carrier {"points":[[0,0],[3600,0]],"offset":2100,"type":"Tray 100 x 50","justify":"centre"}"#);
    let id = ids(&h, "cablecarrier")[0];
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().open_sheet(Sheet::View3D);
    h.state_mut().selection = vec![id];
    h.run();
    let m = h.state().session.model.clone();
    let mid = h.state().screen3([1800., 0., 2100.]);
    h.hover_at(mid);
    h.run();
    for pressed in [true, false] {
        h.event(Event::PointerButton { pos: mid, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        h.run();
    }
    press(&mut h, "Add bend");
    assert!(matches!(h.state().tool, Tool::SplitRoute3D { fraction: 0.5, .. }));
    h.state_mut().begin_extension(id, Handle::End);
    assert_eq!(h.state().tool, Tool::Run("cablecarrier", Some(P2(3600., 0.))));
    assert_eq!(h.state().session.model, m);
}

#[test]
fn focus_dynamic_polar_and_xyz_create_one_sloping_run() {
    use crate::engineer::precision::Fields;
    let mut h = app("");
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().open_sheet(Sheet::View3D);
    h.state_mut().set_tool(Tool::Run("wire", Some(P2(100., 200.))));
    h.state_mut().beam_offset = "1000 mm".into();
    let m = h.state().session.model.clone();
    let a = [100., 200., 1000.];
    let mut f = Fields::new(a, [1100., 200., 1000.]);
    f.values[0] = "2 m".into();
    f.values[1] = "90".into();
    f.values[4] = "1300 mm".into();
    let b = f.resolve(&m, a).unwrap();
    assert!((b[0] - 100.).abs() < 1e-6);
    assert_eq!([b[1], b[2]], [2200., 1300.]);
    f.polar = false;
    f.values[2] = "300 mm".into();
    f.values[3] = "bad".into();
    assert!(f.resolve(&m, a).is_none());
    f.values[3] = "400 mm".into();
    let end = f.resolve(&m, a).unwrap();
    assert_eq!(end, [300., 400., 1300.]);
    assert_eq!(m, h.state().session.model);
    let level = h.state().placement_level().unwrap();
    h.state_mut().place_exact(level, a, end);
    let wire = ids(&h, "wire")[0];
    let r = h.state().session.model.run_of(wire).unwrap();
    assert_eq!(r.end, P2(300., 400.));
    assert_eq!(r.end_offset, Some(1300.));
}

#[test]
fn focus_guides_choose_a_midpoint_crossing_and_parallel_without_a_connection() {
    use crate::engineer::precision::guide;
    use bimcraft_core::snap::Snaps;
    let axes = [(P2(0., 0.), P2(4000., 0.)), (P2(3000., -400.), P2(3000., 1600.))];
    let s = Snaps::default();
    assert_eq!(guide(&axes, None, P2(2001., 2.), 10., &s).unwrap().0, P2(2000., 0.));
    assert_eq!(guide(&axes, None, P2(3002., 1.), 10., &s).unwrap().0, P2(3000., 0.));
    let a = P2(0., 500.);
    let p = guide(&axes, Some(a), P2(950., 503.), 10., &s).unwrap();
    assert_eq!(p.0, P2(950., 500.));
    assert_eq!(p.1, "Parallel");
    assert!(guide(&axes, Some(a), P2(950., 611.), 10., &s).is_none());
}

#[test]
fn focus_related_routes_stop_at_shared_carrier_and_restore_the_view() {
    let mut h = app(r#"cable_carrier {"points":[[0,0],[4000,0]],"offset":1800,"type":"Tray 100 x 50"}
wire {"in_carrier":100002,"system":"sps"}
wire {"in_carrier":100002,"system":"sps","entry":500,"exit":3500}
wall {"points":[[0,1000],[4000,1000]]}"#);
    let tray = ids(&h, "cablecarrier")[0];
    let wires = ids(&h, "wire");
    let wall = ids(&h, "wall")[0];
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().open_sheet(Sheet::View3D);
    let before = h.state().session.model.clone();
    h.state_mut().selection = vec![wires[0]];
    h.run();
    press(&mut h, "Select related");
    assert!(h.state().selection.contains(&tray) && !h.state().selection.contains(&wires[1]));
    h.state_mut().selection = vec![tray];
    h.run();
    press(&mut h, "Select related");
    assert!(wires.iter().all(|w| h.state().selection.contains(w)));
    press(&mut h, "Remember selection");
    let saved = h.state().selection.clone();
    h.state_mut().selection.clear();
    h.run();
    press(&mut h, "Recall selection");
    assert_eq!(h.state().selection, saved);
    press(&mut h, "Fade architecture");
    assert!(bimcraft_core::graphics::Look::of_3d(&h.state_mut().view_model()).transparency(wall) > 0);
    press(&mut h, "Isolate selection");
    assert_eq!(h.state().sheet, Sheet::View3D);
    press(&mut h, "Restore view");
    assert!(h.state().temporary().is_none());
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_large_model_latest_preview_matches_exact_review() {
    use crate::engineer::grips3d::{edit, outline, pending, review};
    use bimcraft_core::{engine::Session, handles::Handle};
    use std::time::Instant;
    let mut s = Session::new();
    s.reset(bimcraft_core::sample::tower::tower(10).unwrap(), None);
    let level = s.model.levels()[0].0;
    let id = s
        .execute("cable_carrier", &json!({"level":level,"points":[[0,0],[4000,0]],"offset":1800,"type":"Tray 100 x 50","justify":"centre"}))
        .unwrap()["ids"][0]
        .as_u64()
        .unwrap();
    let m = &s.model;
    let q = [2000., 0., m.elevation(level) + 1800.];
    let op = |n| edit(m, id, Handle::Place, q, P2(2000., n), q[2]).unwrap();
    let start = Instant::now();
    let full = review(m, id, &op(101.)).unwrap();
    let exact = start.elapsed();
    let ctx = egui::Context::default();
    let start = Instant::now();
    for i in 2..=101 {
        let cmd = op(f64::from(i));
        let line = outline(m, id, &cmd).unwrap();
        assert_eq!(line[0][1], f64::from(i));
        let _ = std::hint::black_box(pending(&ctx, m, id, &cmd));
    }
    let queue = start.elapsed();
    let last = op(101.);
    let result = loop {
        if let Some(done) = pending(&ctx, m, id, &last) {
            break done;
        }
        assert!(start.elapsed().as_secs() < 120);
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    let d = result.as_ref().as_ref().unwrap();
    assert_eq!(d.lines, full.lines);
    assert_eq!(d.openings, full.openings);
    assert_eq!(d.notes(m).collect::<Vec<_>>(), full.notes(m).collect::<Vec<_>>());
    eprintln!(
        "FOCUS_TIMING elements={} exact_us={} queue100_us={} latest_ms={}",
        m.elements.len(),
        exact.as_micros(),
        queue.as_micros(),
        start.elapsed().as_millis()
    );
}

fn camera_group(h: &mut Harness<BimApp>, level: Id) -> Vec<Id> {
    for x in [1500., 3500., 5500.] {
        h.state_mut().place_component(level, P2(x, 3200.), false);
    }
    let cameras = ids(h, "component").into_iter().rev().take(3).collect::<Vec<_>>();
    h.state_mut().run("modify", json!({"id":cameras[1],"offset":200})).unwrap();
    h.state_mut().run("pin", json!({"ids":[cameras[2]]})).unwrap();
    h.state_mut().set_tool(Tool::Modify);
    h.state_mut().selection = cameras.clone();
    h.run();
    cameras
}

#[test]
fn focus_camera_group_shifts_or_sets_height_and_skips_pinned() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    press(&mut h, "Device");
    press(&mut h, "Camera");
    let level = h.state().plan_level().unwrap();
    let cameras = camera_group(&mut h, level);
    let before = h.state().session.model.clone();
    let offsets = |h: &Harness<BimApp>| {
        cameras
            .iter()
            .map(|&id| match h.state().session.model.elements.get(id) {
                Some(Element::Component(c)) => c.offset,
                _ => panic!(),
            })
            .collect::<Vec<_>>()
    };
    assert!(h.query_by_label("Editable 2 · Pinned 1").is_some());
    press(&mut h, "Mixed values");
    h.get_by_label("Level 1 · 2700 mm → 2700 mm × 2");
    h.get_by_label("Level 1 · 2700 mm → 2900 mm × 1");
    assert_eq!(h.state().session.model, before);
    press(&mut h, "Mixed values");
    type_into(&mut h, "ΔZ", "0,1 м");
    assert!(h.query_by_label("2800 mm … 3000 mm").is_some());
    key(&mut h, Key::Escape);
    assert_eq!(h.state().selection, cameras);
    assert_eq!(h.state().session.model, before);
    type_into(&mut h, "ΔZ", "100");
    key(&mut h, Key::Enter);
    assert_eq!(offsets(&h), [100., 300., 0.]);
    h.state_mut().run("undo", json!({})).unwrap();
    h.run();
    assert_eq!(h.state().session.model, before);
    type_into(&mut h, "ΔZ", "150");
    press(&mut h, "Height above level");
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "H").value().as_deref().unwrap_or_default(), "");
    type_into(&mut h, "H", "bad");
    key(&mut h, Key::Enter);
    assert_eq!(h.state().session.model, before);
    type_into(&mut h, "H", "2.8 m");
    press(&mut h, "Edit 2");
    assert_eq!(offsets(&h), [100., 100., 0.]);
    h.state_mut().run("undo", json!({})).unwrap();
    h.run();
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_camera_passport_and_symbol_are_direct_without_changing_the_model() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.set_size(vec2(1280., 800.));
    h.run();
    press(&mut h, "Device");
    press(&mut h, "Camera");
    let level = h.state().plan_level().unwrap();
    h.state_mut().place_component(level, P2(1500., 1500.), false);
    let camera = ids(&h, "component")[0];
    h.state_mut().set_tool(Tool::Modify);
    h.state_mut().selection = vec![camera];
    h.run();
    let before = h.state().session.model.clone();
    for name in ["Type passport", "Type Selector", "Height above level", "Rotation (°)"] {
        let rect = h.get_by_label(name).rect();
        assert!(rect.bottom() <= h.state().view_rect.bottom(), "{name} {rect:?}");
    }
    let title = h.get_by_role_and_label(Role::Label, "Camera").rect();
    let move_button = h.get_by_role_and_label(Role::Button, "Move").rect();
    assert!(title.right() < move_button.left() && (title.center().y - move_button.center().y).abs() < 2.);
    let route = h.get_by_label("Draw cable from port").rect();
    assert!(h.state().options_rect.contains_rect(route));
    assert!(route.top() > h.get_by_role_and_label(Role::TextInput, "Rotation (°)").rect().bottom());
    press(&mut h, "Type passport");
    h.get_by_label("Affected instances · 1");
    press(&mut h, "Housing and symbol");
    h.get_by_label("Device housing · mm");
    h.get_by_label("Plan symbol · mm");
    h.get_by_label("Using family symbol");
    key(&mut h, Key::Escape);
    assert!(h.query_by_label("Save passport").is_none());
    assert_eq!(h.state().selection, [camera]);
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_selected_camera_commits_rotation_and_height_together() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    press(&mut h, "Device");
    press(&mut h, "Camera");
    let level = h.state().plan_level().unwrap();
    h.state_mut().place_component(level, P2(1500., 1500.), false);
    let camera = ids(&h, "component")[0];
    h.state_mut().set_tool(Tool::Modify);
    h.state_mut().selection = vec![camera];
    h.run();
    let before = h.state().session.model.clone();
    let angle = "Rotation (°)";
    assert!(h.query_by_role_and_label(Role::TextInput, "Elevation from Level").is_none());
    type_into(&mut h, "Height above level", "2,8 м");
    type_into(&mut h, angle, "NaN");
    key(&mut h, Key::Enter);
    assert_eq!(h.state().session.model, before);
    assert!(h.query_by_label("Rotation (°) · Enter a valid number.").is_some());
    type_into(&mut h, angle, "37,5°");
    key(&mut h, Key::Escape);
    assert_eq!(h.state().selection, [camera]);
    assert_eq!(h.get_by_role_and_label(Role::TextInput, angle).value().as_deref(), Some("0"));
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Height above level").value().as_deref(), Some("2700 mm"));
    type_into(&mut h, "Height above level", "2800");
    type_into(&mut h, angle, "37,5°");
    assert_eq!(h.state().session.model, before);
    key(&mut h, Key::Enter);
    assert!(matches!(h.state().session.model.elements.get(camera),Some(Element::Component(c)) if c.angle==37.5 && c.offset==100.));
    h.state_mut().run("undo", json!({})).unwrap();
    h.run();
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_selected_camera_previews_cancels_and_commits_one_relative_height() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    press(&mut h, "Device");
    press(&mut h, "Camera");
    let level = h.state().plan_level().unwrap();
    h.state_mut().place_component(level, P2(1500., 1500.), false);
    let camera = ids(&h, "component")[0];
    h.state_mut().set_tool(Tool::Modify);
    h.state_mut().selection = vec![camera];
    h.run();
    let before = h.state().session.model.clone();
    let field = "Height above level";
    assert_eq!(h.get_by_role_and_label(Role::TextInput, field).value().as_deref(), Some("2700 mm"));
    type_into(&mut h, field, "2,8 м");
    assert!(h.query_by_label("Z  2800 mm").is_some());
    h.get_by_label("Δ +100 mm");
    assert_eq!(h.state().session.model, before);
    key(&mut h, Key::Escape);
    assert_eq!(h.state().selection, [camera]);
    assert_eq!(h.get_by_role_and_label(Role::TextInput, field).value().as_deref(), Some("2700 mm"));
    type_into(&mut h, field, "2..8");
    key(&mut h, Key::Enter);
    assert!(h.query_by_label("Invalid height").is_some());
    assert_eq!(h.state().session.model, before);
    type_into(&mut h, field, "2800");
    key(&mut h, Key::Enter);
    assert!(matches!(h.state().session.model.elements.get(camera), Some(Element::Component(c)) if c.offset == 100.));
    h.state_mut().run("undo", json!({})).unwrap();
    h.run();
    assert_eq!(h.state().session.model, before);
    assert_eq!(h.get_by_role_and_label(Role::TextInput, field).value().as_deref(), Some("2700 mm"));
}

#[test]
fn focus_device_height_is_relative_to_the_floor_and_resets_on_type_change() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    press(&mut h, "Device");
    press(&mut h, "Fire Alarm Panel");
    type_into(&mut h, "Height above level", "1800 mm");
    let level = h.state().plan_level().unwrap();
    let offset = |a: &BimApp| a.placement_offset(&a.session.model, a.session.model.guid(level), false);
    assert_eq!(offset(h.state()), Some(300.));
    h.state_mut().place_component(level, P2(1000., 2000.), false);
    assert_eq!(offset(h.state()), Some(300.));
    press(&mut h, "Device");
    press(&mut h, "Smoke Detector");
    assert_eq!(offset(h.state()), Some(0.));
    type_into(&mut h, "Height above level", "5500 mm");
    assert_eq!(offset(h.state()), Some(2500.));
    h.state_mut().place_component(level, P2(2000., 2000.), false);
    press(&mut h, "Family height");
    assert_eq!(offset(h.state()), Some(0.));
    let m = &h.state().session.model;
    let offsets: Vec<_> = m.elements.values().filter_map(|e| if let Element::Component(c) = e { Some(c.offset) } else { None }).collect();
    assert_eq!(offsets, [300., 2500.]);
}

#[test]
fn focus_outlet_and_board_have_power_ports_and_symbols() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    let level = h.state().plan_level().unwrap();
    for (label, x) in [("Outlet", 1200.), ("Distribution Board", 3600.)] {
        press(&mut h, "Device");
        press(&mut h, label);
        if label == "Outlet" {
            assert_eq!(h.state().placing().unwrap().1, "Low 300");
        }
        h.state_mut().place_component(level, P2(x, 2000.), false);
        h.run();
        let id = *ids(&h, "component").last().expect("placement");
        let m = &h.state().session.model;
        let Some(Element::Component(c)) = m.elements.get(id) else { panic!("component") };
        assert_eq!(c.family, label);
        assert!(!m.component_marks(c).is_empty());
        let ports: Vec<_> = m
            .elements
            .with_guids()
            .filter_map(|(_, g, e)| match e {
                Element::ElectricalTerminal(p) if p.device == m.guid(id) && p.system == "power" => Some(g),
                _ => None,
            })
            .collect();
        assert_eq!(ports.len(), 1);
        assert_eq!(h.state().engineer_port_check(ports[0]), Some(crate::engineer::PortCheck::ApparentPower));
    }
    assert_eq!(h.state().session.model.check(), Ok(()));
}

#[test]
fn focus_surface_placement_preserves_outlet_mount_and_terminal() {
    let mut h = app(r#"wall {"points":[[0,0],[8000,0]],"height":3000}"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().open_sheet(Sheet::View3D);
    h.state_mut().height_by_bottom = true;
    h.run();
    press(&mut h, "Device");
    press(&mut h, "Outlet");
    press(&mut h, "Place on Face");
    stage4_click_world(&mut h, [4000., -100., 1000.], true);
    let k = ids(&h, "component")[0];
    let m = &h.state().session.model;
    let Some(Element::Component(c)) = m.elements.get(k) else { panic!("outlet") };
    assert!(c.mount.is_some() && (c.offset - 750.).abs() < 15.);
    assert!(m.elements.values().any(|e| matches!(e,Element::ElectricalTerminal(p) if p.device==m.guid(k)&&p.system=="power")));
}

#[test]
fn focus_ports_show_busy_free_and_incompatible_without_mutating_the_route() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    let level = h.state().plan_level().unwrap();
    press(&mut h, "Device");
    press(&mut h, "Fire Alarm Panel");
    click(&mut h, P2(4200., 2000.));
    press(&mut h, "Device");
    press(&mut h, "Smoke Detector");
    click(&mut h, P2(1200., 2000.));
    click(&mut h, P2(2600., 2000.));
    key(&mut h, Key::Escape);
    let dev = ids(&h, "component");
    let at = egui::pos2(350., 210.);
    h.state_mut().chain = false;
    h.state_mut().set_tool(Tool::Run("wire", None));
    h.run();
    assert!(h.state_mut().focus_wire_pick(level, Some(dev[0]), at));
    h.run();
    press(&mut h, "АЛС 1   ·   sps");
    assert!(h.state_mut().focus_wire_pick(level, Some(dev[1]), at));
    h.run();
    press(&mut h, "Place cable");
    let before = h.state().session.model.clone();
    assert!(h.state_mut().focus_wire_pick(level, Some(dev[2]), at));
    let start = h.state().wire_start_connection;
    assert!(h.state_mut().focus_wire_pick(level, Some(dev[0]), at));
    h.run();
    for (label, disabled) in [("АЛС 1   ·   sps", true), ("АЛС 2   ·   sps", false), ("L/N   ·   power", true), ("24 V   ·   dc", true)]
    {
        assert_eq!(h.get_by_label(label).accesskit_node().is_disabled(), disabled, "{label}");
    }
    assert!(h.get_all_by_label("Incompatible").count() >= 2);
    assert!(h.get_all_by_label_contains("Occupied").next().is_some());
    key(&mut h, Key::Escape);
    assert_eq!(h.state().session.model, before);
    assert_eq!(h.state().wire_start_connection, start);
    assert!(h.state_mut().focus_wire_pick(level, Some(dev[0]), at));
    h.run();
    press(&mut h, "АЛС 2   ·   sps");
    h.run();
    press(&mut h, "Place cable");
    let m = &h.state().session.model;
    assert!(m.elements.values().any(|e| matches!(e,Element::Wire(w) if w.connections.iter().any(|c|matches!(c.terminal.and_then(|g|m.elements.get(g)),Some(Element::ElectricalTerminal(p)) if p.name=="АЛС 2")))));
    m.check().unwrap();
}

#[test]
fn focus_port_route_preview_cancel_switch_and_apply() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    let level = h.state().plan_level().unwrap();
    h.run();
    for (name, x) in [("Fire Alarm Panel", 1200.), ("Smoke Detector", 4500.)] {
        press(&mut h, "Device");
        press(&mut h, name);
        click(&mut h, P2(x, 2000.));
    }
    key(&mut h, Key::Escape);
    let devices = ids(&h, "component");
    h.state_mut()
        .run("cable_carrier", json!({"points":[[500,2500],[2500,2500],[2500,2800],[5500,2800]],"offset":2400,"type":"Tray 100 x 50"}))
        .unwrap();
    h.state_mut().set_tool(Tool::Run("wire", None));
    h.run();
    press(&mut h, "Automatic routing");
    let at = egui::pos2(320., 200.);
    assert!(h.state_mut().focus_wire_pick(level, Some(devices[0]), at));
    h.run();
    press(&mut h, "АЛС 2   ·   sps");
    let before = h.state().session.model.clone();
    let start = h.state().wire_start_connection;
    assert!(h.state_mut().focus_wire_pick(level, Some(devices[1]), at));
    h.run();
    assert!(h.state().port_route_preview.is_some(), "{}", h.state().status.text);
    key(&mut h, Key::Escape);
    assert_eq!(h.state().session.model, before);
    assert_eq!(h.state().wire_start_connection, start);
    assert!(h.state_mut().focus_wire_pick(level, Some(devices[1]), at));
    h.run();
    let tab = h.get_by_label("Without carrier").rect().center();
    press(&mut h, "Carrier sections");
    assert!(h.query_by_label("Capacity used before and after").is_some());
    assert!(h.get_all_by_label_contains("→").count() >= 4);
    assert_eq!(h.get_by_label("Without carrier").rect().center(), tab);
    press(&mut h, "Without carrier");
    // Selecting the label can round its height by one pixel.
    let selected = h.get_by_label("Without carrier").rect();
    assert!(selected.contains(tab) && selected.center().distance(tab) <= 0.5, "{tab:?} → {selected:?}");
    press(&mut h, "Via carrier");
    assert_eq!(h.state().session.model, before);
    press(&mut h, "Place cable");
    assert!(
        h.state().session.model.elements.values().filter(|e| matches!(e,Element::Wire(w) if w.carrier.is_some())).count() == 3,
        "{}",
        h.state().status.text
    );
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_passage_request_is_previewed_before_placement() {
    let mut h = app(BOX);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    let level = h.state().plan_level().unwrap();
    h.run();
    for (name, x) in [("Fire Alarm Panel", 1200.), ("Smoke Detector", 4500.)] {
        press(&mut h, "Device");
        press(&mut h, name);
        click(&mut h, P2(x, 2000.));
    }
    key(&mut h, Key::Escape);
    let devices = ids(&h, "component");
    h.state_mut()
        .run("cable_carrier", json!({"points":[[500,2500],[2500,2500],[2500,2800],[5500,2800]],"offset":2400,"type":"Tray 100 x 50"}))
        .unwrap();
    h.state_mut().run("wall", json!({"points":[[3200,0],[3200,6000]],"height":3400})).unwrap();
    h.state_mut().set_tool(Tool::Run("wire", None));
    h.run();
    press(&mut h, "Automatic routing");
    let at = egui::pos2(320., 200.);
    assert!(h.state_mut().focus_wire_pick(level, Some(devices[0]), at));
    h.run();
    press(&mut h, "АЛС 2   ·   sps");
    let before = h.state().session.model.clone();
    let start = h.state().wire_start_connection;
    assert!(h.state_mut().focus_wire_pick(level, Some(devices[1]), at));
    h.run();
    assert!(h.state().port_route_preview.is_some(), "{}", h.state().status.text);
    key(&mut h, Key::Escape);
    assert_eq!(h.state().session.model, before);
    assert_eq!(h.state().wire_start_connection, start);
    assert!(h.state_mut().focus_wire_pick(level, Some(devices[1]), at));
    h.run();
    assert!(h.query_by_label_contains("ПР-01").is_some());
    assert!(h.state().session.model.passages.is_empty());
    press(&mut h, "КР");
    press(&mut h, "Place cable and requests");
    let model = &h.state().session.model;
    assert_eq!(model.passages.len(), 1);
    assert_eq!(model.passages[0].album, "КР");
    assert!(model.passages[0].opening.is_none());
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_selection_cable_uses_the_port_on_plan_and_in_3d() {
    for spatial in [false, true] {
        let mut h = app(r#"
@a = component {"family":"Fire Alarm Panel","at":[0,0]}
@b = component {"family":"Smoke Detector","at":[2500,0]}
electrical_terminal {"device":"@a","name":"OUT","system":"sps"}
electrical_terminal {"device":"@a","name":"DC","system":"power"}
electrical_terminal {"device":"@b","name":"IN","system":"sps"}
"#);
        let level = h.state().plan_level().unwrap();
        let dev = ids(&h, "component");
        let before = h.state().session.model.clone();
        h.state_mut().interface = crate::settings::Interface::Engineer;
        if spatial {
            h.state_mut().open_sheet(Sheet::View3D);
        }
        h.state_mut().selection = vec![dev[1]];
        h.state_mut().run_vertical = true;
        h.state_mut().wire_system = bimcraft_core::low_voltage::systems::System::named("sot");
        h.run();
        press(&mut h, "Draw cable from port");
        assert_eq!(h.state().tee_source(), Some("sps"));
        assert!(!h.state().run_vertical);
        key(&mut h, Key::Escape);
        assert!(h.state().wire_start_connection.is_none());
        assert_eq!(h.state().session.model, before);
        h.state_mut().set_tool(Tool::Modify);
        h.state_mut().selection = vec![dev[0]];
        h.run();
        press(&mut h, "Draw cable from port");
        press(&mut h, "OUT   ·   sps");
        assert!(h.state_mut().focus_wire_pick(level, Some(dev[1]), egui::pos2(400., 300.)));
        h.run();
        assert!(std::sync::Arc::ptr_eq(&before, &h.state().session.model));
        assert!(h.query_by_label_contains("Load (mA) · 0").is_some());
        assert!(h.query_by_label_contains("Unknown").is_some());
        key(&mut h, Key::Escape);
        assert_eq!(h.state().session.model, before);
        assert!(h.state_mut().focus_wire_pick(level, Some(dev[1]), egui::pos2(400., 300.)));
        h.run();
        h.state_mut()
            .run(
                "electrical_terminal",
                json!({"id":before.elements.with_guids().find_map(|(_, guid, e)|
            matches!(e,Element::ElectricalTerminal(port) if port.name == "IN").then_some(guid)).unwrap(),"load_ma":15}),
            )
            .unwrap();
        let revised = h.state().session.model.clone();
        h.run();
        assert!(h.query_by_label_contains("Review the updated preview").is_some());
        assert!(h.query_by_label_contains("→ 15").is_some());
        assert!(std::sync::Arc::ptr_eq(&revised, &h.state().session.model));
        press(&mut h, "Place cable");
        let m = &h.state().session.model;
        assert!(m.elements.values().any(|e| matches!(e,Element::Wire(w) if w.system=="sps" && w.connections.len()==2)));
        m.check().unwrap();
        h.state_mut().set_tool(Tool::Modify);
        h.state_mut().selection = vec![dev[1]];
        h.run();
        assert!(h.get_by_label("Draw cable from port").accesskit_node().is_disabled());
        h.state_mut().run("undo", json!({})).unwrap();
        assert_eq!(h.state().session.model, revised);
    }
}

#[test]
fn focus_selection_run_actions_match_the_single_segment() {
    for spatial in [false, true] {
        let mut h = app(r#"
wire {"points":[[0,0],[3000,0]],"offset":2100,"system":"sps"}
cable_carrier {"points":[[0,1000],[3000,1000]],"type":"Tray 100 x 50","offset":2400}
"#);
        let wire = ids(&h, "wire")[0];
        let tray = ids(&h, "cablecarrier")[0];
        h.state_mut().interface = crate::settings::Interface::Engineer;
        if spatial {
            h.state_mut().open_sheet(Sheet::View3D);
        }
        let before = h.state().session.model.clone();
        h.state_mut().selection = vec![wire];
        h.run();
        assert!(h.query_by_label("Draw Cable in Carrier").is_none());
        press(&mut h, "Continue from start");
        assert_eq!(h.state().tool, Tool::Run("wire", Some(P2(0., 0.))));
        assert_eq!(h.state().tee_source(), Some("sps"));
        h.state_mut().set_tool(Tool::Modify);
        h.state_mut().selection = vec![tray];
        h.run();
        assert!(h.query_by_label("Continue from end").is_some());
        press(&mut h, "Draw Cable in Carrier");
        assert!(h.state().wire_in_tray.is_some());
        key(&mut h, Key::Escape);
        assert!(h.state().wire_in_tray.is_none());
        assert_eq!(h.state().session.model, before);
    }
}

#[test]
fn focus_selection_only_snaps_a_tee_to_a_picked_axis() {
    let h = app(r#"wire {"points":[[0,0],[3000,0]],"offset":2100,"system":"sps"}"#);
    let m = &h.state().session.model;
    let level = h.state().plan_level().unwrap();
    let main = ids(&h, "wire")[0];
    let snap =
        |hit, y| crate::structure::tee_snap(m, level, hit, egui::pos2(150., y), |p| egui::pos2(p[0] as f32 / 10., p[1] as f32 / 10.));
    assert!(snap(None, 0.).is_none());
    assert!(snap(Some(main), 4.).is_none());
    assert_eq!(snap(Some(main), 0.).map(|(id, _)| id), Some(main));
}

#[test]
fn focus_grid_drag_moves_the_selected_axes_together_with_ortho() {
    let mut h = app(r#"grid {"start":[0,-4000],"end":[0,4000]}
grid {"start":[2000,-4000],"end":[2000,4000]}"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    let axes = ids(&h, "grid");
    h.state_mut().selection = axes.clone();
    h.run();
    press(&mut h, "Ortho");
    drag(&mut h, P2(0., 0.), P2(1200., 300.));
    for (index, id) in axes.iter().enumerate() {
        let Element::Grid(grid) = h.state().session.model.elements.get(*id).unwrap() else { panic!("expected grid") };
        assert!((grid.start.0 - 2000. * index as f64 - 1200.).abs() < 10.);
        assert_eq!((grid.start.1, grid.end.1), (-4000., 4000.));
    }
    assert_eq!(h.state().selection, axes);
}

#[test]
fn focus_grid_drag_projects_a_group_onto_the_nearest_polar_direction() {
    let mut h = app(r#"grid {"start":[0,-4000],"end":[0,4000]}
grid {"start":[2000,-4000],"end":[2000,4000]}"#);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    let axes = ids(&h, "grid");
    let before = h.state().session.model.clone();
    h.state_mut().selection = axes.clone();
    h.run();
    press(&mut h, "Move at angle");
    drag(&mut h, P2(0., 0.), P2(1200., 400.));
    for id in axes {
        let Element::Grid(a) = before.elements.get(id).unwrap() else { panic!("grid") };
        let Element::Grid(b) = h.state().session.model.elements.get(id).unwrap() else { panic!("grid") };
        let by = b.start - a.start;
        assert!((by.0 - 1200.).abs() < 10. && by.1.abs() < 0.001);
        assert!(by.dist(b.end - a.end) < 0.001);
    }
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_room_caption_drag_leaves_the_room_point_in_place() {
    let mut h = app(&format!("{BOX}\nroom {{\"point\":[1000,1000],\"number\":\"17\",\"name\":\"Архив\"}}"));
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    let id = ids(&h, "room")[0];
    let before = h.state().session.model.clone();
    drag(&mut h, P2(4000., 3000.), P2(5000., 3500.));
    let (saved, _) = bimcraft_core::model::Model::read(&h.state().session.model.to_json().unwrap()).unwrap();
    let Element::Room(room) = saved.elements.get(id).unwrap() else { panic!("room") };
    assert_eq!(room.point, P2(1000., 1000.));
    assert!(room.caption_at.unwrap().dist(P2(5000., 3500.)) < 10.);
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_plan_mounts_reader_by_its_back_on_either_wall_face() {
    let mut h = app(BOX);
    // Run the same pointer workflow on a supplied real project with a horizontal test wall.
    // Open a disposable copy because opening a native project also opens its project catalogues.
    let temp = tempfile::tempdir().unwrap();
    let project = std::env::var_os("BIMCRAFT_WALL_MOUNT_TEST_PROJECT");
    let wall_id = if let Some(path) = &project {
        let copy = temp.path().join("wall-mount.bimc");
        std::fs::copy(path, &copy).unwrap();
        assert!(h.state_mut().open_path(&copy));
        std::env::var("BIMCRAFT_WALL_MOUNT_TEST_WALL").unwrap().parse().unwrap()
    } else {
        ids(&h, "wall")[0]
    };
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    press(&mut h, "Device");
    press(&mut h, "Card Reader");
    let m = &h.state().session.model;
    let w = m.wall(wall_id).unwrap();
    let origin = w.start;
    let (ext, int) = bimcraft_core::walls::faces(m, w);
    let (ext, int) = (origin.1 + ext, origin.1 + int);
    for (x, y, sign, role) in [(3000., ext, 1., "exterior"), (5000., int, -1., "interior")] {
        let before = ids(&h, "component").len();
        click(&mut h, P2(origin.0 + x, y + sign * 8.));
        assert_eq!(ids(&h, "component").len(), before + 1, "{}", h.state().status.text);
        let m = &h.state().session.model;
        let Element::Component(c) = m.elements.get(*ids(&h, "component").last().unwrap()).unwrap() else { panic!("device") };
        let mount = c.mount.as_ref().unwrap();
        assert_eq!((mount.host, mount.face.as_str()), (m.guid(wall_id), role));
        let clearance = m.component_pieces(c).iter().flat_map(|p| p.outline.iter()).map(|p| sign * (p.1 - y)).fold(f64::INFINITY, f64::min);
        assert!(clearance.abs() < 0.001, "{clearance}");
        let back = m
            .component_marks(c)
            .into_iter()
            .filter_map(|mark| match mark {
                bimcraft_core::family::Mark::Line(points) => points.into_iter().map(|p| sign * (p.1 - y)).min_by(f64::total_cmp),
                _ => None,
            })
            .min_by(f64::total_cmp)
            .unwrap();
        assert!(back.abs() < 0.001, "symbol clearance {back}");
    }
    let before = ids(&h, "component").len();
    click(&mut h, origin + P2(4200., 0.));
    assert_eq!(ids(&h, "component").len(), before + 1);
    let m = &h.state().session.model;
    let Element::Component(axis_pick) = m.elements.get(*ids(&h, "component").last().unwrap()).unwrap() else { panic!("device") };
    assert_eq!(axis_pick.mount.as_ref().unwrap().host, m.guid(wall_id));
    assert!((axis_pick.at.1 - ext).abs() < 0.001 || (axis_pick.at.1 - int).abs() < 0.001);
    let data = m.to_json().unwrap();
    let (opened, _) = bimcraft_core::model::Model::read(&data).unwrap();
    assert_eq!(opened.guid(wall_id), axis_pick.mount.as_ref().unwrap().host);
    if let Some(dir) = std::env::var_os("BIMCRAFT_WALL_MOUNT_TEST_OUTPUT") {
        std::fs::write(std::path::Path::new(&dir).join("Проверка.bimc"), data).unwrap();
    }
    click(&mut h, origin + P2(4000., 3000.));
    let Element::Component(c) = h.state().session.model.elements.get(*ids(&h, "component").last().unwrap()).unwrap() else {
        panic!("device")
    };
    assert!(c.mount.is_none());
}

#[test]
fn focus_tab_identifies_the_candidate_before_selecting_it() {
    let mut h = app(SAMPLE);
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.set_size(vec2(1280., 800.));
    h.run();
    let door = find(&h, |e| matches!(e, Element::Door(o) if o.mark == "1"));
    let wall = find(&h, |e| matches!(e, Element::Wall(w) if w.start == P2(10000., 0.) && w.end == P2(0., 0.)));
    let at = P2(2000., 0.);
    h.hover_at(h.state().screen(at));
    h.run();
    let (_, _, count) = h.state().canvas.pick_position().unwrap();
    h.get_by_label(&format!("Tab  1/{count} · Door №{door}"));
    key(&mut h, Key::Tab);
    h.get_by_label(&format!("Tab  2/{count} · Wall №{wall}"));
    click(&mut h, at);
    assert_eq!(h.state().selection, [wall]);
}

#[test]
fn focus_wall_offset_and_beam_end_levels_are_visible_on_selection() {
    let mut h = app(&format!("{BOX}\nbeam {{\"points\":[[1000,1000],[5000,1000]],\"offset\":2800,\"end_offset\":3100}}"));
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(1280., 800.));
    h.run();
    let wall = ids(&h, "wall")[0];
    let beam = ids(&h, "beam")[0];
    let before = h.state().session.model.clone();
    h.state_mut().selection = vec![wall];
    h.run();
    let tools =
        |h: &Harness<BimApp>| ["Переместить", "Копировать", "Повернуть"].map(|name| h.get_by_role_and_label(Role::Button, name).rect());
    let positions = tools(&h);
    let label = "Смещение низа от этажа";
    let field = h.get_by_role_and_label(Role::TextInput, label).rect();
    let caption = h.get_by_role_and_label(Role::Label, label).rect();
    assert!(
        h.state().options_rect.contains_rect(field) && field.left() > caption.right() && field.y_range().intersects(caption.y_range()),
        "{field:?} {caption:?} {:?}",
        h.state().options_rect
    );
    type_into(&mut h, label, "100");
    key(&mut h, Key::Enter);
    assert!(matches!(h.state().session.model.elements.get(wall),Some(Element::Wall(w)) if w.base_offset == 100.));
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, before);
    h.state_mut().selection = vec![beam];
    h.run();
    assert_eq!(tools(&h), positions);
    for label in ["Начало · Z 2800 мм", "Конец · Z 3100 мм"] {
        assert!(h.state().options_rect.contains_rect(h.get_by_label(label).rect()));
    }
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_camera_type_change_previews_the_new_base_and_commits_once() {
    let mut h = app(&format!(
        r#"{BOX}
family {{"name":"Camera","types":{{"2700":{{}},"2800":{{"Mounting Height":2800}}}}}}
component {{"family":"Camera","type":"2700","at":[2000,1000],"offset":150,"angle":20}}"#
    ));
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 900.));
    let id = ids(&h, "component")[0];
    h.state_mut().selection = vec![id];
    h.run();
    let before = h.state().session.model.clone();
    for (choice, offset) in [("Отмена", None), ("Сохранить высоту", Some(50.)), ("По типу", Some(0.)), ("Сохранить смещение", Some(150.))]
    {
        let selector = h.get_by_role_and_label(Role::ComboBox, "Выбор типа");
        assert!(h.state().options_rect.contains_rect(selector.rect()));
        selector.click();
        h.run();
        let row = h.get_by_label("Камера: 2800");
        assert!(row.rect().bottom() <= 900.);
        row.click();
        h.run();
        assert_eq!(h.state().session.model, before);
        h.get_by_label("Высота установки · 2700 мм → 2800 мм");
        h.get_by_label("2850 мм");
        h.get_by_label("2950 мм");
        if let Some(offset) = offset {
            press(&mut h, choice);
            assert!(
                matches!(h.state().session.model.elements.get(id), Some(Element::Component(c)) if c.type_name=="2800" && c.offset==offset && c.angle==20.)
            );
            h.state_mut().run("undo", json!({})).unwrap();
            h.run();
        } else {
            key(&mut h, Key::Escape);
        }
        assert_eq!(h.state().session.model, before);
        assert_eq!(h.state().selection, [id]);
    }
}

#[test]
fn focus_device_view_frames_marked_camera_and_returns_to_the_same_plan() {
    let mut h = app(&format!("{BOX}\ncomponent {{\"family\":\"Camera\",\"at\":[2000,1000]}}"));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 900.));
    let id = ids(&h, "component")[0];
    h.state_mut().session.execute("parameter", &json!({"name":"Mark","kind":"text","categories":["component"]})).unwrap();
    h.state_mut().run("modify", json!({"id":id,"params":{"Mark":"К-07"}})).unwrap();
    let plan = h.state().sheet;
    let key = h.state().plan_key().unwrap();
    h.state_mut().selection = vec![id];
    h.run();
    h.state_mut().canvas.set_view(key, 2500., 1800., 0.155);
    h.run();
    let origin = h.state().canvas.view(key).unwrap();
    let before = h.state().session.model.clone();
    for (action, sheet) in [("Показать в 3D", Sheet::View3D), ("Вернуться на план", plan)] {
        let panel = h.state().options_rect;
        let button = h.get_by_role_and_label(Role::Button, action);
        assert!(panel.contains_rect(button.rect()));
        assert!(panel.contains_rect(h.get_by_label("К-07").rect()));
        button.click();
        h.run();
        assert_eq!(h.state().sheet, sheet);
        assert_eq!(h.state().selection, [id]);
        h.get_by_label("К-07");
        if sheet == Sheet::View3D {
            let camera = h.state().orbit.camera.unwrap();
            let scene = &h.state().orbit.scene.as_ref().unwrap().1;
            let (a, b) = scene.boxes(&[id].into_iter().collect())[&id];
            for k in 0..3 {
                assert!((camera.target[k] - f64::midpoint(a[k], b[k])).abs() < 0.1);
            }
            let at = h.state().view_rect.center();
            drag_screen(&mut h, at, at + vec2(44., 23.), PointerButton::Middle);
            assert_ne!(h.state().orbit.camera.unwrap().target, camera.target);
        }
    }
    let back = h.state().canvas.view(key).unwrap();
    assert_eq!((origin.cx, origin.cy, origin.scale), (back.cx, back.cy, back.scale));
    assert_eq!(before, h.state().session.model);
}

#[test]
fn focus_polar_grid_drag_labels_the_projected_ray_before_release() {
    let mut h = app(r#"grid {"start":[0,-4000],"end":[0,4000]}"#);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.state_mut().selection = ids(&h, "grid");
    h.run();
    press(&mut h, "Полярная привязка");
    let from = h.state().screen(P2(0., 0.));
    h.hover_at(from);
    h.run();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.run();
    let before = h.state().session.model.clone();
    for (point, label) in [(P2(1200., 400.), "0° · "), (P2(1100., 1000.), "45° · "), (P2(1100., -1000.), "315° · ")] {
        h.hover_at(h.state().screen(point));
        h.run();
        assert!(painted_text(&h).iter().any(|s| s.starts_with(label) && s.ends_with("мм")), "{label}");
        assert_eq!(before, h.state().session.model);
    }
    let end = h.state().screen(P2(1100., -1000.));
    h.event(Event::PointerButton { pos: end, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run();
    assert!(!painted_text(&h).iter().any(|s| s.starts_with("315° · ")));
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(before, h.state().session.model);
}

#[test]
fn focus_camera_series_keeps_height_and_mount_on_both_wall_faces() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.run();
    press(&mut h, "Прибор");
    press(&mut h, "Камера");
    type_into(&mut h, "Высота от этажа", "2,8 м");
    let before = h.state().session.model.clone();
    assert!(!h.state().mark_camera_series);
    press(&mut h, "Марки по шаблону");
    assert_eq!(h.state().session.model, before);
    let wall = ids(&h, "wall")[0];
    let m = &h.state().session.model;
    let w = m.wall(wall).unwrap();
    let (ext, int) = bimcraft_core::walls::faces(m, w);
    let origin = w.start;
    let mut seen = std::collections::BTreeSet::new();
    for (face, y) in [("exterior", ext + 8.), ("interior", int - 8.)] {
        for x in [2100., 4900.] {
            let count = ids(&h, "component").len();
            click(&mut h, origin + P2(x, y));
            let devices = ids(&h, "component");
            assert_eq!(devices.len(), count + 1, "{}", h.state().status.text);
            let id = *devices.last().unwrap();
            let m = &h.state().session.model;
            let Some(Element::Component(c)) = m.elements.get(id) else { panic!("camera") };
            let mount = c.mount.as_ref().unwrap();
            assert_eq!((mount.host, mount.face.as_str()), (m.guid(wall), face));
            assert_eq!(c.offset, 100.);
            assert_eq!(c.params["Mark"], format!("CAM-{:03}", count + 1));
            assert!(!c.params.contains_key("Equipment Address"));
            assert!(seen.insert(m.guid(id)));
            assert_eq!(h.state().tool, Tool::Component);
        }
    }
    key(&mut h, Key::Escape);
    assert!(!h.state().mark_camera_series);
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(ids(&h, "component").len(), 3);
    press(&mut h, "Прибор");
    press(&mut h, "Камера");
    click(&mut h, origin + P2(4900., int - 8.));
    let last = *ids(&h, "component").last().unwrap();
    let Some(Element::Component(c)) = h.state().session.model.elements.get(last) else { panic!() };
    assert!(!c.params.contains_key("Mark"));
}

#[test]
fn focus_floor_boundary_direct_grip_gap_and_local_undo() {
    let mut h = app(&format!("{BOX}\nfloor {{}}"));
    let floor = ids(&h, "floor")[0];
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.state_mut().selection = vec![floor];
    h.set_size(vec2(903., 900.));
    h.run();
    check_floor_boundary(&mut h, |_, _| {});
}

fn check_floor_boundary(h: &mut Harness<BimApp>, shot: impl Fn(&mut Harness<BimApp>, &str)) {
    let floor = ids(h, "floor")[0];
    let before = h.state().session.model.clone();
    shot(h, "floor");
    let edit = h.get_by_role_and_label(Role::Button, "Редактировать контур");
    assert!(h.state().options_rect.contains_rect(edit.rect()));
    edit.click();
    h.run();
    shot(h, "edit");
    let lines = |h: &Harness<BimApp>| h.state().sketch.as_ref().unwrap().lines.clone();
    let initial = lines(h);
    assert_eq!(initial.len(), 4);
    assert_eq!(h.state().tool, Tool::Modify);
    let from = h.state().screen(P2(0., 0.));
    let to = h.state().screen(P2(900., 700.));
    h.hover_at(from);
    h.run();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.run();
    h.hover_at(to);
    h.run();
    shot(h, "drag");
    assert!(matches!(h.state().sketch.as_ref().unwrap().drag, Some(crate::sketch::Drag::Grip(_))));
    assert_eq!(lines(h), initial);
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run();
    assert_eq!(lines(h).iter().zip(&initial).filter(|(a, b)| a != b).count(), 2);
    assert_eq!(before, h.state().session.model);
    press(h, "Отменить");
    assert_eq!(lines(h), initial);
    click(h, P2(4000., 6000.));
    key(h, Key::Delete);
    shot(h, "deleted");
    assert_eq!(lines(h).len(), 3);
    press(h, "Применить");
    shot(h, "gap");
    assert!(h.state().status.text.contains("Контур не замкнут"), "{}", h.state().status.text);
    assert_eq!(h.state().sketch.as_ref().unwrap().wrong.len(), 2);
    let markers = h
        .output()
        .shapes
        .iter()
        .filter(|s| matches!(&s.shape, egui::Shape::Circle(c) if c.radius == 8. && c.stroke.color == crate::style::canvas_pal().error))
        .count();
    assert_eq!(markers, 2);
    press(h, "Отмена");
    assert!(h.state().sketch.is_none());
    assert_eq!(before, h.state().session.model);
    assert_eq!(h.state().selection, [floor]);
    press(h, "Редактировать контур");
    drag(h, P2(0., 0.), P2(900., 700.));
    press(h, "Применить");
    assert!(h.state().sketch.is_none(), "{}", h.state().status.text);
    shot(h, "applied");
    assert_ne!(before, h.state().session.model);
    assert_eq!(h.state().selection, [floor]);
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(before, h.state().session.model);
}

fn find_text(h: &mut Harness<BimApp>, query: &str) {
    h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    h.run();
    h.event(Event::Text(query.to_owned()));
    h.run();
}

#[test]
fn focus_find_column_hint_matches_the_active_tab_and_custom_binding() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    for (tab, expected) in [(crate::Tab::Structure, "Structural Column"), (crate::Tab::Architecture, "Column")] {
        h.state_mut().tab = tab;
        let listed: Vec<_> =
            h.state().find_matches("Column").into_iter().filter_map(|(_, key, f)| (key == Some("CL")).then_some(f)).collect();
        assert_eq!(listed, [crate::find::Found::Action(expected)]);
    }
    h.state_mut().custom_shortcuts.insert("CL".to_string(), "Door".to_string());
    assert!(h.state().find_matches("Column").iter().all(|(_, key, _)| key.is_none()));
    assert_eq!(h.state().find_matches("Door")[0].1, Some("CL"));
}

#[test]
fn focus_find_russian_actions_share_shortcuts_and_select_with_arrows() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.state_mut().custom_shortcuts.insert("ZZ".into(), "Wall".into());
    h.run();
    let missing: Vec<_> =
        crate::shortcuts::ACTIONS.iter().filter(|a| crate::lang::translated_in(crate::lang::Lang::Russian, a).is_none()).collect();
    assert!(missing.is_empty(), "{missing:?}");
    find_text(&mut h, "стен");
    assert!(painted_text(&h).iter().any(|s| s == "Стена по грани"));
    assert!(painted_text(&h).iter().any(|s| s == "Ctrl+ZZ · Enter"));
    key(&mut h, Key::ArrowDown);
    assert!(painted_text(&h).iter().any(|s| s == "Ctrl+ZZ"));
    key(&mut h, Key::ArrowUp);
    assert!(painted_text(&h).iter().any(|s| s == "Ctrl+ZZ · Enter"));
    key(&mut h, Key::ArrowDown);
    h.event(Event::Text("а".into()));
    h.run();
    assert!(painted_text(&h).iter().any(|s| s == "Ctrl+ZZ · Enter"));
    key(&mut h, Key::Escape);
    find_text(&mut h, "колонн");
    key(&mut h, Key::ArrowDown);
    key(&mut h, Key::Enter);
    assert_eq!(h.state().tool, Tool::Stand("structuralcolumn"));
    assert!(h.state().find.is_none());
    for query in ["трасса", "кабель", "wire"] {
        assert!(h.state().find_matches(query).iter().any(|(name, _, f)| name == "Трасса" && *f == crate::find::Found::Action("Wire")));
    }
}

#[test]
#[ignore]
fn focus_find_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    let mut h = focus_render_plan(BOX);
    for (theme, name) in [(egui::ThemePreference::Dark, "dark"), (egui::ThemePreference::Light, "light")] {
        h.state_mut().theme_wanted = Some(theme);
        h.run();
        find_text(&mut h, "стен");
        desktop_key(&mut h, Key::ArrowDown);
        h.render().unwrap().save(out.join(format!("{name}.png"))).unwrap();
        key(&mut h, Key::Escape);
    }
    h.set_size(vec2(602., 400.));
    h.run();
    h.render().unwrap().save(out.join("short-plan.png")).unwrap();
    find_text(&mut h, "а");
    for _ in 0..11 {
        desktop_key(&mut h, Key::ArrowDown);
    }
    h.render().unwrap().save(out.join("short.png")).unwrap();
}

#[test]
fn focus_find_ots_color_opens_the_project_swatch_in_russian() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 900.));
    h.run();
    let before = h.state().session.model.clone();
    h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    h.run();
    h.event(Event::Text("цвет".into()));
    h.step();
    assert!(painted_text(&h).iter().any(|s| s == "Системы и цвета"));
    h.run();
    h.query_all_by_role_and_label(Role::Button, "Системы и цвета")
        .find(|row| row.rect().center().x < h.state().options_rect.left())
        .unwrap()
        .click();
    h.run();
    h.get_by_label("Цвета систем проекта");
    let swatch = h.get_by_role_and_label(Role::ColorWell, "ОТС · Охранная сигнализация");
    assert!(swatch.rect().bottom() < h.get_by_role_and_label(Role::Button, "Применить").rect().top());
    swatch.click();
    h.run();
    assert!(egui::Popup::is_any_open(&h.ctx));
    key(&mut h, Key::Escape);
    if h.state().low_voltage_appearance.is_some() {
        press(&mut h, "Отмена");
    }
    assert!(h.state().low_voltage_appearance.is_none());
    assert_eq!(h.state().interface, crate::settings::Interface::Engineer);
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_schedule_row_opens_group_on_plan_without_revealing_hidden_wall() {
    let mut h = app(&format!(
        r#"{BOX}
schedule {{"name":"Стены по типу","category":"walls","fields":["Type",{{"name":"Count","total":true}}],"sort":["Type"],"grouped":true}}"#
    ));
    let walls = ids(&h, "wall");
    let level = h.state().plan_level().unwrap();
    let schedule = ids(&h, "schedule")[0];
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 900.));
    h.state_mut().run("graphics", json!({"view":level,"hide_elements":[walls[0]]})).unwrap();
    h.state_mut().open_sheet(Sheet::Table(schedule));
    h.run();
    let before = h.state().session.model.clone();
    let action = h.get_by_role_and_label(Role::Button, "На плане");
    assert!(h.state().view_rect.contains_rect(action.rect()));
    action.click();
    h.run();
    assert_eq!(h.state().sheet, Sheet::Plan(level));
    assert_eq!(h.state().selection, walls);
    h.get_by_label("Состав строки · 4");
    for id in &walls {
        let member = h.get_by_label_contains(&format!("№{id} · Стена")).rect();
        assert!(h.state().options_rect.contains_rect(member));
    }
    h.get_by_label_contains(&format!("№{} · Стена · Скрыт на плане", walls[0]));
    assert!(h.state().graphics_shown().elements[&gid(&h, walls[0])].hidden);
    assert_eq!(before, h.state().session.model);
    h.state_mut().selection.clear();
    h.run();
    assert!(h.query_by_label("Состав строки · 4").is_none());
}

#[test]
fn focus_schedule_row_explains_a_hidden_category_without_touching_the_plan() {
    let mut h = app(&format!("{BOX}\nroom {{\"point\":[2000,3000],\"name\":\"Архив\"}}"));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    let level = h.state().plan_level().unwrap();
    let room = ids(&h, "room")[0];
    h.state_mut().run("graphics", json!({"view":level,"hide":["room"]})).unwrap();
    h.state_mut().open_sheet(Sheet::Schedule("room"));
    h.run();
    let before = h.state().session.model.clone();
    press(&mut h, "На плане");
    assert_eq!(h.state().sheet, Sheet::Plan(level));
    assert_eq!(h.state().selection, [room]);
    h.get_by_label_contains("Скрыта категория");
    assert!(h.state().graphics_shown().hides("room"));
    assert_eq!(before, h.state().session.model);
}

#[test]
fn focus_viewport_scale_is_local_to_the_sheet_and_undoable() {
    let mut h = app(&format!(
        r#"{BOX}
sheet {{"name":"Планы"}}
place {{"sheet":"A101","view":"Level 1"}}"#
    ));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(1280., 800.));
    h.run();
    let plan = h.state().plan_key().unwrap();
    let sheet = ids(&h, "sheet")[0];
    let vp = ids(&h, "viewport")[0];
    let before = h.state().session.model.clone();
    let scale = bimcraft_core::graphics::scale_of(&before, plan);
    let at = field(&h, vp, "at");
    h.state_mut().open_sheet(Sheet::Paper(sheet));
    h.run();
    click(&mut h, P2(at[0].as_f64().unwrap(), at[1].as_f64().unwrap()));
    assert_eq!(h.state().selection, [vp]);
    let label = "Масштаб на листе (1 : n)";
    let input = h.get_by_role_and_label(Role::TextInput, label);
    assert!(h.state().options_rect.contains_rect(input.rect()));
    input.focus();
    h.run();
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.get_by_role_and_label(Role::TextInput, label).type_text("50");
    h.run();
    key(&mut h, Key::Enter);
    assert_eq!(field(&h, vp, "scale"), json!(50.0));
    assert_eq!(field(&h, vp, "follow_scale"), json!(false));
    assert_eq!(bimcraft_core::graphics::scale_of(&h.state().session.model, plan), scale);
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_sheet_review_finds_viewport_on_another_sheet_without_editing() {
    let mut h = app(&format!(
        r#"{BOX}
sheet {{"name":"Общие данные"}}
sheet {{"name":"Планы"}}
place {{"sheet":"A102","view":"Level 1","at":[110,150]}}"#
    ));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 900.));
    let sheets = ids(&h, "sheet");
    let vp = ids(&h, "viewport")[0];
    h.state_mut().open_sheet(Sheet::Paper(sheets[0]));
    h.run();
    press(&mut h, "Проверить комплект");
    h.get_by_label("Ошибок компоновки нет");
    h.state_mut().run("modify", json!({"id":vp,"at":[110,59]})).unwrap();
    h.run();
    assert!(h.query_by_label("Ошибок компоновки нет").is_none());
    let before = h.state().session.model.clone();
    let (target, reason) =
        bimcraft_core::sheet::check_layout_in(&before, sheets[1], bimcraft_core::language::Language::Russian).unwrap_err();
    assert_eq!(target, Some(vp));
    assert!(reason.starts_with("Лист A102, вид №"));
    press(&mut h, "Проверить комплект");
    press(&mut h, &reason);
    assert_eq!(h.state().sheet, Sheet::Paper(sheets[1]));
    assert_eq!(h.state().selection, [vp]);
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_extend_plan_starts_at_the_selected_end_and_height() {
    let mut h = app(r#"cable_carrier {"points":[[0,0],[3600,0]],"offset":2100,"type":"Tray 100 x 50","justify":"centre"}"#);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 900.));
    let before = h.state().session.model.clone();
    h.state_mut().selection = ids(&h, "cablecarrier");
    h.run();
    let action = h.get_by_label("Продолжить от конца").rect();
    assert!(h.state().options_rect.contains_rect(action));
    h.hover_at(action.center());
    h.run();
    h.get_by_label("Z 2100 мм · 0°");
    press(&mut h, "Продолжить от конца");
    assert_eq!(h.state().tool, Tool::Run("cablecarrier", Some(P2(3600., 0.))));
    assert_eq!(h.state().beam_offset, "2100 mm");
    key(&mut h, Key::Escape);
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_port_choice_starts_the_selected_connection_in_two_clicks() {
    let mut h = app(r#"@a = component {"family":"Fire Alarm Panel","at":[0,0]}
electrical_terminal {"device":"@a","name":"OUT","system":"sps"}
electrical_terminal {"device":"@a","name":"DC","system":"power"}"#);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 900.));
    let before = h.state().session.model.clone();
    h.state_mut().selection = ids(&h, "component");
    h.run();
    let port = h.get_by_label_contains("OUT   ·").rect();
    assert!(h.state().options_rect.contains_rect(port), "{port:?}");
    h.get_by_label_contains("OUT   ·").click();
    h.run();
    press(&mut h, "Проложить кабель от клеммы");
    assert_eq!(h.state().tee_source(), Some("sps"));
    key(&mut h, Key::Escape);
    assert!(h.state().wire_start_connection.is_none());
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_extend_plan_inherits_oblique_axis_until_the_first_new_point() {
    for (button, origin, sign) in [("Продолжить от конца", P2(4000., 2200.), 1.), ("Продолжить от начала", P2(1000., 1000.), -1.)]
    {
        let mut h = app(&format!(
            r#"{BOX}
cable_carrier {{"points":[[1000,1000],[4000,2200]],"offset":2100,"type":"Tray 100 x 50","justify":"centre"}}"#
        ));
        h.state_mut().use_desktop_settings(None);
        h.state_mut().lang = crate::lang::Lang::Russian;
        let before = h.state().session.model.clone();
        h.state_mut().selection = ids(&h, "cablecarrier");
        h.run();
        press(&mut h, button);
        let target = origin + P2(700., 280.) * sign;
        let cursor = target + P2(0., 15.);
        h.hover_at(h.state().screen(cursor));
        h.run();
        assert_eq!(before, h.state().session.model);
        click(&mut h, cursor);
        let spans = ids(&h, "cablecarrier");
        assert_eq!(spans.len(), 2, "{}", h.state().status.text);
        let m = &h.state().session.model;
        let geom = m.run_geom(m.elements.get(spans[1]).unwrap()).unwrap();
        assert_eq!(geom.a, [origin.0, origin.1, 2100.]);
        assert_eq!(geom.b[2], 2100.);
        let end = P2(geom.b[0], geom.b[1]);
        assert!(end.dist(target) < 12. && (end - origin).cross(P2(1., 0.4)).abs() < 0.01, "{end:?} vs {target:?}");
        key(&mut h, Key::Escape);
        h.state_mut().run("undo", json!({})).unwrap();
        assert_eq!(before, h.state().session.model);
    }
}

#[test]
fn focus_upper_camera_group_preserves_heights_and_excludes_two_locked_cameras() {
    let mut h = app(r#"level {"name":"Второй","elevation":3600}"#);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    let level = find(&h, |e| matches!(e,Element::Level(l) if l.name=="Второй"));
    h.state_mut().open_sheet(Sheet::Plan(level));
    h.run();
    press(&mut h, "Прибор");
    press(&mut h, "Камера");
    for i in 0..20 {
        h.state_mut().place_component(level, P2(500. * f64::from(i % 5), 500. * f64::from(i / 5)), false);
    }
    let cameras = ids(&h, "component");
    assert_eq!(cameras.len(), 20);
    let first = cameras[0];
    h.state_mut().session.execute("parameter", &json!({"name":"Mark","kind":"text","categories":["component"]})).unwrap();
    h.state_mut().run("modify", json!({"id":first,"params":{"Mark":"К-07"}})).unwrap();
    h.state_mut().run("pin", json!({"ids":&cameras[18..]})).unwrap();
    h.state_mut().set_tool(Tool::Modify);
    h.state_mut().selection = vec![first];
    h.run();
    type_into(&mut h, "Высота от этажа", "2,8 м");
    h.get_by_label("Z  6400 мм");
    key(&mut h, Key::Enter);
    let before = h.state().session.model.clone();
    h.state_mut().selection = cameras.clone();
    h.run();
    h.get_by_label("Доступно для правки 18 · Закреплено 2");
    type_into(&mut h, "ΔZ", "100");
    key(&mut h, Key::Enter);
    for (i, id) in cameras.into_iter().enumerate() {
        let Some(Element::Component(c)) = h.state().session.model.elements.get(id) else { panic!() };
        assert_eq!(
            c.offset,
            if i == 0 {
                200.
            } else if i < 18 {
                100.
            } else {
                0.
            }
        );
        assert_eq!(c.level, before.guid(level));
    }
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(before, h.state().session.model);
}

#[test]
fn focus_find_returns_to_unfinished_camera_height() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.run();
    press(&mut h, "Прибор");
    press(&mut h, "Камера");
    let level = h.state().plan_level().unwrap();
    h.state_mut().place_component(level, P2(2000., 1500.), false);
    h.state_mut().set_tool(Tool::Modify);
    h.state_mut().selection = ids(&h, "component");
    h.run();
    let before = h.state().session.model.clone();
    let label = "Высота от этажа";
    type_into(&mut h, label, "2,");
    desktop_key(&mut h, Key::F6);
    assert!(h.get_by_role_and_label(Role::TextInput, label).is_focused());
    h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    h.run();
    assert!(h.state().find.is_some());
    key(&mut h, Key::Escape);
    assert!(h.state().find.is_none());
    assert_eq!(h.state().session.model, before);
    assert_eq!(h.get_by_role_and_label(Role::TextInput, label).value().as_deref(), Some("2,"));
    h.event(Event::Text("8 м".into()));
    h.run();
    h.get_by_label("Z  2800 мм");
    key(&mut h, Key::Escape);
    assert_eq!(h.state().session.model, before);
}

#[test]
#[ignore = "real architectural copy with a door over the room point"]
fn focus_architecture_room_candidate_is_reachable_in_one_tab_cycle() {
    let src = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_PROJECT").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(src.file_name().unwrap());
    std::fs::copy(src.as_path(), &path).unwrap();
    let mut h = app("");
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_room_candidate(&mut h, &path, None);
}

#[test]
#[ignore = "render the door and room on a temporary copy"]
fn focus_ios5_dark_room_candidate_narrow_visual() {
    let src = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_PROJECT").unwrap());
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(src.file_name().unwrap());
    std::fs::copy(&src, &path).unwrap();
    let mut h = focus_render_plan("");
    narrow_large_text(&mut h);
    check_room_candidate(&mut h, &path, Some(&out));
}

fn check_room_candidate(h: &mut Harness<BimApp>, path: &std::path::Path, out: Option<&std::path::Path>) {
    assert!(h.state_mut().open_path(path));
    h.run();
    let before = h.state().session.model.clone();
    let room = find(h, |e| matches!(e,Element::Room(r) if r.number=="27"));
    let Some(Element::Room(r)) = before.elements.get(room) else { panic!() };
    let point = r.point;
    h.hover_at(h.state().screen(point));
    h.run();
    let (first, _, count) = h.state().canvas.pick_position().expect("candidates at room 27");
    assert!(matches!(before.elements.get(first), Some(Element::Door(_))));
    parameters_key(h);
    assert!(h.get_by_label("План этажа").is_focused());
    desktop_key(h, Key::F6);
    assert!(!h.ctx.egui_wants_keyboard_input() && !h.state().focus_room_labels);
    let mut seen = std::collections::BTreeSet::new();
    for index in 1..=count {
        let (id, n, total) = h.state().canvas.pick_position().unwrap();
        assert_eq!((n, total), (index, count));
        assert!(seen.insert(id));
        let prefix = format!("Tab  {index}/{count} ·");
        let line = painted_text(h)
            .into_iter()
            .find(|s| s.starts_with(&prefix))
            .unwrap_or_else(|| panic!("{prefix} {:?}", painted_text(h).into_iter().filter(|s| s.contains("Tab")).collect::<Vec<_>>()));
        visible_text(h, &line);
        if id == room {
            break;
        }
        desktop_key(h, Key::Tab);
    }
    assert!(seen.contains(&room), "{room} missing from {seen:?}");
    h.get_by_label_contains("Помещение 27 ·");
    if let Some(dir) = out {
        assert!(h.output().shapes.iter().any(|s| matches!(&s.shape,egui::Shape::Text(t)
            if t.galley.text().contains("Помещение 27 ·") && !t.galley.elided
                && s.clip_rect.contains_rect(egui::Rect::from_min_size(t.pos,t.galley.size())))));
        h.render().unwrap().save(dir.join("candidate.png")).unwrap();
    }

    click(h, point);
    assert_eq!(h.state().selection, [room]);
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("room.png")).unwrap();
    }
    assert_eq!(h.state().session.model, before);
}

/// Time the CPU side of egui through the first matching frame, without GPU presentation.
#[test]
#[ignore = "100 warmed input samples, run separately without other tests"]
fn focus_frame_timing_on_plan() {
    use std::time::Instant;
    fn report(name: &str, samples: &[f64]) {
        let mut warm = samples[6..].to_vec();
        assert_eq!(warm.len(), 100);
        warm.sort_by(f64::total_cmp);
        println!(
            "{name} (ms) first={:.2} median={:.2} p95={:.2} max={:.2} above100={:?}",
            samples[0],
            (warm[49] + warm[50]) / 2.,
            warm[94],
            warm[99],
            warm.iter().filter(|&&t| t > 100.).collect::<Vec<_>>()
        );
        println!("samples={samples:.2?}");
    }
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    let temp = tempfile::tempdir().unwrap();
    if let Some(src) = std::env::var_os("BIMCRAFT_TEST_PROJECT") {
        let path = temp.path().join("timing.bimc");
        std::fs::copy(src, &path).unwrap();
        assert!(h.state_mut().open_path(&path));
    }
    h.run();
    let before = h.state().session.model.clone();
    let mut search = Vec::new();
    let mut tab = Vec::new();
    let at = if let Some(p) = before.elements.values().find_map(|e| match e {
        Element::Room(r) if r.number == "27" => Some(r.point),
        _ => None,
    }) {
        p
    } else {
        P2(0., 0.)
    };
    println!(
        "sheet={:?} elements={} window={:?} ppp={}",
        h.state().sheet,
        before.elements.iter().count(),
        h.ctx.content_rect(),
        h.ctx.pixels_per_point()
    );
    for _ in 0..106 {
        h.hover_at(h.state().screen(at));
        h.run();
        if let Some((_, index, count)) = h.state().canvas.pick_position() {
            let expected = format!("Tab  {}/{} ·", index % count + 1, count);
            h.key_press(Key::Tab);
            let start = Instant::now();
            h.step();
            let elapsed = start.elapsed();
            assert!(painted_text(&h).iter().any(|s| s.contains(&expected)), "{expected}");
            tab.push(elapsed.as_secs_f64() * 1000.);
        }
        h.key_press_modifiers(Modifiers::COMMAND, Key::K);
        h.run();
        h.event(Event::Text("цвет".into()));
        let start = Instant::now();
        h.step();
        let elapsed = start.elapsed();
        assert!(painted_text(&h).iter().any(|s| s == "Системы и цвета"));
        search.push(elapsed.as_secs_f64() * 1000.);
        key(&mut h, Key::Escape);
    }
    report("search", &search);
    if !tab.is_empty() {
        report("Tab", &tab);
    }
    assert_eq!(before, h.state().session.model);
}

#[test]
#[ignore = "render Focus at the reference display scales"]
fn focus_scaled_palette_views() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    let mut h = focus_render_plan(BOX);
    press(&mut h, "Прибор");
    press(&mut h, "Камера");
    for (w, hgt) in [(903, 900), (1280, 800), (1920, 1080)] {
        for percent in [100, 125, 150] {
            let scale = percent as f32 / 100.;
            h.set_pixels_per_point(scale);
            h.run();
            h.set_size(vec2(w as f32, hgt as f32) / scale);
            h.run();
            let field = h.get_by_role_and_label(Role::TextInput, "Высота от этажа").rect();
            let mount = h.get_by_label("Привязка к стене стороной крепления").rect();
            println!(
                "{w}x{hgt} {percent} logical={:?} ppp={} view={:?} options={:?} field={field:?} mount={mount:?}",
                h.ctx.content_rect(),
                h.ctx.pixels_per_point(),
                h.state().view_rect,
                h.state().options_rect
            );
            assert!((h.ctx.content_rect().width() * scale - w as f32).abs() < 1.);
            assert!((h.ctx.content_rect().height() * scale - hgt as f32).abs() < 1.);
            assert!((h.ctx.pixels_per_point() - scale).abs() < 0.001);
            let bounds = h.state().options_rect.expand(1.);
            assert!(bounds.contains_rect(field) && bounds.contains_rect(mount));
            let row = ["Прибор", "Трасса", "КНС", "Труба", "Трубопровод"].map(|name| h.get_by_role_and_label(Role::Button, name).rect());
            assert!(row.iter().all(|r| r.top() == row[0].top() && r.bottom() < bounds.top() && h.ctx.content_rect().contains_rect(*r)));
            h.render().unwrap().save(out.join(format!("camera-{w}-{percent}.png"))).unwrap();
        }
    }
}

#[test]
fn focus_narrow_palette_preserves_view_and_camera_height() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(602., 600.));
    h.run();
    press(&mut h, "Прибор");
    press(&mut h, "Камера");
    let key = h.state().plan_key().unwrap();
    let origin = h.state().canvas.view(key).unwrap();
    let before = h.state().session.model.clone();
    type_into(&mut h, "Высота от этажа", "2,8 м");
    press(&mut h, "Свернуть панель инструментов");
    assert!(h.query_by_label("Стена").is_none());
    let p = P2(2000., 1500.);
    h.hover_at(h.state().screen(p));
    h.run();
    assert!(painted_text(&h).iter().any(|v| v == "H 2800 мм"), "{:?}", painted_text(&h));
    press(&mut h, "Развернуть панель инструментов");
    let back = h.state().canvas.view(key).unwrap();
    assert_eq!((origin.cx, origin.cy, origin.scale), (back.cx, back.cy, back.scale));
    assert_eq!(before, h.state().session.model);
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Высота от этажа").value().as_deref(), Some("2800 мм"));
    click(&mut h, p);
    assert!(h.query_by_label("Стена").is_none());
    assert_ne!(before, h.state().session.model);
    press(&mut h, "Развернуть панель инструментов");
    press(&mut h, "Стена");
    press(&mut h, "Прямоугольник");
    let offset = h.get_by_role_and_label(Role::TextInput, "Смещение:").rect();
    assert!(h.state().options_rect.expand(1.).contains_rect(offset), "{:?} {offset:?}", h.state().options_rect);
    type_into(&mut h, "Смещение:", "150 мм");
    press(&mut h, "Свернуть панель инструментов");
    h.hover_at(h.state().screen(p));
    h.run();
    assert!(painted_text(&h).iter().any(|v| v == "Смещение: 150 мм"), "{:?}", painted_text(&h));
}

#[test]
fn focus_wall_length_keeps_russian_input_and_offsets_the_drawn_wall() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.run();
    press(&mut h, "Стена");
    let before = walls(&h);
    for (text, expected) in [("150 mm", 150.), ("-15 см", -150.), ("150 мм", 150.), ("0,15 м", 150.)] {
        type_into(&mut h, "Смещение:", text);
        assert_eq!(h.get_by_role_and_label(Role::TextInput, "Смещение:").value().as_deref(), Some(text));
        assert_eq!(h.state().options_error(), None);
        assert_eq!(h.state().draw_options().offset, expected);
    }
    click(&mut h, P2(2000., 2000.));
    click(&mut h, P2(5000., 2000.));
    let after = walls(&h);
    assert_eq!(after.len(), before.len() + 1);
    assert!(after.contains(&(P2(2000., 2150.), P2(5000., 2150.))), "{after:?}");
    key(&mut h, Key::Escape);
    press(&mut h, "Отменить");
    assert_eq!(walls(&h), before);
}

#[test]
fn focus_wall_length_rejects_incomplete_offset_and_reads_radius() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.run();
    press(&mut h, "Стена");
    press(&mut h, "Окружность");
    press(&mut h, "Радиус:");
    type_role(&mut h, Role::TextInput, "Радиус", "0,6 м");
    assert_eq!(h.state().draw_options().radius, Some(600.));
    let before = h.state().session.model.clone();
    type_into(&mut h, "Смещение:", "-");
    assert!(h.state().options_error().is_some());
    click(&mut h, P2(3000., 3000.));
    assert_eq!(h.state().session.model, before);
    type_into(&mut h, "Смещение:", "-10 см");
    assert_eq!(h.state().options_error(), None);
    assert_eq!(h.state().draw_options().offset, -100.);
    click(&mut h, P2(3000., 3000.));
    assert_ne!(h.state().session.model, before);
}

#[test]
fn focus_a1_wall_length_and_window_facing_preserve_the_host_and_offset() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.run();
    let before = walls(&h);
    press(&mut h, "Стена");
    click(&mut h, P2(1000., 2000.));
    hover(&mut h, P2(4500., 2000.));
    h.event(Event::Text("4,2 м".into()));
    h.run();
    key(&mut h, Key::Enter);
    key(&mut h, Key::Escape);
    assert_eq!(walls(&h).len(), before.len() + 1, "{:?}", walls(&h));
    let wall = find(&h, |e| matches!(e,Element::Wall(w) if w.start==P2(1000.,2000.) && w.end == P2(5200.,2000.)));
    press(&mut h, "Окно");
    click(&mut h, P2(2500., 2000.));
    key(&mut h, Key::Escape);
    let window = ids(&h, "window")[0];
    click(&mut h, P2(2500., 2000.));
    assert_eq!(h.state().selection, [window]);
    h.get_by_label("Временный размер 1500").click();
    h.run();
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.event(Event::Text("90 см".into()));
    h.run();
    key(&mut h, Key::Enter);
    assert_eq!(field(&h, window, "offset"), json!(900.));
    let sill = field(&h, window, "sill");
    for size in [vec2(903., 900.), vec2(853., 533.), vec2(602., 600.), vec2(1280., 800.)] {
        h.set_size(size);
        h.run();
        let flip = h.get_by_role_and_label(Role::CheckBox, "Развернуть лицевой стороной").rect();
        assert!(h.state().options_rect.expand(1.).contains_rect(flip), "{size:?} {:?} {flip:?}", h.state().options_rect);
    }
    h.get_by_role_and_label(Role::CheckBox, "Развернуть лицевой стороной").click();
    h.run();
    for (command, expected) in [(None, true), (Some("Отменить"), false), (Some("Повторить"), true)] {
        if let Some(action) = command {
            press(&mut h, action);
        }
        assert_eq!(field(&h, window, "flip_facing"), json!(expected));
        assert_eq!(field(&h, window, "host"), json!(wall));
        assert_eq!(field(&h, window, "offset"), json!(900.));
        assert_eq!(field(&h, window, "sill"), sill);
        assert_eq!(walls(&h).len(), before.len() + 1);
    }
}

pub(super) fn focus_render_plan(script: &str) -> Harness<'static, BimApp> {
    let mut session = Session::new();
    session.script(script).unwrap();
    let mut state = BimApp::new(session);
    state.use_desktop_settings(None);
    state.lang = crate::lang::Lang::Russian;
    let mut h = Harness::builder()
        .with_size([1280., 800.])
        .with_step_dt(0.25)
        .with_max_steps(32)
        .renderer(egui_kittest::wgpu::WgpuTestRenderer::new())
        .build_ui_state(|ui, state: &mut BimApp| state.show(ui), state);
    h.run();
    h
}

fn beam_script() -> String {
    format!(
        r#"{BOX}
beam {{"points":[[1000,1000],[5000,1000]],"offset":2800,"end_offset":3100,"type":"Beam 150 x 400"}}
beam {{"points":[[1000,2500],[5000,2500]],"offset":3300,"end_offset":3050,"type":"Beam 150 x 400"}}
beam {{"points":[[1000,4000],[5000,4000]],"offset":3000,"type":"Beam 150 x 400"}}"#
    )
}

fn focus_beam_plan() -> Harness<'static, BimApp> {
    let mut h = app(&beam_script());
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.run();
    h
}

#[test]
fn focus_k1_beam_group_moves_both_ends_then_changes_one_section() {
    let mut h = focus_beam_plan();
    let beams = ids(&h, "beam");
    let before = h.state().session.model.clone();
    click(&mut h, P2(3000., 1000.));
    click_with(&mut h, P2(3000., 2500.), Modifiers::COMMAND);
    click_with(&mut h, P2(3000., 4000.), Modifiers::COMMAND);
    assert_eq!(h.state().selection, beams);
    let panel = h.state().options_rect;
    assert!(panel.contains_rect(h.get_by_role_and_label(Role::TextInput, "ΔZ").rect()));
    h.get_by_label_contains("2800 мм … 3300 мм");
    press(&mut h, "Разные значения");
    h.get_by_label("Уровень 1 · 3300 мм → 3050 мм × 1");
    press(&mut h, "Разные значения");
    type_into(&mut h, "ΔZ", "+100 мм");
    h.get_by_label("2900 мм … 3400 мм");
    let apply = h.get_by_role_and_label(Role::Button, "Изменить 3");
    assert!(panel.contains_rect(apply.rect()), "{panel:?} {:?}", apply.rect());
    assert_eq!(h.state().session.model, before);
    apply.click();
    h.run();
    let moved = h.state().session.model.clone();
    for &id in &beams {
        let mut expected = before.run_of(id).unwrap().clone();
        expected.offset += 100.;
        expected.end_offset = expected.end_offset.map(|z| z + 100.);
        assert_eq!(moved.run_of(id).unwrap(), &expected);
    }
    key(&mut h, Key::Escape);
    click(&mut h, P2(3000., 1000.));
    assert_eq!(h.state().selection, [beams[0]]);
    press(&mut h, "Выбор типа");
    press(&mut h, "Стальная труба 150");
    let changed = h.state().session.model.clone();
    for &id in &beams {
        let mut expected = moved.run_of(id).unwrap().clone();
        if id == beams[0] {
            expected.type_name = "Steel Tube 150".into();
        }
        assert_eq!(changed.run_of(id).unwrap(), &expected);
    }
    for (action, model) in [("Отменить", &moved), ("Отменить", &before), ("Повторить", &moved), ("Повторить", &changed)]
    {
        press(&mut h, action);
        assert_eq!(&h.state().session.model, model);
    }
}

#[test]
fn focus_k1_pinned_and_mixed_selection_do_not_receive_the_shift() {
    let mut h = focus_beam_plan();
    let beams = ids(&h, "beam");
    h.state_mut().run("pin", json!({"ids":[beams[1]]})).unwrap();
    let before = h.state().session.model.clone();
    h.state_mut().selection = beams.clone();
    h.run();
    h.get_by_label("Доступно для правки 2 · Закреплено 1");
    type_into(&mut h, "ΔZ", "0,1 м");
    key(&mut h, Key::Escape);
    assert_eq!(h.state().session.model, before);
    type_into(&mut h, "ΔZ", "0,1 м");
    key(&mut h, Key::Enter);
    let after = &h.state().session.model;
    assert_eq!(after.run_of(beams[1]), before.run_of(beams[1]));
    assert_eq!(after.run_of(beams[2]).unwrap().offset, 3100.);
    let wall = ids(&h, "wall")[0];
    h.state_mut().selection.push(wall);
    h.run();
    assert!(h.query_by_label("ΔZ").is_none());
}

#[test]
fn focus_k1_section_preview_shows_axis_and_bottom_without_editing() {
    let mut h = focus_beam_plan();
    click(&mut h, P2(3000., 4000.));
    let before = h.state().session.model.clone();
    let panel = h.state().options_rect;
    let start = h.get_by_label("Начало · Z 3000 мм").rect();
    let end = h.get_by_label("Конец · Z 3000 мм").rect();
    assert!(panel.contains_rect(start) && panel.contains_rect(end));
    assert!(start.bottom() <= end.top() && start.height() < 25. && end.height() < 25.);
    for label in ["2800 мм", "2600 мм"] {
        assert_eq!(h.get_all_by_label(label).filter(|n| panel.contains_rect(n.rect())).count(), 2, "{label} {:?}", painted_text(&h));
    }
    press(&mut h, "Выбор типа");
    h.get_by_label("Стальная труба 150").hover();
    for _ in 0..5 {
        h.step();
    }
    let words = painted_text(&h);
    for label in ["2925 мм", "2850 мм", "При смене сечения проверьте опирание балки."] {
        assert!(words.iter().any(|v| v == label), "{label} {words:?}");
    }
    assert_eq!(h.state().session.model, before);
    key(&mut h, Key::Escape);
    assert_eq!(h.state().session.model, before);
}

#[test]
#[ignore = "render beam group and section comparison"]
fn focus_k1_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    let mut h = focus_render_plan(&beam_script());
    click(&mut h, P2(3000., 4000.));
    press(&mut h, "Выбор типа");
    h.get_by_label("Стальная труба 150").hover();
    for _ in 0..5 {
        h.step();
    }
    h.render().unwrap().save(out.join("section.png")).unwrap();
    key(&mut h, Key::Escape);
    click(&mut h, P2(3000., 1000.));
    click_with(&mut h, P2(3000., 2500.), Modifiers::COMMAND);
    click_with(&mut h, P2(3000., 4000.), Modifiers::COMMAND);
    type_into(&mut h, "ΔZ", "+100 мм");
    h.render().unwrap().save(out.join("group.png")).unwrap();
}

#[test]
fn focus_a2_crossing_can_be_repaired_by_dragging_one_vertex() {
    let mut h = app(&format!(
        r#"{BOX}
floor {{"boundary":[[1500,1500],[6500,1500],[6500,4500],[1500,4500]]}}"#
    ));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    let floor = ids(&h, "floor")[0];
    h.state_mut().selection = vec![floor];
    h.run();
    let before = h.state().session.model.clone();
    press(&mut h, "Редактировать контур");
    let initial = h.state().sketch.as_ref().unwrap().lines.clone();
    let wrong = P2(7200., 3000.);
    drag(&mut h, P2(1500., 1500.), wrong);
    press(&mut h, "Применить");
    assert_eq!(h.state().session.model, before);
    let sk = h.state().sketch.as_ref().unwrap();
    assert_eq!(sk.wrong.len(), 2, "{}", h.state().status.text);
    assert!(h.state().status.text.contains("пересечений"), "{}", h.state().status.text);
    let message = h.get_by_label_contains("Найдено пересечений").rect();
    assert!(h.state().options_rect.expand(1.).contains_rect(message), "{message:?} {:?}", h.state().options_rect);
    let crossing = h.state().screen(P2(6500., 3000. + 1500. * 700. / 5700.));
    let marker = |h: &Harness<BimApp>| {
        h.output().shapes.iter().any(|s| {
            let egui::Shape::Path(path) = &s.shape else { return false };
            path.closed
                && path.points.len() == 4
                && path.stroke.width == 2.
                && path.points[0].distance(path.points[2]) == 18.
                && path.points[0].lerp(path.points[2], 0.5).distance(crossing) < 2.
        })
    };
    assert!(marker(&h));
    h.hover_at(h.state().screen(P2(6500., 2500.)));
    h.run();
    let red_edges = h
        .output()
        .shapes
        .iter()
        .filter(|s| {
            let egui::Shape::Path(path) = &s.shape else { return false };
            path.stroke.width == 3.
                && matches!(path.stroke.color,egui::epaint::ColorMode::Solid(color) if color==crate::style::canvas_pal().error)
        })
        .count();
    assert_eq!(red_edges, 2);
    press(&mut h, "Отменить");
    assert!(!marker(&h) && !h.state().status.error);
    assert_eq!(h.state().sketch.as_ref().unwrap().lines, initial);
    drag(&mut h, P2(1500., 1500.), wrong);
    press(&mut h, "Применить");
    press(&mut h, "Закрыть сообщение");
    assert!(marker(&h) && h.state().status.text.is_empty());
    drag(&mut h, wrong, P2(2100., 1800.));
    let sk = h.state().sketch.as_ref().unwrap();
    assert!(sk.wrong.is_empty() && !marker(&h));
    assert_eq!(sk.lines.iter().zip(&initial).filter(|(a, b)| a != b).count(), 2);
    press(&mut h, "Применить");
    assert!(h.state().sketch.is_none(), "{}", h.state().status.text);
    let fixed = h.state().session.model.clone();
    assert_ne!(fixed, before);
    press(&mut h, "Отменить");
    assert_eq!(h.state().session.model, before);
    press(&mut h, "Повторить");
    assert_eq!(h.state().session.model, fixed);
}

#[test]
fn focus_a2_plan_caption_and_name_keep_sheet_and_room_schedule() {
    use bimcraft_core::{model::Model, render, schedule, sheet};
    let mut h = app(&format!(
        r#"{BOX}
room {{"point":[1000,1000],"number":"17","name":"Архив"}}
sheet {{"name":"Планы"}}
place {{"sheet":"A101","view":"Level 1"}}"#
    ));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.run();
    let id = ids(&h, "room")[0];
    let page = ids(&h, "sheet")[0];
    let sheet_image = |m: &Model| render::png(&sheet::draw(m, page).unwrap()).unwrap();
    let rows = |m: &Model| schedule::table(m, &schedule::standard(m, "room").1).unwrap().rows;
    let before = h.state().session.model.clone();
    let table = rows(&before);
    assert_eq!(table.len(), 1);
    let image = sheet_image(&before);
    let view = render::plan_fit(&before, 100000, 640, 480, false);
    let plan = |m: &Model| render::png(&render::draw(m, 100000, view)).unwrap();
    drag(&mut h, P2(4000., 3000.), P2(5000., 3500.));
    let moved = h.state().session.model.clone();
    let Some(Element::Room(r)) = moved.elements.get(id) else { panic!() };
    assert!(r.caption_at.unwrap().dist(P2(5000., 3500.)) < 10.);
    assert_eq!(r.point, P2(1000., 1000.));
    assert_eq!(rows(&moved), table);
    assert!(plan(&moved) != plan(&before));
    assert!(sheet_image(&moved) == image, "drag changed the sheet");
    press(&mut h, "Подписи помещений");
    press(&mut h, "План этажа");
    press(&mut h, "Только номер");
    let hidden = h.state().session.model.clone();
    assert_eq!(hidden.low_voltage_graphics.room_labels.plan, bimcraft_core::low_voltage::systems::RoomLabel::Number);
    let (saved, _) = Model::read(&hidden.to_json().unwrap()).unwrap();
    assert_eq!(rows(&saved), table);
    assert!(plan(&saved) != plan(&moved));
    assert!(sheet_image(&saved) == image, "plan label mode changed the sheet");
    for (action, model) in [("Отменить", &moved), ("Отменить", &before), ("Повторить", &moved), ("Повторить", &hidden)]
    {
        press(&mut h, action);
        assert_eq!(&h.state().session.model, model);
    }
}

#[test]
fn focus_a2_plan_drag_preserves_projected_room_label() {
    use bimcraft_core::{render, sheet};
    let mut h = app(&format!(
        r#"{BOX}
room {{"point":[1000,1000],"number":"17","name":"Архив"}}
sheet {{"name":"Проекция"}}
place {{"sheet":"A101","view":"{{3D}}","at":[300,150],"scale":200}}"#
    ));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.run();
    let page = ids(&h, "sheet")[0];
    let image = |h: &Harness<BimApp>| render::png(&sheet::draw(&h.state().session.model, page).unwrap()).unwrap();
    let original = image(&h);
    drag(&mut h, P2(4000., 3000.), P2(5000., 3500.));
    let Some(Element::Room(room)) = h.state().session.model.elements.get(ids(&h, "room")[0]) else { panic!() };
    assert!(room.caption_at.is_some());
    assert!(original == image(&h));
    h.state_mut().run("low_voltage_graphics", json!({"room_labels":{"sheet":"hidden"}})).unwrap();
    assert!(original != image(&h), "check that the viewport actually contained a label");
}

#[test]
#[ignore = "render floor boundary correction"]
fn focus_a2_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    let mut h = focus_render_plan(&format!(
        r#"{BOX}
floor {{"boundary":[[1500,1500],[6500,1500],[6500,4500],[1500,4500]]}}"#
    ));
    let floor = ids(&h, "floor")[0];
    h.state_mut().selection = vec![floor];
    h.run();
    press(&mut h, "Редактировать контур");
    drag(&mut h, P2(1500., 1500.), P2(7200., 3000.));
    press(&mut h, "Применить");
    h.render().unwrap().save(out.join("crossing.png")).unwrap();
    drag(&mut h, P2(7200., 3000.), P2(2100., 1800.));
    h.hover_at(h.state().view_rect.center());
    h.run();
    h.render().unwrap().save(out.join("repaired.png")).unwrap();
}

fn check_i2(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    super::export::load_cables(h, out);
    h.state_mut().types.insert("wire", super::export::SPS_CABLE.into());
    press(h, "Прибор");
    press(h, "Приёмно-контрольный прибор");
    let panel = P2(4200., 2000.);
    click(h, panel);
    press(h, "Прибор");
    press(h, "Дымовой извещатель (ДИП)");
    let first = P2(1200., 2000.);
    let second = P2(2600., 3900.);
    click(h, first);
    click(h, second);
    key(h, Key::Escape);
    let dev = ids(h, "component");
    h.state_mut().chain = false;
    press(h, "Трасса");
    if !h.state().auto_ports {
        press(h, "Автомаршрут");
    }
    click(h, panel);
    h.get_by_label_contains("АЛС 1   ·").click();
    h.run();
    click(h, first);
    press(h, "Проложить кабель");
    let wire = ids(h, "wire")[0];
    let before = h.state().session.model.clone();
    click(h, second);
    let start = h.state().wire_start_connection;
    assert!(start.is_some());
    click(h, panel);
    let free = h.get_by_label_contains("АЛС 2   ·").rect();
    assert!(h.get_by_label_contains("АЛС 1   ·").accesskit_node().is_disabled());
    assert!(!h.get_by_label_contains("АЛС 2   ·").accesskit_node().is_disabled());
    assert!(h.get_all_by_label("Несовместим").count() >= 2);
    assert_eq!(before.run_of(wire).unwrap().type_name, super::export::SPS_CABLE);
    h.get_by_label_contains("Занят ·").click();
    h.run();
    assert_eq!(h.get_by_label_contains("АЛС 2   ·").rect(), free);
    let ends = [format!("#{} · АЛС 1", dev[0]), format!("#{} · АЛС", dev[1])];
    for end in &ends {
        assert!(h.state().view_rect.contains_rect(h.get_by_label_contains(end).rect()));
    }
    if let Some(path) = out {
        h.render().unwrap().save(path.join("occupied.png")).unwrap();
    }
    assert_eq!(h.state().wire_start_connection, start);
    h.get_by_label_contains("АЛС 2   ·").click();
    h.run();
    assert!(h.state().port_route_preview.is_some(), "{}", h.state().status.text);
    key(h, Key::Escape);
    assert_eq!(h.state().session.model, before);
    assert_eq!(h.state().wire_start_connection, start);
    key(h, Key::Escape);
    key(h, Key::Escape);
    press(h, "Системы");
    let search = h.get_all_by_role(Role::TextInput).find(|n| n.rect().left() < 100.).unwrap().rect();
    click_at(h, search.center());
    h.get_all_by_role(Role::TextInput).find(|n| n.rect() == search).unwrap().type_text(&format!("#{wire}"));
    h.run();
    h.get_by_label_contains(&format!("#{wire}  ")).click();
    h.run();
    assert_eq!(h.state().selection, vec![wire]);
    for end in &ends {
        assert!(h.state().options_rect.contains_rect(h.get_by_label_contains(end).rect()));
    }
    assert_eq!(h.state().session.model, before);
    if let Some(path) = out {
        h.render().unwrap().save(path.join("tree.png")).unwrap();
    }
}

#[test]
fn focus_i2_inspect_busy_preview_free_cancel_and_reopen_from_tree() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.run();
    check_i2(&mut h, None);
}

#[test]
#[ignore]
fn focus_i2_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_i2(&mut focus_render_plan(BOX), Some(&out));
}

const I3_PLAN: &str = "cable_carrier {\"points\":[[0,0],[10800,0]],\"offset\":1800,\"type\":\"Tray 100 x 50\"}\ncolumn {\"at\":[5400,0],\"type\":\"Round 300\"}";

fn check_i3(h: &mut Harness<BimApp>, partial: bool, out: Option<&std::path::Path>) {
    let host = ids(h, "cablecarrier")[0];
    for i in 0..3 {
        let mut p = json!({"in_carrier":host,"system":"sps"});
        if partial && i == 2 {
            p["exit"] = json!(1200);
        }
        h.state_mut().run("wire", p).unwrap();
    }
    h.state_mut().selection = vec![host];
    h.run();
    let before = h.state().session.model.clone();
    press(h, "Проверить коллизии КНС");
    press(h, "Предпросмотр обхода");
    type_role(h, Role::SpinButton, "Зазор, мм", "699");
    let labels = painted_text(h);
    assert!(labels.iter().any(|s| s.contains("10,800 м → 12,600 м")), "{labels:?}");
    let total = if partial { "Σ +3,600 м" } else { "Σ +5,400 м" };
    assert!(h.state().options_rect.contains_rect(h.get_by_label(total).rect()));
    assert_eq!(h.state().session.model, before);
    if let Some(path) = out {
        h.hover_at(h.state().view_rect.left_top() + vec2(40., 40.));
        h.run();
        assert!(h.state().options_rect.contains_rect(h.get_by_label("Применить правку").rect()));
        h.render().unwrap().save(path.join("bypass.png")).unwrap();
    }
    press(h, "Применить правку");
    let m = &h.state().session.model;
    let lengths: f64 = m.elements.values().filter(|e| matches!(e, Element::Wire(_))).map(|e| m.run_geom(e).unwrap().length()).sum();
    assert!((lengths - if partial { 26400. } else { 37800. }).abs() < 0.01, "{lengths}");
    let first_result = h.state().session.model.clone();
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model, before);
    if !partial {
        h.state_mut().run("redo", json!({})).unwrap();
        assert_eq!(h.state().session.model, first_result);
        let parts = ids(h, "cablecarrier");
        let bend = parts[1];
        let tail = *parts.last().unwrap();
        h.state_mut().selection = vec![bend, parts[2]];
        h.run();
        let r = h.state().session.model.run_of(bend).unwrap();
        let at = h.state().screen(P2((r.start.0 + r.end.0) / 2., (r.start.1 + r.end.1) / 2.));
        right_click_at(h, at);
        choose_item(h, "Закрепить");
        assert!(h.state().session.model.is_pinned(bend));
        assert!(h.state().session.model.is_pinned(parts[2]));
        h.state_mut().run("column", json!({"at":[8700,0],"type":"Round 300"})).unwrap();
        h.state_mut().selection = vec![tail];
        h.run();
        let fixed = h.state().session.model.clone();
        press(h, "Проверить коллизии КНС");
        press(h, "Предпросмотр обхода");
        press(h, "Применить правку");
        assert!(ids(h, "cablecarrier").len() > parts.len());
        for &id in &parts[1..3] {
            assert_eq!(h.state().session.model.elements.get(id), fixed.elements.get(id));
            assert!(h.state().session.model.is_pinned(id));
        }
        h.state_mut().run("undo", json!({})).unwrap();
        assert_eq!(h.state().session.model, fixed);
    }
}

#[test]
fn focus_i3_full_and_partial_bypass_match_committed_lengths() {
    for partial in [false, true] {
        let mut h = app(I3_PLAN);
        h.state_mut().use_desktop_settings(None);
        h.state_mut().lang = crate::lang::Lang::Russian;
        h.set_size(vec2(903., 900.));
        check_i3(&mut h, partial, None);
    }
}

#[test]
#[ignore]
fn focus_i3_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_i3(&mut focus_render_plan(I3_PLAN), false, Some(&out));
}

const I4_PLAN: &str = r#"
parameter {"name":"Mark","kind":"text","categories":["wire"]}
@panel = component {"family":"Fire Alarm Panel","at":[0,650]}
@dip = component {"family":"Smoke Detector","at":[5200,650]}
@a = wire {"points":[[100,-24],[5500,-24]],"offset":2400,"system":"sps"}
@b = wire {"points":[[3600,24],[800,24]],"offset":2400,"system":"sps"}
modify {"id":"@a.ids.0","params":{"Mark":"СПС-01"}}
modify {"id":"@b.ids.0","params":{"Mark":"СПС-02"}}
electrical_line {"source":"@panel","devices":["@dip"],"profile":"sps","segments":["@a.ids.0","@b.ids.0"]}
@host = cable_carrier {"points":[[0,0],[6000,0]],"offset":2400,"type":"Tray 100 x 50","system":"sps"}
modify {"id":"@host.ids.0","compartments":{"Левый":{"width":44,"depth":40,"offset":-24},"Правый":{"width":44,"depth":40,"offset":24}}}
"#;

fn check_i4(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    let tray = ids(h, "cablecarrier")[0];
    let wires = ids(h, "wire");
    h.state_mut().selection = vec![tray];
    h.run();
    let before = h.state().session.model.clone();
    press(h, "Проложить кабель в КНС");
    type_into(h, "Вход от начала КНС", "1,2 м");
    type_into(h, "Выход от начала КНС", "450 см");
    h.get_by_role_and_label(Role::ComboBox, "Отсек").click();
    h.run();
    press(h, "Левый");
    press(h, "Проложить кабель");
    let extra = ids(h, "wire")[2];
    assert_eq!(h.state().selection, vec![extra]);
    h.get_by_label_contains("Отсек · Левый");
    h.get_by_label_contains("Вход от начала КНС · 1,200 м");
    h.get_by_label_contains("Выход от начала КНС · 4,500 м");
    h.get_by_label("Вне кабельного журнала");
    press(h, "Выбрать КНС участка");
    let placed = h.state().session.model.clone();
    press(h, "Привязать существующий кабель");
    press(h, "СПС-01");
    let apply = "Привязать выбранные участки";
    assert!(h.get_by_label(apply).accesskit_node().is_disabled());
    let choose = |h: &mut Harness<BimApp>, id: Id, slot: &str| {
        h.get_by_role_and_label(Role::ComboBox, &format!("Кабель {id}")).click();
        h.run();
        press(h, slot);
    };
    choose(h, wires[0], "Правый");
    assert!(h.get_by_label(apply).accesskit_node().is_disabled());
    h.get_by_label("Кабель не помещается в выбранном отсеке.");
    choose(h, wires[0], "Левый");
    press(h, "Отмена");
    assert_eq!(h.state().session.model, placed);
    press(h, "Привязать существующий кабель");
    press(h, "СПС-01");
    choose(h, wires[0], "Левый");
    press(h, "СПС-02");
    choose(h, wires[1], "Правый");
    assert_eq!(h.state().session.model, placed);
    assert!(!h.get_by_label(apply).accesskit_node().is_disabled(), "{:?}", painted_text(h));
    if let Some(path) = out {
        h.render().unwrap().save(path.join("attachment.png")).unwrap();
    }
    press(h, apply);
    let journal = h.state_mut().session.execute("cable_journal", &json!({"scope":"project"})).unwrap();
    let rows = journal["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{journal}");
    let m = &h.state().session.model;
    for (i, (slot, mark, length)) in [("Левый", "СПС-01", 5400.), ("Правый", "СПС-02", 2800.)].into_iter().enumerate() {
        let wire = m.run_of(wires[i]).unwrap();
        assert_eq!(wire.carrier, Some(m.guid(tray)));
        assert_eq!(wire.compartment, slot);
        assert_eq!(wire.params["Mark"], mark);
        let row = rows.iter().find(|r| r["id"] == wires[i]).unwrap();
        assert_eq!(row["length"], length);
        assert_eq!(row["carrier_paths"][0]["carrier"], tray);
        assert_eq!(row["carrier_paths"][0]["meters"], length / 1000.);
    }
    h.get_by_label("Кабели · 3");
    h.get_by_label_contains("СПС-01 #");
    let second = format!("СПС-02 #{} · СПС · 2,800 м", wires[1]);
    press(h, &second);
    h.get_by_label_contains("Отсек · Правый");
    h.get_by_label_contains("Вход от начала КНС · 3,600 м");
    h.get_by_label_contains("Выход от начала КНС · 0,800 м");
    if let Some(path) = out {
        h.render().unwrap().save(path.join("reverse.png")).unwrap();
    }
    press(h, "Выбрать КНС участка");
    press(h, &format!("Кабель #{extra} · СПС · 3,300 м"));
    press(h, "Вне кабельного журнала");
    h.get_by_label("Вне кабельного журнала · 1");
    h.get_by_label(&format!("#{extra}"));
    for (id, mark) in wires.iter().zip(["СПС-01", "СПС-02"]) {
        h.get_by_label(&format!("#{id} {mark}"));
    }
    if let Some(path) = out {
        h.render().unwrap().save(path.join("network.png")).unwrap();
    }
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(h.state().session.model, placed);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_i4_divided_tray_preview_attach_journal_undo() {
    let mut h = app(I4_PLAN);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 900.));
    check_i4(&mut h, None);
}

#[test]
#[ignore]
fn focus_i4_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_i4(&mut focus_render_plan(I4_PLAN), Some(&out));
}

fn check_ios5_route(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    h.set_size(vec2(602., 600.));
    h.run();
    assert!(crate::style::dark_focus());
    let before = h.state().session.model.clone();
    let view = h.state().view_rect;
    for tool in ["Трасса", "КНС"] {
        press(h, tool);
        h.state_mut().beam_offset = "2400".into();
        h.state_mut().run_end_offset = "2800".into();
        click_at(h, view.left_center() + vec2(115., 0.));
        assert!(matches!(h.state().tool, Tool::Run(_, Some(_))));
        for pos in [view.left_top() + vec2(8., 8.), view.right_bottom() - vec2(8., 8.), view.center()] {
            h.hover_at(pos);
            h.run();
            let mut readings = Vec::new();
            for s in &h.output().shapes {
                if let egui::Shape::Text(text) = &s.shape {
                    let value = text.galley.text();
                    if value.starts_with("Длина на плане ·") || value.starts_with("Высота от этажа ·") {
                        let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                        assert!(view.contains_rect(rect), "{value} {rect:?} {view:?}");
                        readings.push(rect);
                    }
                }
            }
            assert_eq!(readings.len(), 2, "{:?}", painted_text(h));
            assert!(!readings[0].intersects(readings[1]));
            assert!(painted_text(h).iter().any(|s| s == "Высота от этажа · 2400 мм → 2800 мм"));
        }
        if let Some(dir) = out {
            h.render().unwrap().save(dir.join(format!("{tool}.png"))).unwrap();
        }
        key(h, Key::Escape);
        assert_eq!(h.state().session.model, before);
        press(h, "Развернуть панель инструментов");
    }
}

#[test]
fn focus_ios5_dark_route_readings_fit_the_plan_and_escape_preserves_model() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_ios5_route(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_route_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_ios5_route(&mut focus_render_plan(BOX), Some(&out));
}

const IOS5_STAMPS: &str = r#"title_block {"name":"СКС","texts":[{"at":[4,30],"text":"{CODE}"},{"at":[4,16],"text":"{SHEET_DRAFTER}"},{"at":[4,6],"text":"{SHEET_NUMBER}"}],"fields":[{"key":"CODE","label":"Обозначение","scope":"project","default":"0377-06.2026-ИОС5.ГЧ"},{"key":"SHEET_DRAFTER","label":"Разработал"}]}
sheet {"number":"66","name":"Структурная схема СКС","size":"A3","title_block":"СКС","fields":{"SHEET_NUMBER":"65"}}
sheet {"number":"67","name":"СКС. План первого этажа","size":"A3","title_block":"СКС"}
place {"sheet":"67","view":"Level 1","at":[160,145],"scale":100}"#;

fn check_ios5_stamp(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    let sheets = ids(h, "sheet");
    let (diagram, plan) = (sheets[0], sheets[1]);
    h.state_mut().open_sheet(Sheet::Paper(plan));
    h.run();
    let before = h.state().session.model.clone();
    let view = h.state().view_rect;
    assert!(crate::style::dark_focus());
    assert!(h.state().selection.is_empty());
    h.get_by_label("Лист 67 · A3");
    h.get_by_label("Обозначение · 0377-06.2026-ИОС5.ГЧ");
    assert!(h.query_by_role_and_label(Role::TextInput, "Обозначение").is_none());
    let link = "1 : 100 · Уровень 1";
    assert!(h.state().options_rect.contains_rect(h.get_by_label(link).rect()));
    press(h, link);
    assert_eq!(h.state().selection, ids(h, "viewport"));
    h.get_by_role_and_label(Role::TextInput, "Масштаб на листе (1 : n)");
    key(h, Key::Escape);
    assert_eq!(h.state().view_rect, view);
    assert_eq!(h.state().session.model, before);
    let field = h.get_by_role_and_label(Role::TextInput, "Разработал").rect();
    assert!(h.state().options_rect.contains_rect(field), "{field:?}");
    press(h, "Проверить комплект");
    h.get_by_label("Ошибок компоновки нет");
    h.get_by_label("Основные надписи и состав документов сверьте вручную.");
    assert_eq!(h.state().session.model, before);
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("review.png")).unwrap();
    }
    type_into(h, "Разработал", "Иванов");
    key(h, Key::Enter);
    assert_eq!(h.state().view_rect, view);
    let m = &h.state().session.model;
    assert_eq!(bimcraft_core::sheet::title_values(m, plan)["SHEET_DRAFTER"], "Иванов");
    assert_eq!(bimcraft_core::sheet::title_values(m, diagram)["SHEET_DRAFTER"], "");
    assert_eq!(m.title_values, before.title_values);
    assert!(h.query_by_label("Ошибок компоновки нет").is_none());
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("sheet.png")).unwrap();
    }
    h.state_mut().open_sheet(Sheet::Paper(diagram));
    h.run();
    h.get_by_label("Лист 66 · A3");
    h.get_by_label("Номер в основной надписи · 65");
    assert_eq!(bimcraft_core::sheet::title_values(&h.state().session.model, diagram)["SHEET_NUMBER"], "65");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("number.png")).unwrap();
    }
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Разработал").value().as_deref(), Some(""));
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_ios5_dark_sheet_fields_are_local_and_undoable() {
    let mut h = app(&format!("{BOX}\n{IOS5_STAMPS}"));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.run();
    check_ios5_stamp(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_sheet_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_ios5_stamp(&mut focus_render_plan(&format!("{BOX}\n{IOS5_STAMPS}")), Some(&out));
}

fn ios5_long_set() -> String {
    let mut script = BOX.to_string();
    for i in 1..=67 {
        script.push_str(&format!("\nsheet {{\"name\":\"План сети {i}\",\"number\":\"{}\",\"size\":\"A3\"}}", i + 65));
    }
    script
}

fn check_ios5_position(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    let sheets = ids(h, "sheet");
    let plan = sheets[66];
    let mut views = sheets.clone();
    views.insert(12, h.state().session.model.levels()[0].0);
    h.state_mut().session.execute("print_set", &serde_json::json!({"name":"ИОС5","views":views,"first_sheet":"66"})).unwrap();
    h.state_mut().open_sheet(Sheet::Paper(plan));
    h.run();
    assert!(crate::style::dark_focus());
    let original = h.state().session.model.clone();
    h.get_by_label("ИОС5 · 67 из 67");
    let input = h.get_by_role_and_label(Role::TextInput, "На место").rect();
    assert!(h.state().options_rect.contains_rect(input), "{input:?}");
    type_into(h, "На место", "68");
    h.get_by_label("Укажите место от 1 до 67");
    key(h, Key::Enter);
    assert_eq!(h.state().session.model, original);
    type_into(h, "На место", "5");
    h.get_by_label("Перед «План сети 5»");
    h.get_by_label("Переместить · лист 70");
    assert_eq!(h.state().session.model, original);
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("preview.png")).unwrap();
    }
    key(h, Key::Escape);
    assert!(h.query_by_label("Переместить · лист 70").is_none());
    assert_eq!(h.state().session.model, original);
    type_into(h, "На место", "5");
    key(h, Key::Enter);
    h.get_by_label("ИОС5 · 5 из 67");
    h.get_by_label("Лист 70 · A3");
    let m = &h.state().session.model;
    assert_eq!(h.state().sheet, Sheet::Paper(plan));
    let mut expected = sheets.clone();
    expected[4..].rotate_right(1);
    for (i, &id) in expected.iter().enumerate() {
        assert_eq!(m.sheet(id).unwrap().number, (66 + i).to_string());
    }
    expected.insert(12, views[12]);
    assert_eq!(m.print_sets["ИОС5"].views, expected.iter().map(|&id| m.guid(id)).collect::<Vec<_>>());
    let moved = m.clone();
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("moved.png")).unwrap();
    }
    type_into(h, "На место", "67");
    h.get_by_label("После «План сети 66»");
    press(h, "Переместить · лист 132");
    assert_eq!(h.state().session.model, original);
    press(h, "Отменить");
    assert_eq!(h.state().session.model, moved);
    press(h, "Отменить");
    assert_eq!(h.state().session.model, original);
    assert!(h.query_by_label("Переместить · лист 70").is_none());
}

#[test]
fn focus_ios5_dark_sheet_position_moves_only_sheets_in_one_undo() {
    let mut h = app(&ios5_long_set());
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.run();
    check_ios5_position(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_sheet_position_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_ios5_position(&mut focus_render_plan(&ios5_long_set()), Some(&out));
}

fn check_ios5_order(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    let sheets = ids(h, "sheet");
    let (diagram, plan) = (sheets[0], sheets[1]);
    let level = h.state().session.model.levels()[0].0;
    h.state_mut().session.execute("print_set", &serde_json::json!({"name":"ИОС5","views":[diagram,level,plan]})).unwrap();
    h.state_mut().open_sheet(Sheet::Paper(plan));
    h.run();
    assert!(crate::style::dark_focus());
    let original = h.state().session.model.clone();
    h.get_by_label("ИОС5 · 2 из 2");
    press(h, "Нумерация по порядку");
    h.get_by_label("Листы 66–67 · по порядку печати");
    press(h, "Включить автонумерацию");
    let numbered = h.state().session.model.clone();
    assert_eq!(bimcraft_core::sheet::title_values(&numbered, diagram)["SHEET_NUMBER"], "66");
    press(h, "Выше");
    h.get_by_label("ИОС5 · 1 из 2");
    h.get_by_label("Лист 66 · A3");
    assert_eq!(h.state().sheet, Sheet::Paper(plan));
    let m = &h.state().session.model;
    assert_eq!(m.sheet(plan).unwrap().number, "66");
    assert_eq!(m.sheet(diagram).unwrap().number, "67");
    assert_eq!(m.print_sets["ИОС5"].views, [m.guid(plan), original.print_sets["ИОС5"].views[1], m.guid(diagram)]);
    assert_eq!(bimcraft_core::sheet::title_values(m, diagram)["SHEET_NUMBER"], "67");
    assert_eq!(m.on_sheet(plan), original.on_sheet(plan));
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("order.png")).unwrap();
    }
    press(h, "Отменить");
    assert_eq!(h.state().session.model, numbered);
    press(h, "Отменить");
    assert_eq!(h.state().session.model, original);
}

#[test]
fn focus_ios5_dark_sheet_sort_crosses_ten_in_publication_order() {
    let mut h = app(&format!("{BOX}\nsheet {{\"number\":\"10\",\"name\":\"План\"}}\nsheet {{\"number\":\"9\",\"name\":\"Схема\"}}"));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.run();
    assert!(crate::style::dark_focus());
    let m = &h.state().session.model;
    let order = crate::export::sheets_by_number(m);
    assert_eq!(m.sheet(order[0]).unwrap().number, "9");
    assert_eq!(m.sheet(order[1]).unwrap().number, "10");
}

#[test]
fn focus_ios5_dark_sheet_new_set_defaults_to_automatic() {
    let mut h = app(&format!("{BOX}\n{IOS5_STAMPS}"));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    let sheets = ids(&h, "sheet");
    h.state_mut().name_set = Some(crate::printsets::NameSet { name: "ИОС5".into(), views: sheets, automatic: true, error: None });
    h.run();
    assert!(crate::style::dark_focus());
    h.get_by_label("Автонумерация листов · 66–67");
    press(&mut h, crate::lang::t("OK"));
    assert_eq!(h.state().session.model.print_sets["ИОС5"].first_sheet.as_deref(), Some("66"));
}

#[test]
fn focus_ios5_dark_sheet_order_changes_the_stamp_and_undo_restores_both() {
    let mut h = app(&format!("{BOX}\n{IOS5_STAMPS}"));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.run();
    check_ios5_order(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_sheet_order_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_ios5_order(&mut focus_render_plan(&format!("{BOX}\n{IOS5_STAMPS}")), Some(&out));
}

fn ios5_form3_script() -> String {
    format!(
        r#"{BOX}
project_info {{"name":"Учебный проект","building":"Учебный корпус","number":"Пример-ИОС5.ГЧ","status":"П","organization":"Проектная мастерская","author":"Иванов","issue_date":"14.12.26"}}
title_block {{"name":"СПДС · Форма 3"}}
duplicate_view {{"view":"Level 1","name":"План сети связи"}}
duplicate_view {{"view":"Level 1","name":"План оборудования"}}
sheet {{"name":"План сети связи","number":"Л-01"}}
place {{"sheet":"Л-01","view":"План сети связи","at":[160,145],"scale":100}}
sheet {{"name":"План оборудования","number":"Л-02"}}
place {{"sheet":"Л-02","view":"План оборудования","at":[160,145],"scale":100}}"#
    )
}

fn check_ios5_form3(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    h.set_size(vec2(1280., 800.));
    let [a, b]: [_; 2] = ids(h, "sheet").try_into().unwrap();
    h.state_mut().session.execute("print_set", &json!({"name":"ИОС5","views":[b,a],"first_sheet":"66"})).unwrap();
    h.state_mut().open_sheet(Sheet::Paper(a));
    h.run();
    assert!(crate::style::dark_focus());
    let before = h.state().session.model.clone();
    let apply = "Чертёж · Форма 3 СПДС";
    press(h, apply);
    let m = &h.state().session.model;
    assert_eq!(m.sheet(a).unwrap().title_block, "СПДС · Форма 3 (2)");
    assert!(m.sheet(b).unwrap().title_block.is_empty());
    assert_eq!(m.title_blocks["СПДС · Форма 3"], before.title_blocks["СПДС · Форма 3"]);
    assert_eq!(m.on_sheet(a), before.on_sheet(a));
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
    press(h, apply);
    h.state_mut().open_sheet(Sheet::Paper(b));
    h.run();
    press(h, apply);
    h.get_by_label("Лист 66 · Листов 2");
    assert_eq!(h.state().session.model.title_blocks.len(), 2);
    h.state_mut().open_sheet(Sheet::Paper(a));
    h.run();
    press(h, "Выше");
    h.get_by_label("Лист 66 · Листов 2");
    let m = &h.state().session.model;
    assert_eq!(bimcraft_core::sheet::title_values(m, a)["SHEET_NUMBER"], "66");
    assert_eq!(bimcraft_core::sheet::title_values(m, b)["SHEET_NUMBER"], "67");
    assert_eq!(bimcraft_core::sheet::title_values(m, b)["SHEET_COUNT"], "");
    let picker = h.get_by_role_and_label(Role::ComboBox, "Основная надпись").rect();
    assert!(h.state().options_rect.contains_rect(picker), "{picker:?}");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("form3.png")).unwrap();
        h.state_mut()
            .session
            .execute("export", &json!({"format":"pdf","print_set":"ИОС5","path":dir.join("form3.pdf"),"overwrite":true}))
            .unwrap();
    }
}

#[test]
fn focus_ios5_dark_form3_apply_undo_and_reorder() {
    let mut h = app(&ios5_form3_script());
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_ios5_form3(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_form3_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_ios5_form3(&mut focus_render_plan(&ios5_form3_script()), Some(&out));
}

fn ios5_long_script() -> String {
    format!(
        r#"{}
sheet {{"number":"К-09","name":"Вне документа"}}
sheet {{"number":"К-10","name":"Произвольный шаблон","title_block":"СПДС · Форма 3"}}"#,
        ios5_form3_script()
            .replace(
                "Учебный проект",
                "Реконструкция комплекса зданий образовательного центра с устройством наружных и внутренних сетей связи"
            )
            .replace("Учебный корпус", "Учебный корпус с помещениями дополнительного образования")
            .replace("Проектная мастерская", "Проектная мастерская инженерных систем")
            .replace("План сети связи", "План размещения оборудования и прокладки кабелей системы видеонаблюдения первого этажа")
    )
}

fn check_ios5_long(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    use bimcraft_core::sheet::title_values;
    h.set_size(vec2(1280., 800.));
    let [a, b, c, d]: [_; 4] = ids(h, "sheet").try_into().unwrap();
    let level = h.state().session.model.levels()[0].0;
    h.state_mut().session.execute("print_set", &json!({"name":"ИОС5","views":[a,b],"first_sheet":"66"})).unwrap();
    for id in [c, b, a] {
        h.state_mut().open_sheet(Sheet::Paper(id));
        h.run();
        press(h, "Чертёж · Форма 3 СПДС");
    }
    assert!(crate::style::dark_focus());
    let original = "Шифр · Пример-ИОС5.ГЧ";
    let code = "0377-06.2026-ИОС5.ГЧ";
    let field = "Обозначение документа";
    let scope = "ИОС5 · форма 3 · 2";
    let both = "На листы · 2";
    let new = format!("Шифр · {code}");
    let before = h.state().session.model.clone();
    press(h, original);
    type_into(h, field, "Черновик");
    key(h, Key::Escape);
    assert!(h.query_by_role_and_label(Role::TextInput, field).is_none());
    assert_eq!(h.state().session.model, before);
    press(h, original);
    press(h, scope);
    press(h, original);
    press(h, original);
    type_into(h, field, code);
    press(h, "На этот лист");
    assert_eq!(title_values(&h.state().session.model, a)["PROJECT_NUMBER"], code);
    assert_eq!(title_values(&h.state().session.model, b)["PROJECT_NUMBER"], "Пример-ИОС5.ГЧ");
    press(h, &new);
    press(h, "Из проекта");
    assert_eq!(h.state().session.model, before);
    h.state_mut().session.execute("print_set", &json!({"name":"ИОС5","views":[a,level,d,b]})).unwrap();
    h.run();
    let before = h.state().session.model.clone();
    press(h, original);
    type_into(h, field, code);
    press(h, scope);
    press(h, both);
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
    press(h, original);
    type_into(h, field, code);
    press(h, scope);
    press(h, both);
    let m = &h.state().session.model;
    for id in [a, b] {
        assert_eq!(title_values(m, id)["PROJECT_NUMBER"], code);
    }
    for id in [c, d] {
        assert_eq!(m.sheet(id), before.sheet(id));
    }
    assert_eq!(m.project_info(), before.project_info());
    let tmp = std::env::temp_dir().join(format!("ios5-long-{}", std::process::id()));
    let dir = out.unwrap_or(&tmp);
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join("long.bimcraft");
    h.state_mut().session.execute("print_set", &json!({"name":"ИОС5","views":[a,b]})).unwrap();
    h.state_mut().session.execute("save", &json!({"path":path})).unwrap();
    let mut reopened = bimcraft_core::engine::Session::new();
    reopened.execute("open", &json!({"path":path})).unwrap();
    for n in ["66", "67"] {
        let id = reopened.model.sheet_numbered(n).unwrap();
        assert_eq!(title_values(&reopened.model, id)["PROJECT_NUMBER"], code);
        assert_eq!(
            title_values(&reopened.model, id),
            title_values(&h.state().session.model, h.state().session.model.sheet_numbered(n).unwrap())
        );
    }
    if out.is_some() {
        h.run();
        press(h, &new);
        h.render().unwrap().save(dir.join("code.png")).unwrap();
        reopened.execute("export", &json!({"format":"pdf","print_set":"ИОС5","path":dir.join("long.pdf"),"overwrite":true})).unwrap();
    }
}

#[test]
fn focus_ios5_dark_form3_local_and_set_designation_reopen() {
    let mut h = app(&ios5_long_script());
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_ios5_long(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_form3_long_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_ios5_long(&mut focus_render_plan(&ios5_long_script()), Some(&out));
}

fn check_ios5_insert(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    h.set_size(vec2(1280., 800.));
    h.run();
    assert!(crate::style::dark_focus());
    let before = h.state().session.model.clone();
    press(h, "Листы");
    press(h, "Лист и выпуск");
    h.get_by_label("+ Новый лист");
    press(h, "+ Чертёж СПДС · А3");
    let Sheet::Paper(first) = h.state().sheet else { panic!("{}", h.state().status.text) };
    let m = &h.state().session.model;
    assert!(m.title_blocks[&m.sheet(first).unwrap().title_block].spds_form3);
    assert_eq!(m.sheet(first).unwrap().size, "A3");
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
    if h.query_by_label("+ Чертёж СПДС · А3").is_none() {
        if h.query_by_label("Лист и выпуск").is_none() {
            press(h, "Листы");
        }
        press(h, "Лист и выпуск");
    }
    press(h, "+ Чертёж СПДС · А3");
    let Sheet::Paper(a) = h.state().sheet else { panic!("{}", h.state().status.text) };
    let session = &mut h.state_mut().session;
    let level = session.model.levels()[0].0;
    let b = session.execute("sheet", &json!({"name":"Схема"})).unwrap()["id"].as_u64().unwrap();
    session.execute("modify", &json!({"id":a,"fields":{"PROJECT_NUMBER":"@document","CHECKED_BY":"Петров"}})).unwrap();
    session.execute("print_set", &json!({"name":"ИОС5","views":[a,level,b],"first_sheet":"66"})).unwrap();
    h.run();
    let before = h.state().session.model.clone();
    let insert = "+ После листа 66 · ИОС5";
    if h.query_by_label(insert).is_none() {
        if h.query_by_label("Лист и выпуск").is_none() {
            press(h, "Листы");
        }
        press(h, "Лист и выпуск");
    }
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("insert.png")).unwrap();
    }
    press(h, insert);
    let Sheet::Paper(new) = h.state().sheet else { panic!("{}", h.state().status.text) };
    let m = &h.state().session.model;
    assert_ne!(new, a, "{}", h.state().status.text);
    assert_eq!(m.print_sets["ИОС5"].views, [m.guid(a), m.guid(new), m.guid(level), m.guid(b)]);
    assert_eq!(m.sheet(new).unwrap().number, "67");
    assert_eq!(m.sheet(b).unwrap().number, "68");
    assert_eq!(m.sheet(new).unwrap().fields["PROJECT_NUMBER"], "@document");
    assert!(!m.sheet(new).unwrap().fields.contains_key("CHECKED_BY"));
    assert_eq!(m.title_blocks, before.title_blocks);
    assert_eq!(bimcraft_core::sheet::title_values(m, a)["SHEET_COUNT"], "3");
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_ios5_dark_form3_create_and_insert_after_current() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_ios5_insert(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_form3_insert_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_ios5_insert(&mut focus_render_plan(BOX), Some(&out));
}

const IOS5_PLAN: &str = r#"project_info {"name":"Учебный проект","number":"Пример-ИОС5.ГЧ","building":"Учебный корпус","organization":"Проектная мастерская","status":"П"}
low_voltage_graphics {"spds":true}
wall {"points":[[0,0],[30000,0],[30000,19000],[0,19000]],"closed":true}
wall {"points":[[0,8000],[30000,8000]]}
wall {"points":[[0,11000],[30000,11000]]}
wall {"points":[[15000,11000],[15000,19000]]}
wall {"points":[[15000,0],[15000,8000]]}
modify {"id":100000,"view_range":{"top":3000,"cut":2900}}
duplicate_view {"view":"Level 1","name":"План видеонаблюдения"}
@left = component {"family":"Camera","at":[2200,9500]}
@right = component {"family":"Camera","at":[27800,9500]}
parameter {"name":"Mark","kind":"text","categories":["component"]}
modify {"id":"@left","params":{"Mark":"К-01"}}
modify {"id":"@right","params":{"Mark":"К-02"}}
tag {"id":"@left","level":"План видеонаблюдения","label":"Mark","offset":[2400,3100],"leader":true}
tag {"id":"@right","level":"План видеонаблюдения","label":"Mark","offset":[-2400,3100],"leader":true}
wire {"points":[[2200,9500],[27800,9500]],"system":"sot"}
sheet {"name":"Схема","number":"66"}"#;

fn open_plan_list(h: &mut Harness<BimApp>) {
    if h.query_by_label("План с УГО").is_none() {
        press(h, "Листы");
    }
    if h.query_by_label("Форма 3 СПДС").is_none() {
        press(h, "План с УГО");
    }
    h.get_by_label("Форма 3 СПДС");
}

fn check_ios5_plan(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    h.set_size(vec2(1280., 800.));
    let first = ids(h, "sheet")[0];
    h.state_mut().session.execute("print_set", &json!({"name":"ИОС5","views":[first],"first_sheet":"66"})).unwrap();
    h.state_mut().open_sheet(Sheet::Paper(first));
    h.run();
    assert!(crate::style::dark_focus());
    let before = h.state().session.model.clone();
    open_plan_list(h);
    h.get_by_label("+ Уровень 1");
    press(h, "А2");
    press(h, "После листа 66 · ИОС5");
    h.get_by_label("+ План видеонаблюдения").hover();
    for _ in 0..5 {
        h.step();
    }
    let words = painted_text(h);
    for line in ["Масштаб на листе", "А3 · 1 : 200", "А2 · 1 : 100"] {
        assert!(words.iter().any(|word| word == line), "{line} {words:?}");
    }
    assert_eq!(h.state().session.model, before);
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("choose.png")).unwrap();
    }
    press(h, "+ План видеонаблюдения");
    let Sheet::Paper(id) = h.state().sheet else { panic!("{}", h.state().status.text) };
    let m = &h.state().session.model;
    assert_ne!(id, first, "{}", h.state().status.text);
    let sh = m.sheet(id).unwrap();
    assert_eq!(sh.number, "67");
    assert_eq!(sh.name, "План видеонаблюдения");
    assert_eq!(sh.size, "A2");
    assert!(m.title_blocks[&sh.title_block].spds_form3);
    assert_eq!(m.on_sheet(id).len(), 1);
    let Some(bimcraft_core::model::Element::Viewport(vp)) = m.elements.get(m.on_sheet(id)[0]) else { panic!() };
    assert_eq!(vp.scale, 100.);
    assert_eq!(m.view_name(vp.view), Some("План видеонаблюдения"));
    bimcraft_core::sheet::check_layout(m, id).unwrap();
    let placed = m.clone();
    if let Some(dir) = out {
        h.state_mut().session.execute("export", &json!({"format":"pdf","view":id,"path":dir.join("plan.pdf"),"overwrite":true})).unwrap();
    }
    h.state_mut().open_sheet(Sheet::Paper(first));
    h.run();
    open_plan_list(h);
    press(h, "План видеонаблюдения · 67");
    assert_eq!(h.state().sheet, Sheet::Paper(id));
    assert_eq!(h.state().session.model, placed);
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
    open_plan_list(h);
    press(h, "Форма 3 СПДС");
    h.get_by_label("А3 · Упрощённая надпись");
    press(h, "+ План видеонаблюдения");
    let Sheet::Paper(id) = h.state().sheet else { panic!() };
    let m = &h.state().session.model;
    assert_ne!(id, first);
    assert!(m.sheet(id).unwrap().title_block.is_empty());
    assert_eq!(m.sheet(id).unwrap().size, "A3");
    assert_eq!(m.print_sets, before.print_sets);
}

#[test]
fn focus_ios5_dark_plan_new_sheet_and_existing_placement() {
    let mut h = app(IOS5_PLAN);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_ios5_plan(&mut h, None);
}

#[test]
fn focus_ios5_dark_plan_refuses_oversize_before_creating_a_template() {
    let mut h = app(r#"wall {"points":[[0,0],[300000,0],[300000,300000],[0,300000]],"closed":true}"#);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 600.));
    h.run();
    let before = h.state().session.model.clone();
    open_plan_list(&mut h);
    press(&mut h, "+ Уровень 1");
    assert!(h.state().status.error);
    assert!(h.state().status.text.contains("не помещается на А3"));
    assert_eq!(h.state().session.model, before);
}

#[test]
#[ignore]
fn focus_ios5_dark_plan_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_ios5_plan(&mut focus_render_plan(IOS5_PLAN), Some(&out));
}

fn setup_ios5_resize(h: &mut Harness<BimApp>) -> (Id, Id) {
    let session = &mut h.state_mut().session;
    let first = session.model.sheets()[0];
    let mut template = json!(bimcraft_core::titleblock::form3::template());
    template["name"] = json!("СПДС");
    session.execute("title_block", &template).unwrap();
    let paper = session
        .execute(
            "sheet",
            &json!({"name":"План видеонаблюдения","size":"A2","title_block":"СПДС","fields":{"PROJECT_NUMBER":"0377-ИОС5.ГЧ"}}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    session.execute("place", &json!({"sheet":paper,"view":"План видеонаблюдения","at":[300,210]})).unwrap();
    session.execute("print_set", &json!({"name":"ИОС5","views":[first,paper],"first_sheet":"66"})).unwrap();
    let vp = session.model.on_sheet(paper)[0];
    h.state_mut().open_sheet(Sheet::Paper(paper));
    h.run();
    assert!(crate::style::dark_focus());
    (paper, vp)
}

fn check_ios5_resize(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    use bimcraft_core::model::Element;
    h.set_size(vec2(1280., 800.));
    let (paper, vp) = setup_ios5_resize(h);
    let before = h.state().session.model.clone();
    let Some(Element::Viewport(original)) = before.elements.get(vp) else { panic!() };
    assert!(original.follow_scale);
    press(h, "Формат…");
    press(h, "А3");
    h.get_by_label("План видеонаблюдения · 1 : 100");
    h.get_by_label("Масштаб размещения станет независимым.");
    assert!(h.query_by_label("Применить А3").is_none());
    assert_eq!(h.state().session.model, before);
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("conflict.png")).unwrap();
    }
    key(h, Key::Escape);
    h.get_by_label("Формат…");
    assert_eq!(h.state().session.model, before);
    press(h, "Формат…");
    press(h, "А1");
    press(h, "Применить А1");
    let m = &h.state().session.model;
    assert_eq!(m.sheet(paper).unwrap().size, "A1");
    assert_eq!(m.elements.get(vp), before.elements.get(vp));
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
    press(h, "Формат…");
    press(h, "А1");
    press(h, "Центрировать · 1 : 100");
    let m = &h.state().session.model;
    let Some(Element::Viewport(centred)) = m.elements.get(vp) else { panic!() };
    assert!(centred.follow_scale);
    assert_ne!(centred.at, original.at);
    assert_eq!(centred.scale, original.scale);
    bimcraft_core::sheet::check_layout(m, paper).unwrap();
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
    press(h, "Формат…");
    press(h, "А3");
    press(h, "Вписать · 1 : 200");
    let m = &h.state().session.model;
    assert_eq!(h.state().sheet, Sheet::Paper(paper));
    assert_eq!(m.print_sets, before.print_sets);
    assert_eq!(m.on_sheet(paper), [vp]);
    assert_eq!(m.sheet(paper).unwrap().size, "A3");
    let Some(Element::Viewport(fit)) = m.elements.get(vp) else { panic!() };
    assert_eq!(fit.scale, 200.);
    assert!(!fit.follow_scale);
    assert_eq!(bimcraft_core::graphics::scale_of(m, fit.view), 100.);
    let values = bimcraft_core::sheet::title_values(m, paper);
    assert_eq!(values["SHEET_NUMBER"], "67");
    assert_eq!(values["PROJECT_NUMBER"], "0377-ИОС5.ГЧ");
    bimcraft_core::sheet::check_layout(m, paper).unwrap();
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("fitted.png")).unwrap();
        h.state_mut()
            .session
            .execute("export", &json!({"format":"pdf","view":paper,"path":dir.join("fitted.pdf"),"overwrite":true}))
            .unwrap();
    }
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_ios5_dark_resize_keeps_scale_or_fits_on_request() {
    let mut h = app(IOS5_PLAN);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_ios5_resize(&mut h, None);
}

#[test]
fn focus_ios5_dark_resize_preserves_multiple_placements() {
    let mut h = app(IOS5_PLAN);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 600.));
    let (paper, _) = setup_ios5_resize(&mut h);
    h.state_mut().session.execute("place", &json!({"sheet":paper,"view":"Level 2","at":[525,300],"scale":500})).unwrap();
    h.run();
    let before = h.state().session.model.clone();
    press(&mut h, "Формат…");
    press(&mut h, "А3");
    assert!(h.query_by_label("Вписать · 1 : 200").is_none());
    assert!(h.query_by_label("Применить А3").is_none());
    press(&mut h, "А1");
    press(&mut h, "Применить А1");
    assert_eq!(h.state().session.model.sheet(paper).unwrap().size, "A1");
    for vp in before.on_sheet(paper) {
        assert_eq!(h.state().session.model.elements.get(vp), before.elements.get(vp));
    }
    press(&mut h, "Отменить");
    assert_eq!(h.state().session.model, before);
}

#[test]
#[ignore]
fn focus_ios5_dark_resize_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_ios5_resize(&mut focus_render_plan(IOS5_PLAN), Some(&out));
}

fn check_ios5_details(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    h.set_size(vec2(1280., 800.));
    let s = &mut h.state_mut().session;
    let mut params = json!(bimcraft_core::titleblock::form3::template());
    params["name"] = json!("СПДС");
    s.execute("title_block", &params).unwrap();
    s.script(r#"project_info {"name":"Учебный проект","number":"Пример-ИОС5.ГЧ","building":"Учебный корпус","organization":"Проектная мастерская","status":"П"}
sheet {"number":"67","name":"Примечания","size":"A2","title_block":"СПДС"}"#).unwrap();
    let id = s.model.sheets()[0];
    s.execute("text", &json!({"view":id,"at":[404,100],"text":"Условные обозначения"})).unwrap();
    s.execute("detail_line", &json!({"view":id,"points":[[180,50],[280,50]]})).unwrap();
    s.execute("text", &json!({"view":id,"at":[100,150],"text":"В пределах поля"})).unwrap();
    let [note, line, _]: [_; 3] = s.model.on_sheet(id).try_into().unwrap();
    h.state_mut().open_sheet(Sheet::Paper(id));
    h.run();
    let before = h.state().session.model.clone();
    press(h, "Формат…");
    press(h, "А3");
    assert!(h.query_by_label("Применить А3").is_none());
    h.get_by_label("На А3 · замечаний 2");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("warnings.png")).unwrap();
    }
    press(h, "За рамкой · Условные обозначения");
    assert_eq!(h.state().selection, [note]);
    assert_eq!(h.state().session.model, before);
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("selected.png")).unwrap();
    }
    key(h, Key::Escape);
    let link = "На штампе · Линия";
    press(h, link);
    assert_eq!(h.state().selection, [line]);
    assert_eq!(h.state().session.model, before);
    key(h, Key::Escape);
    let s = &mut h.state_mut().session;
    s.execute("modify", &json!({"id":id,"size":"A3"})).unwrap();
    h.run();
    press(h, "Проверить комплект");
    h.get_by_label("Замечания · 2");
    press(h, link);
    assert_eq!(h.state().selection, [line]);
    key(h, Key::Escape);
    let s = &mut h.state_mut().session;
    s.execute("modify", &json!({"id":id,"size":"A2"})).unwrap();
    s.execute("move", &json!({"ids":[line],"by":[0,60]})).unwrap();
    s.execute("move", &json!({"ids":[note],"by":[-260,0]})).unwrap();
    h.run();
    let fixed = h.state().session.model.clone();
    press(h, "Формат…");
    press(h, "А3");
    press(h, "Применить А3");
    let m = &h.state().session.model;
    assert_eq!(m.sheet(id).unwrap().size, "A3");
    for item in fixed.on_sheet(id) {
        assert_eq!(m.elements.get(item), fixed.elements.get(item));
    }
    if let Some(dir) = out {
        h.state_mut()
            .session
            .execute("export", &json!({"format":"pdf","view":id,"path":dir.join("corrected.pdf"),"overwrite":true}))
            .unwrap();
    }
}

#[test]
fn focus_ios5_dark_details_reveal_ink_without_modifying_paper() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_ios5_details(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_details_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_ios5_details(&mut focus_render_plan(BOX), Some(&out));
}

fn check_paper_note(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    h.set_size(vec2(903., 600.));
    let s = &mut h.state_mut().session;
    let mut params = json!(bimcraft_core::titleblock::form3::template());
    params["name"] = json!("СПДС");
    s.execute("title_block", &params).unwrap();
    s.execute("sheet", &json!({"number":"67","name":"Примечания","size":"A3","title_block":"СПДС"})).unwrap();
    let id = s.model.sheets()[0];
    s.execute("text", &json!({"view":id,"at":[85,100],"text":"Условные обозначения"})).unwrap();
    let note = s.model.on_sheet(id)[0];
    h.state_mut().open_sheet(Sheet::Paper(id));
    h.state_mut().selection = vec![note];
    h.run();
    let before = h.state().session.model.clone();
    let field = h.get_by_role_and_label(Role::MultilineTextInput, "Содержание").rect();
    let flag = h.get_by_role_and_label(Role::CheckBox, "Переопределить форматирование").rect();
    assert!(field.width() > 190. && field.right() <= 903. && flag.height() < 43. && flag.right() <= 903., "{field:?} {flag:?}");
    h.get_by_role_and_label(Role::MultilineTextInput, "Содержание").focus();
    h.run();
    key(h, Key::End);
    h.key_press_modifiers(egui::Modifiers::SHIFT, Key::Enter);
    h.run();
    let draft = h.get_by_role_and_label(Role::MultilineTextInput, "Содержание");
    assert!(draft.is_focused());
    assert_eq!(draft.value().as_deref(), Some("Условные обозначения\n"));
    key(h, Key::Escape);
    assert_eq!(h.state().session.model, before);
    assert_eq!(h.state().selection, [note]);
    let text = "Кабель проложить по существующему лотку до помещения 1.31";
    type_role(h, Role::MultilineTextInput, "Содержание", text);
    assert!(matches!(h.state().session.model.elements.get(note),Some(Element::Text(n)) if n.text==text));
    let wrapped = h.get_by_role_and_label(Role::MultilineTextInput, "Содержание").rect();
    assert!(wrapped.height() > field.height());
    h.get_by_role_and_label(Role::CheckBox, "Переопределить форматирование").scroll_to_me();
    h.run();
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("wrapped.png")).unwrap();
    }
    h.get_by_role_and_label(Role::CheckBox, "Переопределить форматирование").click();
    h.run();
    assert!(matches!(h.state().session.model.elements.get(note),Some(Element::Text(n)) if n.override_format && n.text==text));
    press(h, "Отменить");
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_ios5_dark_note_wrap_and_edit() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_paper_note(&mut h, None);
}
#[test]
#[ignore]
fn focus_ios5_dark_note_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_paper_note(&mut focus_render_plan(BOX), Some(&out));
}

fn check_node_stamp(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    h.set_size(vec2(1280., 800.));
    let s = &mut h.state_mut().session;
    let rows=s.script(r#"project_info {"name":"Учебный центр с лабораториями и помещениями для практических занятий","building":"Учебный корпус","number":"0377-ИОС5.ГЧ","organization":"Проектная мастерская инженерных систем","address":"Адрес проекта","author":"Петров","status":"П","issue_date":"12.26"}
modify {"id":100000,"name":"Первый этаж"}
family {"name":"Коммутатор","category":"equipment","types":{"А":{}},"symbols":[{"line":[[-100,0],[100,0]]}]}
family {"name":"Панель","category":"equipment","types":{"А":{}},"symbols":[{"line":[[-100,0],[100,0]]}]}
@source = component {"family":"Коммутатор","at":[0,0]}
@device = component {"family":"Панель","at":[900,0]}
parameter {"name":"Mark","kind":"text","categories":["component"]}
modify {"id":"@source","params":{"Mark":"КМ-01"}}
modify {"id":"@device","params":{"Mark":"ПП-01"}}
electrical_line {"source":"@source","devices":["@device"],"mark_prefix":"Л"}
electrical_node {"name":"Шкаф связи ШТК1 на первом этаже учебного корпуса","devices":["@source","@device"]}"#).unwrap();
    let node = rows.last().unwrap()["id"].as_u64().unwrap();
    let before = s.model.clone();
    h.state_mut().open_electrical_node_diagram(node);
    h.run();
    h.get_by_label("Авторасстановка");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("node.png")).unwrap();
        let pages = bimcraft_core::low_voltage::nodes::preview(&before, node).unwrap();
        let bytes = bimcraft_core::pdf::pdf(&[(&pages[0], bimcraft_core::geom::P2(420., 297.))]);
        std::fs::write(dir.join("node.pdf"), bytes).unwrap();
        for paper in ["a3", "a4"] {
            h.state_mut()
                .session
                .execute("electrical_line_diagram", &json!({"paper":paper,"path":dir.join(format!("overview-{paper}.pdf"))}))
                .unwrap();
        }
    }
    press(h, "Штамп");
    assert!(h.query_by_label("Авторасстановка").is_none());
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("stamp.png")).unwrap();
    }
    press(h, "Увеличение");
    h.get_by_label("Авторасстановка");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("zoom.png")).unwrap();
    }
    press(h, "Весь лист");
    h.get_by_label("Авторасстановка");
    h.set_size(vec2(903., 600.));
    h.run();
    press(h, "Штамп");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("small.png")).unwrap();
    }
    press(h, "Данные проекта…");
    assert!(h.state().project_info_dialog.is_some());
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_ios5_dark_node_stamp_preserves_layout() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_node_stamp(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_node_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_node_stamp(&mut focus_render_plan(BOX), Some(&out));
}

const PAPER_NODE_DEVICES: &str = r#"project_info {"name":"Учебный проект","number":"0377-ИОС5.ГЧ","building":"Учебный корпус","status":"П","organization":"Мастерская"}
family {"name":"Коммутатор","category":"equipment","types":{"А":{}},"symbols":[{"line":[[-100,-80],[100,-80]]},{"line":[[100,-80],[100,80]]},{"line":[[100,80],[-100,80]]},{"line":[[-100,80],[-100,-80]]}]}
family {"name":"Панель","category":"equipment","types":{"А":{}},"symbols":[{"line":[[-100,-80],[100,-80]]},{"line":[[100,-80],[100,80]]},{"line":[[100,80],[-100,80]]},{"line":[[-100,80],[-100,-80]]}]}
@a = component {"family":"Коммутатор","at":[0,0]}
@b = component {"family":"Панель","at":[900,0]}
parameter {"name":"Mark","kind":"text","categories":["component"]}
modify {"id":"@a","params":{"Mark":"КМ-01"}}
modify {"id":"@b","params":{"Mark":"ПП-01"}}
electrical_line {"source":"@a","devices":["@b"],"mark_prefix":"Л"}"#;

fn check_placed_node(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    h.set_size(vec2(1280., 800.));
    let s = &mut h.state_mut().session;
    let mut params = json!(bimcraft_core::titleblock::form3::template());
    params["name"] = json!("СПДС");
    s.execute("title_block", &params).unwrap();
    let rows = s
        .script(
            &[
                PAPER_NODE_DEVICES,
                r#"
@sheet = sheet {"name":"Схема узла","number":"66","size":"A2","title_block":"СПДС"}
electrical_node {"name":"ШТК1","devices":["@a","@b"],"view":100000,"at":[1000,700],"detail_sheet":"@sheet","detail_at":[190,75]}"#,
            ]
            .concat(),
        )
        .unwrap();
    let id = s.model.sheets()[0];
    let node = rows.last().unwrap()["id"].as_u64().unwrap();
    let before = s.model.clone();
    h.state_mut().open_sheet(Sheet::Paper(id));
    h.run();
    press(h, "Формат…");
    press(h, "А3");
    let link = "На штампе · Узел ШТК1";
    h.get_by_label(link);
    assert!(h.query_by_label("Применить А3").is_none());
    press(h, link);
    assert_eq!(h.state().selection, [node]);
    assert!(h.query_by_label("electricalnode").is_none());
    h.get_by_label("Лист 66 · А2");
    for point in [P2(190., 75.), P2(308., 49.)] {
        assert!(h.state().view_rect.contains(h.state().screen(point)));
    }
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("selected.png")).unwrap();
    }
    press(h, "Переместить схему");
    let point = h.state().screen(P2(190., 75.));
    h.hover_at(point);
    h.run();
    h.get_by_label("А3 · На штампе");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("preview.png")).unwrap();
    }
    key(h, Key::Escape);
    assert!(h.state().electrical_node_placing.is_none());
    assert_eq!(h.state().session.model, before);
    h.state_mut().execute_shortcut_action("Move");
    h.run();
    h.get_by_label("Отменить размещение");
    click(h, P2(65., 190.));
    assert!(h.state().electrical_node_placing.is_none());
    assert_eq!(h.state().session.model.sheet(id).unwrap().size, "A2");
    press(h, "Применить А3");
    let m = &h.state().session.model;
    assert_eq!(m.sheet(id).unwrap().size, "A3");
    assert_eq!(m.anchor(node), before.anchor(node));
    assert_eq!(
        bimcraft_core::low_voltage::nodes::diagram_positions(m, node).unwrap(),
        bimcraft_core::low_voltage::nodes::diagram_positions(&before, node).unwrap()
    );
    assert!(bimcraft_core::sheet::paper_conflicts(m, id, "A3").is_empty());
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("corrected.png")).unwrap();
        h.state_mut().session.execute("export", &json!({"format":"pdf","view":id,"path":dir.join("placed.pdf"),"overwrite":true})).unwrap();
    }
    press(h, "Отменить");
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
    h.state_mut().session.execute("modify", &json!({"id":id,"size":"A3"})).unwrap();
    h.run();
    press(h, "Проверить комплект");
    press(h, link);
    assert_eq!(h.state().selection, [node]);
}

#[test]
fn focus_ios5_dark_placed_node_move_on_paper() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_placed_node(&mut h, None);
}
#[test]
#[ignore]
fn focus_ios5_dark_placed_node_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_placed_node(&mut focus_render_plan(BOX), Some(&out));
}

fn check_rack_paper(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    h.set_size(vec2(1280., 800.));
    let s = &mut h.state_mut().session;
    s.reset(bimcraft_core::model::Model::new_in("Учебный проект", bimcraft_core::language::Language::Russian), None);
    let rows=s.script(r#"project_info {"name":"Учебный проект","number":"0377-ИОС5.ГЧ","building":"Учебный корпус","status":"П","organization":"Проектная мастерская"}
@rack = component {"family":"Шкаф телекоммуникационный","at":[1000,500]}
parameter {"name":"Mark","kind":"text","categories":["component"]}
modify {"id":"@rack","params":{"Mark":"ШТК1"}}
rack_insert {"cabinet":"@rack","family":"Network Switch","slot":36}
rack_insert {"cabinet":"@rack","family":"Патч-панель","slot":38}
rack_insert {"cabinet":"@rack","family":"Патч-панель","slot":3}"#).unwrap();
    let rack = rows[1]["id"].as_u64().unwrap();
    h.run();
    let s = &mut h.state_mut().session;
    let original = s.model.clone();
    h.state_mut().new_rack_paper(rack, true);
    h.run();
    let Sheet::Paper(id) = h.state().sheet else { panic!("{:?} {}", h.state().sheet, h.state().status.text) };
    let m = &h.state().session.model;
    let sh = m.sheet(id).unwrap();
    assert!(m.title_blocks[&sh.title_block].spds_form3);
    assert_eq!(sh.size, "A3");
    assert!(bimcraft_core::sheet::paper_conflicts(m, id, "A3").is_empty());
    press(h, "Отменить");
    assert_eq!(h.state().session.model, original);
    h.state_mut().new_rack_paper(rack, true);
    h.run();
    let Sheet::Paper(id) = h.state().sheet else { panic!("{:?} {}", h.state().sheet, h.state().status.text) };
    let s = &mut h.state_mut().session;
    s.execute("modify", &json!({"id":id,"size":"A2","number":"68"})).unwrap();
    s.execute("rack_elevation", &json!({"sheet":id,"cabinet":rack,"at":[210,280]})).unwrap();
    h.run();
    let before = h.state().session.model.clone();
    press(h, "Формат…");
    press(h, "А3");
    let issue = "На таблице · Фасад ШТК1";
    h.get_by_label(issue);
    assert!(h.query_by_label("Применить А3").is_none());
    press(h, issue);
    assert_eq!(h.state().selection, [rack]);
    h.get_by_label("Переместить фасад");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("selected.png")).unwrap();
    }
    press(h, "Переместить фасад");
    for (pt, label) in [(P2(140., 240.), "А3 · На штампе"), (P2(210., 280.), "А3 · На таблице")] {
        let pos = h.state().screen(pt);
        h.hover_at(pos);
        h.run();
        h.get_by_label(label);
    }
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("collision.png")).unwrap();
    }
    key(h, Key::Escape);
    assert_eq!(h.state().session.model, before);
    h.state_mut().execute_shortcut_action("Move");
    h.run();
    let pos = h.state().screen(P2(55., 275.));
    h.hover_at(pos);
    h.run();
    h.get_by_label("А3 · Угол фасада");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("preview.png")).unwrap();
    }
    click(h, P2(55., 275.));
    press(h, "Применить А3");
    let m = &h.state().session.model;
    assert_eq!(m.sheet(id).unwrap().size, "A3");
    assert!(bimcraft_core::sheet::paper_conflicts(m, id, "A3").is_empty());
    for (&key, e) in &before.elements {
        if key != id {
            assert_eq!(m.elements.get(key), Some(e));
        }
    }
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("corrected.png")).unwrap();
        h.state_mut().session.execute("export", &json!({"format":"pdf","view":id,"path":dir.join("rack.pdf"),"overwrite":true})).unwrap();
    }
    press(h, "Отменить");
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
    h.state_mut().session.execute("modify", &json!({"id":id,"size":"A3"})).unwrap();
    h.run();
    press(h, "Проверить комплект");
    press(h, issue);
    assert_eq!(h.state().selection, [rack]);
}

#[test]
fn focus_ios5_dark_rack_paper_checks_the_table_and_preserves_members() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_rack_paper(&mut h, None);
}
#[test]
#[ignore]
fn focus_ios5_dark_rack_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_rack_paper(&mut focus_render_plan(BOX), Some(&out));
}

fn mixed_fixture(h: &mut Harness<BimApp>) -> (u64, u64) {
    h.set_size(vec2(1280., 800.));
    let s = &mut h.state_mut().session;
    s.reset(bimcraft_core::model::Model::new_in("Учебный проект", bimcraft_core::language::Language::Russian), None);
    s.script(BOX).unwrap();
    let mut template = json!(bimcraft_core::titleblock::form3::template());
    template["name"] = json!("СПДС");
    s.execute("title_block", &template).unwrap();
    let rows = s
        .script(
            &[
                PAPER_NODE_DEVICES,
                r#"
@rack = component {"family":"Шкаф телекоммуникационный","at":[1000,500]}
modify {"id":"@rack","params":{"Mark":"ШТК1"}}
rack_insert {"cabinet":"@rack","family":"Патч-панель","slot":5}
@page = sheet {"name":"План и фасад","number":"68","size":"A2","title_block":"СПДС"}
rack_elevation {"cabinet":"@rack","sheet":"@page","at":[30,280]}
electrical_node {"name":"ШТК1","devices":["@a","@b"],"view":100000,"at":[1000,700],"detail_sheet":"@page","detail_at":[185,250]}
place {"sheet":"@page","view":100000,"at":[350,250],"scale":200}"#,
            ]
            .concat(),
        )
        .unwrap();
    let id = s.model.sheets()[0];
    let vp = rows.last().unwrap()["id"].as_u64().unwrap();
    (id, vp)
}

fn check_mixed_paper(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    let (id, vp) = mixed_fixture(h);
    let before = h.state().session.model.clone();
    h.run();
    h.state_mut().open_sheet(Sheet::Paper(id));
    h.run();
    press(h, "Формат…");
    press(h, "А3");
    assert!(h.query_by_label("Применить А3").is_none());
    press(h, "На таблице · Вид Уровень 1");
    assert_eq!(h.state().selection, [vp]);
    let a = h.state().screen(P2(350., 250.));
    h.hover_at(a);
    h.run();
    h.event(Event::PointerButton { pos: a, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.run();
    for (point, caption) in [(P2(245., 230.), "На схеме узла"), (P2(115., 180.), "На фасаде"), (P2(330., 150.), "Вид с подписью")]
    {
        h.hover_at(h.state().screen(point));
        h.run();
        h.get_by_label(&format!("А3 · {caption}"));
        if let Some(dir) = out {
            h.render().unwrap().save(dir.join(format!("move-{}.png", point.0))).unwrap();
        }
    }
    h.event(Event::PointerButton {
        pos: h.state().screen(P2(330., 150.)),
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run();
    press(h, "Применить А3");
    assert_eq!(field(h, vp, "at"), json!([330., 150.]));
    let m = &h.state().session.model;
    assert!(bimcraft_core::sheet::paper_conflicts(m, id, "A3").is_empty());
    assert_eq!(m.sheet(id).unwrap().size, "A3");
    for (&key, e) in &before.elements {
        if key != vp && key != id {
            assert_eq!(m.elements.get(key), Some(e));
        }
    }
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("combined.png")).unwrap();
        h.state_mut()
            .session
            .execute("export", &json!({"format":"pdf","view":id,"path":dir.join("combined.pdf"),"overwrite":true}))
            .unwrap();
    }
    press(h, "Отменить");
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
    h.state_mut().session.execute("modify", &json!({"id":id,"size":"A3"})).unwrap();
    h.run();
    press(h, "Проверить комплект");
    press(h, "На таблице · Вид Уровень 1");
    assert_eq!(h.state().selection, [vp]);
}
#[test]
fn focus_ios5_dark_mixed_view_moves_clear_of_table() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_mixed_paper(&mut h, None);
}
#[test]
#[ignore]
fn focus_ios5_dark_mixed_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_mixed_paper(&mut focus_render_plan(BOX), Some(&out));
}

fn check_paper_leader(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    let (id, vp) = mixed_fixture(h);
    let s = &mut h.state_mut().session;
    s.execute("modify", &json!({"id":vp,"at":[330,150]})).unwrap();
    s.execute("text", &json!({"view":id,"at":[344,284],"text":"Патч-панель","leader":[266,237]})).unwrap();
    let note = s.model.on_sheet(id).into_iter().find(|&k| matches!(s.model.elements.get(k), Some(Element::Text(_)))).unwrap();
    let before = s.model.clone();
    h.run();
    h.state_mut().open_sheet(Sheet::Paper(id));
    h.run();
    press(h, "Формат…");
    press(h, "А3");
    press(h, "На таблице · Патч-панель");
    assert_eq!(h.state().selection, [note]);
    press(h, "Закрепить стрелку");
    for point in [P2(344., 284.), P2(266., 237.)] {
        assert!(h.state().view_rect.contains(h.state().screen(point)));
    }
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("selected.png")).unwrap();
    }
    assert_eq!(h.state().session.model, before);
    h.state_mut().fit();
    h.run();
    let a = h.state().screen(P2(344., 284.));
    h.hover_at(a);
    h.run();
    h.event(Event::PointerButton { pos: a, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.run();
    for (point, caption) in [(P2(115., 180.), "На фасаде"), (P2(330., 150.), "На виде"), (P2(235., 272.), "Стрелка закреплена")]
    {
        h.hover_at(h.state().screen(point));
        h.run();
        h.get_by_label(&format!("А3 · {caption}"));
        if let Some(dir) = out {
            h.render().unwrap().save(dir.join(format!("leader-{}.png", point.0))).unwrap();
        }
    }
    h.event(Event::PointerButton {
        pos: h.state().screen(P2(235., 272.)),
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run();
    press(h, "Применить А3");
    let m = &h.state().session.model;
    let Some(Element::Text(n)) = m.elements.get(note) else { panic!() };
    assert_eq!(n.leader, Some(P2(266., 237.)));
    assert_eq!(n.at, P2(235., 272.));
    assert_eq!(m.sheet(id).unwrap().size, "A3");
    assert!(bimcraft_core::sheet::paper_conflicts(m, id, "A3").is_empty());
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("corrected.png")).unwrap();
        h.state_mut().session.execute("export", &json!({"format":"pdf","view":id,"path":dir.join("leader.pdf"),"overwrite":true})).unwrap();
    }
    press(h, "Отменить");
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
    h.state_mut().session.execute("modify", &json!({"id":id,"size":"A3"})).unwrap();
    h.run();
    press(h, "Проверить комплект");
    press(h, "На таблице · Патч-панель");
    assert_eq!(h.state().selection, [note]);
    press(h, "Закрепить стрелку");
    drag(h, P2(344., 284.), P2(331., 256.));
    let Some(Element::Text(n)) = h.state().session.model.elements.get(note) else { panic!() };
    assert_eq!(n.leader, Some(P2(253., 209.)));
}
#[test]
fn focus_ios5_dark_leader_move() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_paper_leader(&mut h, None);
}
#[test]
#[ignore]
fn focus_ios5_dark_leader_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_paper_leader(&mut focus_render_plan(BOX), Some(&out));
}

fn check_paper_crossings(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    let (id, vp) = mixed_fixture(h);
    let s = &mut h.state_mut().session;
    s.execute("modify", &json!({"id":vp,"at":[330,150]})).unwrap();
    let mut text = |at: [i32; 2], title: &str, tip: Option<[i32; 2]>| {
        let mut p = json!({"view":id,"at":at,"text":title});
        if let Some(tip) = tip {
            p["leader"] = json!(tip);
        }
        s.execute("text", &p).unwrap()["id"].as_u64().unwrap()
    };
    text([190, 184], "Кабельная линия\nЛ1", None);
    let label = text([200, 184], "ШТК1", None);
    text([231, 156], "ПП-01", None);
    let leader = text([200, 156], "К узлу", Some([270, 156]));
    let before = s.model.clone();
    h.run();
    h.state_mut().open_sheet(Sheet::Paper(id));
    h.run();
    press(h, "Формат…");
    press(h, "А3");
    h.get_by_label("На А3 · замечаний 2");
    assert!(h.query_by_label("Применить А3").is_none());
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("issues.png")).unwrap();
    }
    press(h, "На надписи · ШТК1");
    assert_eq!(h.state().selection, [label]);
    let a = h.state().screen(P2(200., 184.));
    h.hover_at(a);
    h.run();
    h.event(Event::PointerButton { pos: a, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.run();
    for (point, caption) in [(P2(220., 156.), "На чужой выноске"), (P2(203., 180.), "Надпись")] {
        h.hover_at(h.state().screen(point));
        h.run();
        h.get_by_label(&format!("А3 · {caption}"));
        if caption == "Надпись" {
            let tooltip = h.get_by_label("А3 · Надпись").rect().expand(4.);
            let rows = egui::Rect::from_two_pos(h.state().screen(P2(190., 184.)), h.state().screen(P2(213., 177.)));
            assert!(!rows.intersects(tooltip), "{rows:?} {tooltip:?}");
        }
        if let Some(dir) = out {
            h.render().unwrap().save(dir.join(format!("move-{}.png", point.0))).unwrap();
        }
    }
    h.event(Event::PointerButton {
        pos: h.state().screen(P2(203., 180.)),
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run();
    h.get_by_label("На А3 · замечаний 1");
    let link = "Выноска через текст · К узлу";
    press(h, link);
    assert_eq!(h.state().selection, [leader]);
    press(h, "Закрепить стрелку");
    drag(h, P2(200., 156.), P2(200., 138.));
    press(h, "Применить А3");
    let m = &h.state().session.model;
    assert_eq!(m.sheet(id).unwrap().size, "A3");
    assert!(bimcraft_core::sheet::paper_conflicts(m, id, "A3").is_empty());
    let Some(Element::Text(n)) = m.elements.get(leader) else { panic!() };
    assert_eq!(n.leader, Some(P2(270., 156.)));
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("corrected.png")).unwrap();
        h.state_mut().session.execute("export", &json!({"format":"pdf","view":id,"path":dir.join("notes.pdf"),"overwrite":true})).unwrap();
    }
    for _ in 0..3 {
        press(h, "Отменить");
    }
    assert_eq!(h.state().session.model, before);
    press(h, "Проверить комплект");
    press(h, link);
    assert_eq!(h.state().selection, [leader]);
}
#[test]
fn focus_ios5_dark_crossing_notes_repair_and_undo() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_paper_crossings(&mut h, None);
}
#[test]
#[ignore]
fn focus_ios5_dark_crossing_notes_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_paper_crossings(&mut focus_render_plan(BOX), Some(&out));
}

fn ios5_dense_script() -> String {
    format!(
        r#"{BOX}
modify {{"id":100000,"view_range":{{"top":3000,"cut":2900}}}}
@left = component {{"family":"Camera","at":[2500,1800]}}
@right = component {{"family":"Camera","at":[5500,1800]}}
parameter {{"name":"Mark","kind":"text","categories":["component"]}}
modify {{"id":"@left","params":{{"Mark":"К-07"}}}}
modify {{"id":"@right","params":{{"Mark":"К-08"}}}}
tag {{"id":"@left","label":"Mark","offset":[1450,1200],"leader":true}}
tag {{"id":"@right","label":"Mark","offset":[-1450,1200],"leader":true}}
sheet {{"name":"План видеонаблюдения","number":"К-67"}}
place {{"sheet":"К-67","view":"Level 1","at":[160,145],"scale":100}}"#
    )
}

fn check_ios5_dense(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    h.run();
    assert!(crate::style::dark_focus());
    let paper = ids(h, "sheet")[0];
    let tags = ids(h, "tag");
    let before = h.state().session.model.clone();
    let pdf = |h: &mut Harness<BimApp>, name: &str| {
        let temp = tempfile::tempdir().unwrap();
        let path = out.unwrap_or(temp.path()).join(name);
        h.state_mut().session.execute("export", &json!({"format":"pdf","view":paper,"path":path,"overwrite":true})).unwrap();
        std::fs::read(path).unwrap()
    };
    h.state_mut().open_sheet(Sheet::Paper(paper));
    h.run();
    let original = pdf(h, "before.pdf");
    press(h, "Проверить комплект");
    h.get_by_label("К-67 · К-07 и К-08 · Наложение марок");
    if let Some(d) = out {
        h.render().unwrap().save(d.join("warning.png")).unwrap();
    }
    press(h, "Показать на виде");
    h.get_by_label("Масштаб на листе · 1 : 100");
    assert!(pdf(h, "review.pdf") == original);
    assert_eq!(h.state().session.model, before);
    for name in ["К-07", "К-08"] {
        let button = h.get_by_role_and_label(Role::Button, name).rect();
        assert!(h.state().options_rect.contains_rect(button));
    }
    if let Some(d) = out {
        h.render().unwrap().save(d.join("plan.png")).unwrap();
        h.hover_at(h.get_by_role_and_label(Role::Button, "К-07").rect().center());
        h.run();
        h.render().unwrap().save(d.join("host.png")).unwrap();
    }
    drag(h, P2(4050., 3000.), P2(6000., 3600.));
    h.get_by_label("Марки разнесены");
    assert!(tags.iter().any(|&id| h.state().session.model.elements.get(id) != before.elements.get(id)));
    for id in ids(h, "component").into_iter().chain(ids(h, "viewport")) {
        assert_eq!(h.state().session.model.elements.get(id), before.elements.get(id));
    }
    press(h, "Вернуться к листу · К-67");
    h.get_by_label("Ошибок компоновки нет");
    assert!(pdf(h, "after.pdf") != original);
    if let Some(d) = out {
        h.render().unwrap().save(d.join("after.png")).unwrap();
    }
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_ios5_dark_dense_move_tag_and_recheck() {
    let mut h = app(&ios5_dense_script());
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(1280., 800.));
    check_ios5_dense(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_dense_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_ios5_dense(&mut focus_render_plan(&ios5_dense_script()), Some(&out));
}

#[test]
fn focus_ios5_dark_dense_choose_covered_tag_by_name() {
    let mut h = app(&ios5_dense_script().replace("[-1450,1200]", "[-1550,1200]"));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(1280., 800.));
    let paper = ids(&h, "sheet")[0];
    let tags = ids(&h, "tag");
    let before = h.state().session.model.clone();
    h.state_mut().open_sheet(Sheet::Paper(paper));
    h.run();
    press(&mut h, "Проверить комплект");
    press(&mut h, "Показать на виде");
    press(&mut h, "К-08");
    assert_eq!(h.state().selection, [tags[1]]);
    key(&mut h, Key::Escape);
    assert_eq!(h.state().session.model, before);
    press(&mut h, "К-07");
    assert_eq!(h.state().selection, [tags[0]]);
    click(&mut h, P2(1700., 3800.));
    h.get_by_label("Марки разнесены");
    let m = &h.state().session.model;
    assert_ne!(m.elements.get(tags[0]), before.elements.get(tags[0]));
    assert_eq!(m.elements.get(tags[1]), before.elements.get(tags[1]));
    press(&mut h, "Вернуться к листу · К-67");
    h.get_by_label("Ошибок компоновки нет");
    press(&mut h, "Отменить");
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_ios5_dark_dense_leader_text_and_paper_scale() {
    for (first, second, scale, issue) in [
        ("[1500,1200]", "[-3000,2400]", 100, Some("Выноска пересекает марку")),
        ("[1500,500]", "[-3000,2400]", 100, None),
        ("[1200,1200]", "[-1200,1200]", 100, Some("Наложение марок")),
        ("[1200,1200]", "[-1200,1200]", 50, None),
    ] {
        let script = ios5_dense_script()
            .replace("[1450,1200]", first)
            .replace("[-1450,1200]", second)
            .replace("\"scale\":100", &format!("\"scale\":{scale}"));
        let mut h = app(&script);
        h.state_mut().use_desktop_settings(None);
        h.state_mut().lang = crate::lang::Lang::Russian;
        let paper = ids(&h, "sheet")[0];
        h.state_mut().open_sheet(Sheet::Paper(paper));
        h.run();
        assert!(crate::style::dark_focus());
        press(&mut h, "Проверить комплект");
        if let Some(reason) = issue {
            h.get_by_label(&format!("К-67 · К-07 и К-08 · {reason}"));
        } else {
            h.get_by_label("Ошибок компоновки нет");
        }
    }
}

const SECOND_PLAN: &str = "Видеонаблюдение. План первого этажа. Восточное крыло";
const LEFT_MARK: &str = "ИОС5-ВН-ШТК1-1.31-КАМЕРА-007";
const RIGHT_MARK: &str = "ИОС5-ВН-ШТК1-1.31-КАМЕРА-008";

fn ios5_multi_script() -> String {
    let base = ios5_dense_script().replace("К-07", LEFT_MARK).replace("К-08", RIGHT_MARK).replace("[160,145]", "[95,165]");
    format!(
        r#"{base}
duplicate_view {{"view":"Level 1","name":"{SECOND_PLAN}"}}
tag {{"id":"@left","level":"{SECOND_PLAN}","label":"Mark","offset":[1450,1200],"leader":true}}
tag {{"id":"@right","level":"{SECOND_PLAN}","label":"Mark","offset":[-1450,1200],"leader":true}}
place {{"sheet":"К-67","view":"{SECOND_PLAN}","at":[290,165],"scale":75}}"#
    )
}

fn check_ios5_multi(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    h.set_size(vec2(903., 600.));
    let paper = ids(h, "sheet")[0];
    let original = h.state().session.model.clone();
    let second = original.view_named(SECOND_PLAN).unwrap();
    h.state_mut().open_sheet(Sheet::Paper(paper));
    h.run();
    assert!(crate::style::dark_focus());
    let area = h.state().view_rect;
    press(h, "Проверить комплект");
    if let Some(d) = out {
        h.render().unwrap().save(d.join("review.png")).unwrap();
    }
    let go = format!("Показать · {SECOND_PLAN}");
    h.get_by_label(&go).scroll_to_me();
    h.run();
    let button = h.get_by_label(&go).rect();
    assert!(h.state().options_rect.contains_rect(button), "{button:?} {:?}", h.state().options_rect);
    h.hover_at(button.center());
    h.run();
    if let Some(d) = out {
        h.render().unwrap().save(d.join("second.png")).unwrap();
    }
    let pair = format!("{LEFT_MARK}\n{RIGHT_MARK}");
    let marker = h
        .output()
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == pair && area.contains(t.pos) => {
                Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
            }
            _ => None,
        })
        .unwrap();
    assert!(area.contains_rect(marker.expand(4.)), "{marker:?} {area:?}");
    assert!(h.output().shapes.iter().any(|s| matches!(&s.shape,egui::Shape::Circle(c) if c.radius==14. && c.center.x>area.center().x)));
    press(h, &go);
    assert_eq!(h.state().sheet, Sheet::Plan(second));
    h.get_by_label("Масштаб на листе · 1 : 75");
    let back = "Вернуться к листу · К-67";
    if let Some(d) = out {
        h.render().unwrap().save(d.join("plan.png")).unwrap();
    }
    for name in [LEFT_MARK, RIGHT_MARK, back] {
        let button = h.get_by_role_and_label(Role::Button, name).rect();
        assert!(h.state().options_rect.contains_rect(button), "{name} {button:?} {:?}", h.state().options_rect);
        assert!(button.height() < 34., "{name} {button:?}");
    }
    press(h, back);
    assert_eq!(h.state().sheet, Sheet::Paper(paper));
    assert_eq!(h.state().view_rect, area);
    press(h, "Показать · Уровень 1");
    assert_eq!(h.state().sheet, Sheet::Plan(original.levels()[0].0));
    h.get_by_label("Масштаб на листе · 1 : 100");
    assert_eq!(h.state().session.model, original);
}

#[test]
fn focus_ios5_dark_multi_navigates_to_exact_placement_and_back() {
    let mut h = app(&ios5_multi_script());
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_ios5_multi(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_multi_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_ios5_multi(&mut focus_render_plan(&ios5_multi_script()), Some(&out));
}

fn ios5_set_script() -> String {
    format!(
        r#"{}
sheet {{"name":"Титульный лист","number":"К-01"}}
sheet {{"name":"Схема","number":"К-68"}}
place {{"sheet":"К-68","view":"Level 2","at":[110,59],"scale":100}}
sheet {{"name":"Вне комплекта","number":"К-99"}}"#,
        ios5_dense_script()
    )
}

fn check_ios5_set(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    h.set_size(vec2(1280., 800.));
    let [plan, title, diagram, other]: [_; 4] = ids(h, "sheet").try_into().unwrap();
    let level = h.state().session.model.levels()[0].0;
    h.state_mut().session.execute("print_set", &json!({"name":"ИОС5","views":[title,level,plan,diagram],"first_sheet":"66"})).unwrap();
    h.state_mut().open_sheet(Sheet::Paper(title));
    h.run();
    assert!(crate::style::dark_focus());
    let before = h.state().session.model.clone();
    press(h, "Проверить комплект");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("order.png")).unwrap();
    }
    h.get_by_label("Листов 3 · Замечаний 2");
    let [a, b, c] =
        ["Лист 66 · Титульный лист", "Лист 67 · План видеонаблюдения", "Лист 68 · Схема"].map(|label| h.get_by_label(label).rect().top());
    assert!(a < b && b < c);
    let (_, reason) = bimcraft_core::sheet::check_layout_in(&before, diagram, bimcraft_core::language::Language::Russian).unwrap_err();
    h.get_by_label(&reason);
    let outside = "Лист К-99 · Вне комплекта";
    assert!(h.query_by_label(outside).is_none());
    press(h, "Только с замечаниями");
    assert!(h.query_by_label("Лист 66 · Титульный лист").is_none());
    press(h, "Показать · Уровень 1");
    assert_eq!(h.state().sheet, Sheet::Plan(level));
    press(h, "Вернуться к листу · 67");
    assert_eq!(h.state().sheet, Sheet::Paper(plan));
    assert!(h.query_by_label("Лист 66 · Титульный лист").is_none());
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("return.png")).unwrap();
    }
    press(h, "Комплект · ИОС5");
    press(h, "Все листы проекта");
    h.get_by_label("Листов 4 · Замечаний 2");
    press(h, outside);
    assert_eq!(h.state().sheet, Sheet::Paper(other));
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_ios5_dark_set_review_scope_and_order() {
    let mut h = app(&ios5_set_script());
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_ios5_set(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_set_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_ios5_set(&mut focus_render_plan(&ios5_set_script()), Some(&out));
}

pub(super) fn ios5_crop_script() -> String {
    format!(
        r#"{BOX}
modify {{"id":100000,"view_range":{{"top":3000,"cut":2900}}}}
@camera = component {{"family":"Camera","at":[3500,2500]}}
parameter {{"name":"Mark","kind":"text","categories":["component"]}}
modify {{"id":"@camera","params":{{"Mark":"К-07"}}}}
tag {{"id":"@camera","label":"Mark","offset":[1900,400],"leader":true}}
crop {{"view":"Level 1","region":[[0,0],[4400,5000]]}}
sheet {{"name":"План видеонаблюдения","number":"К-67"}}
place {{"sheet":"К-67","view":"Level 1","at":[160,145],"scale":50}}"#
    )
}

fn check_ios5_crop(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    h.run();
    assert!(crate::style::dark_focus());
    let plan = h.state().plan_key().unwrap();
    let paper = ids(h, "sheet")[0];
    let tag = ids(h, "tag")[0];
    let camera = ids(h, "component")[0];
    let vp = ids(h, "viewport")[0];
    let before = h.state().session.model.clone();
    let printed = |h: &Harness<BimApp>| bimcraft_core::sheet::draw_view(&h.state().session.model, plan, 50.).unwrap().owners;
    let pdf = |h: &mut Harness<BimApp>, name: &str| {
        let temp = tempfile::tempdir().unwrap();
        let path = out.unwrap_or(temp.path()).join(name);
        h.state_mut().session.execute("export", &json!({"format":"pdf","view":paper,"path":path,"overwrite":true})).unwrap();
        std::fs::read(path).unwrap()
    };
    let owners = printed(h);
    assert!(owners.contains(&Some(camera)));
    assert!(!owners.contains(&Some(tag)));
    h.state_mut().open_sheet(Sheet::Paper(paper));
    h.run();
    let prior = pdf(h, "before.pdf");
    press(h, "Проверить комплект");
    h.get_by_label("К-67 · К-07 · Марка за границей вида");
    if let Some(d) = out {
        h.render().unwrap().save(d.join("warning.png")).unwrap();
    }
    press(h, "Показать на виде");
    h.get_by_label("Масштаб на листе · 1 : 50");
    h.get_by_label("Растяните рамку вида за отмеченную точку.");
    assert!(h.query_by_label("Изменить фильтр вида").is_none());
    assert_eq!(h.state().sheet, Sheet::Plan(plan));
    assert_eq!(h.state().session.model, before);
    assert!(pdf(h, "review.pdf") == prior);
    if let Some(d) = out {
        h.render().unwrap().save(d.join("plan.png")).unwrap();
    }
    drag(h, P2(4400., 2500.), P2(6100., 2500.));
    assert!(printed(h).contains(&Some(tag)));
    h.get_by_label("К-07 · Марка видна на листе");
    press(h, "Вернуться к листу · К-67");
    h.get_by_label("Ошибок компоновки нет");
    assert_eq!(h.state().sheet, Sheet::Paper(paper));
    for id in [camera, tag, vp] {
        assert_eq!(h.state().session.model.elements.get(id), before.elements.get(id));
    }
    assert!(pdf(h, "after.pdf") != prior);
    if let Some(d) = out {
        h.render().unwrap().save(d.join("after.png")).unwrap();
    }
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_ios5_dark_crop_mark_review_returns_after_drag() {
    let mut h = app(&ios5_crop_script());
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(1280., 800.));
    check_ios5_crop(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_crop_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_ios5_crop(&mut focus_render_plan(&ios5_crop_script()), Some(&out));
}

#[test]
fn focus_ios5_dark_crop_keeps_edge_marks_and_skips_unprinted_hosts() {
    let mut h = app(&ios5_crop_script());
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    let paper = ids(&h, "sheet")[0];
    let camera = ids(&h, "component")[0];
    let tag = ids(&h, "tag")[0];
    h.state_mut().open_sheet(Sheet::Paper(paper));
    h.run();
    assert!(crate::style::dark_focus());
    for (limit, visible) in [(5400., true), (2000., false)] {
        h.state_mut().run("crop", json!({"view":"Level 1","region":[[0,0],[limit,5000]]})).unwrap();
        h.run();
        let m = &h.state().session.model;
        let drawing = bimcraft_core::sheet::draw_view(m, m.levels()[0].0, 50.).unwrap();
        assert_eq!(drawing.owners.contains(&Some(tag)), visible);
        press(&mut h, "Проверить комплект");
        assert!(h.query_by_label("Показать на виде").is_none());
    }
    h.state_mut().run("crop", json!({"view":"Level 1","region":[[0,0],[4400,5000]]})).unwrap();
    h.state_mut().run("graphics", json!({"view":"Level 1","hide_elements":[camera]})).unwrap();
    h.run();
    press(&mut h, "Проверить комплект");
    assert!(h.query_by_label("Показать на виде").is_none());
}

#[test]
fn focus_ios5_dark_crop_keeps_the_needed_grip_on_screen() {
    let mut h = app(&ios5_crop_script().replace("[4400,5000]", "[4400,36000]").replace("\"scale\":50", "\"scale\":250"));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(1280., 800.));
    let paper = ids(&h, "sheet")[0];
    h.state_mut().open_sheet(Sheet::Paper(paper));
    h.run();
    press(&mut h, "Проверить комплект");
    press(&mut h, "Показать на виде");
    h.get_by_label("Масштаб на листе · 1 : 250");
    for p in [P2(5400., 2900.), P2(4400., 18000.)] {
        assert!(h.state().view_rect.shrink(10.).contains(h.state().screen(p)));
    }
}

pub(super) fn d1_plan() -> String {
    format!(
        r#"{BOX}
@camera = component {{"family":"Camera","at":[3500,2500]}}
parameter {{"name":"Mark","kind":"text","categories":["component"]}}
modify {{"id":"@camera","params":{{"Mark":"К-07"}}}}
tag {{"id":"@camera","label":"Mark","offset":[500,300]}}
filter {{"name":"Камеры","categories":["component"],"rules":[{{"field":"Mark","op":"equals","value":"К-07"}}]}}
graphics {{"view":"Level 1","filters":[{{"filter":"Камеры","hidden":true}}]}}
graphics {{"view":"Level 2","filters":[{{"filter":"Камеры","hidden":true}}]}}
sheet {{"name":"Наблюдение","number":"А-07"}}
place {{"sheet":"А-07","view":"Level 1","at":[160,145],"scale":100}}"#
    )
}

fn check_d1(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    let plan = h.state().plan_key().unwrap();
    let paper = ids(h, "sheet")[0];
    let tag = ids(h, "tag")[0];
    let before = h.state().session.model.clone();
    let camera = ids(h, "component")[0];
    let vp = ids(h, "viewport")[0];
    let pdf = |h: &mut Harness<BimApp>| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("review.pdf");
        h.state_mut().session.execute("export", &json!({"format":"pdf","view":"А-07","path":path})).unwrap();
        let bytes = std::fs::read(path).unwrap();
        assert!(bytes.starts_with(b"%PDF"));
        bytes
    };
    h.state_mut().open_sheet(Sheet::Paper(paper));
    h.run();
    h.state_mut().zoom_view(1.4);
    h.state_mut().canvas.centre(paper, P2(135., 126.));
    h.run();
    let framing = |h: &Harness<BimApp>| {
        let v = h.state().canvas.view(paper).unwrap();
        (v.cx, v.cy, v.scale)
    };
    let prior = framing(h);
    let original = pdf(h);
    press(h, "Проверить комплект");
    h.get_by_label_contains("А-07 · К-07");
    assert!(painted_text(h).iter().any(|s| s == "К-07"));
    assert!(original == pdf(h));
    if let Some(path) = out {
        h.render().unwrap().save(path.join("warning.png")).unwrap();
    }
    press(h, "Показать на виде");
    assert_eq!(h.state().sheet, Sheet::Plan(plan));
    assert_eq!(h.state().session.model, before);
    assert!(!bimcraft_core::graphics::Look::of(&before, plan).shows(camera));
    assert!(painted_text(h).iter().any(|s| s == "К-07"));
    assert!(original == pdf(h));
    press(h, "Изменить фильтр вида");
    h.get_by_label("Объектов по фильтру · 1");
    if let Some(path) = out {
        h.render().unwrap().save(path.join("filter.png")).unwrap();
    }
    press(h, "Показать только на этом виде");
    let m = &h.state().session.model;
    assert!(bimcraft_core::graphics::Look::of(m, plan).shows(camera));
    assert!(bimcraft_core::graphics::graphics_of(m, 100001u64).unwrap().filters[0].over.hidden);
    assert_eq!(ids(h, "tag"), [tag]);
    assert_eq!(m.elements.get(vp), before.elements.get(vp));
    assert_eq!(m.elements.get(camera), before.elements.get(camera));
    let drawing = bimcraft_core::render::draw(m, plan, h.state().canvas.view(plan).unwrap());
    assert!(drawing.owners.contains(&Some(tag)));
    press(h, "Вернуться к листу · А-07");
    assert_eq!(h.state().sheet, Sheet::Paper(paper));
    assert_eq!(framing(h), prior);
    h.get_by_label("Ошибок компоновки нет");
    assert!(h.query_by_label("Показать на виде").is_none());
    let corrected = pdf(h);
    assert!(original != corrected);
    if let Some(path) = out {
        h.render().unwrap().save(path.join("returned.png")).unwrap();
        std::fs::write(path.join("sheet.pdf"), corrected).unwrap();
    }
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_d1_view_filter_preserves_paper_and_tag() {
    let mut h = app(&d1_plan());
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(1280., 800.));
    h.run();
    check_d1(&mut h, None);
}

#[test]
#[ignore]
fn focus_d1_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_d1(&mut focus_render_plan(&d1_plan()), Some(&out));
}

#[test]
fn focus_d1_template_filter_and_manual_hiding_are_not_local_fixes() {
    let mut h = app(&format!(
        r#"{}
template {{"name":"Общий","from":"Level 1","controls":["filters"]}}
graphics {{"view":"Level 1","template":"Общий"}}"#,
        d1_plan()
    ));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    let paper = ids(&h, "sheet")[0];
    h.state_mut().open_sheet(Sheet::Paper(paper));
    h.run();
    let before = h.state().session.model.clone();
    press(&mut h, "Проверить комплект");
    press(&mut h, "Показать на виде");
    h.get_by_label_contains("Локальная правка недоступна");
    assert!(h.query_by_label("Изменить фильтр вида").is_none());
    press(&mut h, "Вернуться к листу · А-07");
    assert_eq!(before, h.state().session.model);
    let host = ids(&h, "component")[0];
    h.state_mut().run("graphics", json!({"view":"Level 1","hide_elements":[host]})).unwrap();
    h.run();
    press(&mut h, "Проверить комплект");
    assert!(h.query_by_label("Показать на виде").is_none());
}

#[test]
fn focus_d1_group_filter_counts_scope_and_cancel_keeps_the_view() {
    let mut h = app(&format!(
        r#"{}
component {{"family":"Camera","at":[4500,2500]}}
filter {{"name":"Камеры","categories":["component"],"rules":[]}}"#,
        d1_plan()
    ));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 900.));
    let paper = ids(&h, "sheet")[0];
    h.state_mut().open_sheet(Sheet::Paper(paper));
    h.run();
    let before = h.state().session.model.clone();
    press(&mut h, "Проверить комплект");
    press(&mut h, "Показать на виде");
    press(&mut h, "Изменить фильтр вида");
    h.get_by_label("Объектов по фильтру · 2");
    press(&mut h, "Вернуться к листу · А-07");
    assert_eq!(h.state().session.model, before);
    h.get_by_label_contains("А-07 · К-07");
}

const D2_PLAN: &str = r#"
family {"name":"Camera","types":{"2700":{},"2800":{"Mounting Height":2800}}}
parameter {"name":"Mark","kind":"text","categories":["component"]}
@switch = component {"family":"Network Switch","at":[1000,1000]}
@a = component {"family":"Camera","type":"2700","at":[2000,1000]}
@b = component {"family":"Camera","type":"2700","at":[4000,1000]}
modify {"id":"@a","params":{"Mark":"К-01"}}
modify {"id":"@b","params":{"Mark":"К-02"}}
tag {"ids":["@a","@b"],"label":"Mark","offset":[300,200]}
@wall = wall {"points":[[3000,-1000],[3000,3000]],"height":3000}
@tray = cable_carrier {"points":[[1000,500],[4000,500]],"offset":1800,"type":"Tray 100 x 50"}
@wire = wire {"in_carrier":"@tray.ids.0","system":"sot"}
passage {"host":"@wall.ids.0","route":"@tray.ids.0","insert":"D110","seal":"Seal","width":500,"height":400}
electrical_line {"source":"@switch","devices":["@a","@b"],"profile":"sot","segments":["@wire.ids.0"]}
"#;

fn d2_reports(session: &mut Session) -> [serde_json::Value; 4] {
    [
        session.execute("electrical_specification", &json!({})).unwrap(),
        session.execute("electrical_line_diagram", &json!({"mode":"full"})).unwrap(),
        session.execute("cable_journal", &json!({"scope":"project"})).unwrap(),
        session.execute("electrical_line_table", &json!({})).unwrap(),
    ]
}

fn check_d2(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    let devices = ids(h, "component");
    let (a, b) = (devices[1], devices[2]);
    let before = h.state().session.model.clone();
    let [spec, _, journal, _] = d2_reports(&mut h.state_mut().session);
    let rows = spec["items"].as_array().unwrap();
    assert!(rows.iter().any(|r| (r["elements"] == json!([a, b]) || r["elements"] == json!([b, a])) && r["quantity"] == 2.), "{rows:?}");
    assert_eq!(spec["work"].as_array().unwrap().len(), 2);
    press(h, "Листы");
    press(h, "Спецификация и ВОР");
    if let Some(path) = out {
        h.render().unwrap().save(path.join("spec.png")).unwrap();
    }
    h.get_by_label("Камера: 2700");
    press(h, "На плане · 2");
    let mut selected = h.state().selection.clone();
    selected.sort_unstable();
    assert_eq!(selected, vec![a, b]);
    assert!(h.state().specification.is_none());
    h.get_by_label("Состав строки · 2");
    let label = format!("К-02 · Камера · 2700 · №{b}");
    assert!(h.state().options_rect.contains_rect(h.get_by_label(&label).rect()));
    if let Some(path) = out {
        h.render().unwrap().save(path.join("members.png")).unwrap();
    }
    press(h, &label);
    assert_eq!(h.state().selection, vec![b]);
    assert_eq!(h.state().session.model, before);
    h.get_by_role_and_label(Role::ComboBox, "Выбор типа").click();
    h.run();
    press(h, "Камера: 2800");
    press(h, "Сохранить высоту");
    assert_eq!(h.state().session.model.elements.get(a), before.elements.get(a));
    let typed = h.state().session.model.clone();
    press(h, "Маркировка оборудования");
    pick(h, Role::RadioButton, "Перенумеровать");
    pick(h, Role::CheckBox, "Проектный адрес");
    press(h, "Предпросмотр");
    h.get_by_label("К-02 → CAM-001");
    if let Some(path) = out {
        h.render().unwrap().save(path.join("mark.png")).unwrap();
    }
    h.get_all_by_label("Применить").find(|button| !button.accesskit_node().is_disabled()).unwrap().click();
    h.run();
    key(h, Key::Escape);
    let after = d2_reports(&mut h.state_mut().session);
    let updated = after[0]["items"].as_array().unwrap();
    for (id, ty) in [(a, "2700"), (b, "2800")] {
        assert!(
            updated.iter().any(|r| r["elements"] == json!([id]) && r["quantity"] == 1. && r["name"] == format!("Camera: {ty}")),
            "{updated:?}"
        );
        let mark = if id == a { "К-01" } else { "CAM-001" };
        let m = &h.state().session.model;
        let tag = find(h, |e| matches!(e, Element::Tag(t) if t.host == gid(h, id)));
        let Element::Tag(tag) = m.elements.get(tag).unwrap() else { unreachable!() };
        assert_eq!(m.tag_text(tag), mark);
        assert!(after[3]["rows"].as_array().unwrap().iter().any(|r| r[6] == id && r[8] == mark && r[10] == ty));
        assert!(
            after[1]["segments"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|seg| seg["items"].as_array().unwrap())
                .any(|i| i["ids"] == json!([id]) && i["type_name"] == ty && i["marks"][0] == mark),
            "{:?}",
            after[1]
        );
    }
    assert_eq!(journal["rows"][0]["length"], 3000.);
    assert_eq!(after[2], journal);
    let work = |s: &serde_json::Value| {
        s["work"].as_array().unwrap().iter().map(|v| json!([v["work"], v["material"], v["mark"], v["quantity"]])).collect::<Vec<_>>()
    };
    assert_eq!(work(&after[0]), work(&spec));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cameras.bimc");
    h.state_mut().session.execute("save", &json!({"path":path})).unwrap();
    let mut reopened = Session::new();
    reopened.execute("open", &json!({"path":path})).unwrap();
    assert_eq!(d2_reports(&mut reopened), after);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(h.state().session.model, typed);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_d2_spec_members_type_diagram_work_and_reopen() {
    let mut h = app(D2_PLAN);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 900.));
    h.run();
    check_d2(&mut h, None);
}

#[test]
#[ignore]
fn focus_d2_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_d2(&mut focus_render_plan(D2_PLAN), Some(&out));
}

const LONG_CAMERA: &str = "Видеокамера купольная антивандальная с инфракрасной подсветкой для наружной установки, объектив 2,8 мм";
const LONG_ALTERNATIVE: &str = "Видеокамера купольная антивандальная с инфракрасной подсветкой для наружной установки, объектив 6 мм";

fn long_types() -> String {
    format!(r#"family {{"name":"Camera","types":{{"{LONG_CAMERA}":{{}},"{LONG_ALTERNATIVE}":{{}}}}}}"#)
}

fn check_large_type(h: &mut Harness<BimApp>, out: Option<&std::path::Path>, light: bool) {
    h.state_mut().theme_wanted = Some(if light { egui::ThemePreference::Light } else { egui::ThemePreference::Dark });
    h.state_mut().light_canvas = light;
    h.set_size(vec2(903., 900.));
    h.run();
    h.ctx.style_mut_of(if light { egui::Theme::Light } else { egui::Theme::Dark }, |s| {
        for font in s.text_styles.values_mut() {
            font.size *= 1.5;
        }
    });
    h.run();
    let before = h.state().session.model.clone();
    press(h, "Прибор");
    press(h, "Камера");
    let theme = if light { "light" } else { "dark" };
    let shot = |h: &mut Harness<BimApp>, name: &str| {
        if let Some(dir) = out {
            h.render().unwrap().save(dir.join(format!("{theme}-{name}.png"))).unwrap();
        }
    };
    shot(h, "start");
    let combo = h.get_by_role_and_label(Role::ComboBox, "Тип:");
    combo.click();
    h.run();
    shot(h, "list");
    let rect = h.get_by_label(LONG_ALTERNATIVE).rect();
    assert!(h.ctx.content_rect().contains_rect(rect), "{rect:?}");
    press(h, LONG_ALTERNATIVE);
    assert_eq!(h.state().component.as_ref().unwrap().1, LONG_ALTERNATIVE);
    let bounds = h.state().options_rect.expand(1.);
    let field = h.get_by_role_and_label(Role::TextInput, "Высота от этажа").rect();
    assert!(bounds.contains_rect(field), "{bounds:?} {field:?}");
    type_into(h, "Высота от этажа", "2,8 м");
    h.set_size(vec2(602., 600.));
    h.run();
    shot(h, "narrow");
    let height = h.get_by_role_and_label(Role::TextInput, "Высота от этажа");
    assert_eq!(height.value().as_deref(), Some("2,8 м"));
    assert!(h.ctx.content_rect().contains_rect(height.rect()));
    let popup = h.ctx.memory(|m| m.area_rect(egui::Id::new("focus-overlay").with(false))).unwrap();
    assert!((popup.width() - 240.).abs() < 1., "{popup:?}");
    assert!(h.get_all_by_label("Свойства").any(|n| n.rect().top() > height.rect().bottom() && n.rect().right() <= popup.right()));
    h.get_by_role_and_label(Role::ComboBox, "Тип:").click();
    h.run();
    shot(h, "narrow-list");
    for ty in [LONG_CAMERA, LONG_ALTERNATIVE] {
        let row = h.get_by_label(ty).rect();
        assert!(h.ctx.content_rect().contains_rect(row), "{row:?}");
    }
    key(h, Key::Escape);
    assert_eq!(h.state().session.model, before);
    assert_eq!(h.state().component.as_ref().unwrap().1, LONG_ALTERNATIVE);
    h.set_size(vec2(903., 900.));
    h.run();
    let level = h.state().plan_level().unwrap();
    h.state_mut().place_component(level, P2(2000., 1500.), false);
    h.state_mut().set_tool(Tool::Modify);
    h.state_mut().selection = ids(h, "component");
    h.run();
    let selector = h.get_by_role_and_label(Role::ComboBox, "Выбор типа");
    selector.scroll_to_me();
    h.run();
    shot(h, "selected");
    let height = h.get_by_role_and_label(Role::TextInput, "Высота от этажа");
    assert!(height.rect().width() >= 104. && h.state().options_rect.expand(1.).contains_rect(height.rect()), "{:?}", height.rect());
    assert_eq!(height.value().as_deref(), Some("2800 мм"));
    let selector = h.get_by_role_and_label(Role::ComboBox, "Выбор типа");
    assert!(h.state().options_rect.expand(1.).contains_rect(selector.rect()), "{:?} {:?}", h.state().options_rect, selector.rect());
}

#[test]
fn focus_large_type_and_large_text() {
    for light in [false, true] {
        let mut h = app(&long_types());
        h.state_mut().use_desktop_settings(None);
        h.state_mut().lang = crate::lang::Lang::Russian;
        check_large_type(&mut h, None, light);
    }
}

#[test]
#[ignore]
fn focus_large_type_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    for light in [false, true] {
        check_large_type(&mut focus_render_plan(&long_types()), Some(&out), light);
    }
}

fn check_narrow_scale(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    h.set_size(vec2(680., 800.));
    let plan = h.state().plan_key().unwrap();
    let s = &mut h.state_mut().session;
    s.script(
        r#"sheet {"name":"Общие данные"}
sheet {"name":"План сетей связи"}
place {"sheet":"A102","view":"Level 1","at":[110,59]}"#,
    )
    .unwrap();
    let sheets = ids(h, "sheet");
    let vp = ids(h, "viewport")[0];
    h.state_mut().session.execute("print_set", &json!({"name":"ИОС5","views":sheets,"first_sheet":"66"})).unwrap();
    h.state_mut().open_sheet(Sheet::Paper(sheets[0]));
    h.run();
    h.ctx.style_mut_of(egui::Theme::Dark, |s| {
        for font in s.text_styles.values_mut() {
            font.size *= 1.5;
        }
    });
    h.run();
    let before = h.state().session.model.clone();
    let original_scale = bimcraft_core::graphics::scale_of(&before, plan);
    let (target, reason) =
        bimcraft_core::sheet::check_layout_in(&before, sheets[1], bimcraft_core::language::Language::Russian).unwrap_err();
    assert_eq!(target, Some(vp));
    let shot = |h: &mut Harness<BimApp>, name: &str| {
        if let Some(dir) = out {
            h.render().unwrap().save(dir.join(format!("{name}.png"))).unwrap();
        }
    };
    shot(h, "start");
    visible_in_options(h, "Проверить комплект");
    press(h, "Проверить комплект");
    shot(h, "check");
    visible_in_options(h, &reason);
    press(h, "Только с замечаниями");
    shot(h, "filtered");
    let issue = h.get_by_label(&reason).rect();
    assert!(h.state().options_rect.contains_rect(issue), "{issue:?} {:?}", h.state().options_rect);
    h.get_by_label(&reason).click();
    h.run();
    shot(h, "selected");
    assert_eq!(h.state().selection, [vp]);
    assert_eq!(h.state().sheet, Sheet::Paper(sheets[1]));
    assert_eq!(h.state().session.model, before);
    press(h, "К замечаниям · 1");
    assert!(h.state().selection.is_empty());
    assert!(h.query_by_label("Лист 66 · Общие данные").is_none());
    press(h, &reason);
    assert_eq!(h.state().selection, [vp]);
    let coords = h.get_by_role_and_label(Role::TextInput, "Координаты");
    assert!(h.state().options_rect.contains_rect(coords.rect()));
    coords.focus();
    h.run();
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.get_by_role_and_label(Role::TextInput, "Координаты").type_text("110, 150");
    h.run();
    key(h, Key::Enter);
    assert_eq!(field(h, vp, "at"), json!([110.0, 150.0]));
    key(h, Key::Escape);
    press(h, "Проверить комплект");
    shot(h, "clean");
    visible_in_options(h, "Ошибок компоновки нет");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(h.state().session.model, before);
    assert!(h.query_by_label("Ошибок компоновки нет").is_none());
    press(h, "Проверить комплект");
    press(h, &reason);
    let label = "Масштаб на листе (1 : n)";
    for scale in [50, 200] {
        let input = h.get_by_role_and_label(Role::TextInput, label);
        let rect = input.rect();
        assert!(h.state().options_rect.contains_rect(rect), "{rect:?} {:?}", h.state().options_rect);
        input.focus();
        h.run();
        h.key_press_modifiers(Modifiers::COMMAND, Key::A);
        h.get_by_role_and_label(Role::TextInput, label).type_text(&scale.to_string());
        h.run();
        key(h, Key::Enter);
        shot(h, if scale == 50 { "scale50" } else { "changed" });
        visible_in_options(h, "Применить");
        assert!(h.state().options_rect.contains_rect(h.get_by_role_and_label(Role::TextInput, label).rect()));
        assert_eq!(field(h, vp, "follow_scale"), json!(false));
        assert_eq!(field(h, vp, "scale"), json!(scale as f64));
        assert_eq!(bimcraft_core::graphics::scale_of(&h.state().session.model, plan), original_scale);
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run();
        assert_eq!(h.state().session.model, before);
    }
    key(h, Key::Escape);
    h.run();
    shot(h, "undo");
    assert_eq!(h.state().sheet, Sheet::Paper(sheets[1]));
    assert!(h.state().selection.is_empty());
    assert_eq!(h.state().session.model, before);
}
#[test]
fn focus_ios5_dark_narrow_scale() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_narrow_scale(&mut h, None);
}
#[test]
#[ignore]
fn focus_ios5_dark_narrow_scale_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_narrow_scale(&mut focus_render_plan(BOX), Some(&out));
}

fn check_camera_narrow(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    h.state_mut().session.execute("family", &json!({"name":"Camera","types":{"2700":{},"3200":{"Mounting Height":3200}}})).unwrap();
    narrow_large_text(h);
    let shot = |h: &mut Harness<BimApp>, name: &str| {
        if let Some(dir) = out {
            h.render().unwrap().save(dir.join(format!("{name}.png"))).unwrap();
        }
    };
    press(h, "Прибор");
    shot(h, "tools");
    press(h, "Камера");
    shot(h, "start");
    let height = "Высота от этажа";
    let field = h.get_by_role_and_label(Role::TextInput, height).rect();
    let mount = h.get_by_label("Привязка к стене стороной крепления").rect();
    let start = h.state().options_rect.expand(1.);
    assert!(start.contains_rect(field) && start.contains_rect(mount), "{start:?} {field:?} {mount:?}");
    type_into(h, height, "2,8 м");
    click(h, P2(1500., 1500.));
    let camera = ids(h, "component")[0];
    assert_eq!(h.state().tool, Tool::Component);
    click(h, P2(2500., 1500.));
    let devices = ids(h, "component");
    assert_eq!(devices.len(), 2);
    for id in devices {
        assert!(matches!(h.state().session.model.elements.get(id),Some(Element::Component(c)) if c.offset==100.));
    }
    key(h, Key::Escape);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(ids(h, "component"), [camera]);
    click(h, P2(1500., 1500.));
    assert_eq!(h.state().selection, [camera]);
    shot(h, "selected");
    let before = h.state().session.model.clone();
    let panel = h.ctx.memory(|m| m.area_rect(egui::Id::new("focus-overlay").with(false))).unwrap();
    assert!((panel.width() - 240.).abs() < 1., "{panel:?}");
    let hint = h.ctx.memory(|m| m.area_rect(egui::Id::new("focus-terminal-preview").with("hint"))).unwrap();
    assert!(!panel.intersects(hint), "{panel:?} {hint:?}");
    press(h, "Свернуть панель инструментов");
    press(h, "Развернуть панель инструментов");
    type_into(h, height, "2,9 м");
    shot(h, "draft");
    for label in ["Z  2900 мм", "Δ +100 мм"] {
        let rect = h.get_by_label(label).rect();
        assert!(h.state().options_rect.expand(1.).contains_rect(rect), "{label} {rect:?}");
    }
    key(h, Key::Escape);
    assert_eq!(h.state().session.model, before);
    let selector = h.get_by_role_and_label(Role::ComboBox, "Выбор типа");
    let edit = h.get_by_role_and_label(Role::TextInput, height);
    let passport = h.get_by_label("Паспорт типа").rect();
    assert_eq!(edit.value().as_deref(), Some("2800 мм"));
    let bounds = h.state().options_rect.expand(1.);
    assert!(
        [selector.rect(), edit.rect(), passport].iter().all(|r| bounds.contains_rect(*r)),
        "{bounds:?} {:?} {:?} {passport:?} start {field:?} {mount:?}",
        selector.rect(),
        edit.rect()
    );
    selector.click();
    h.run();
    h.get_by_label("Камера: 3200").click();
    h.run();
    shot(h, "type");
    h.get_by_label("Высота установки · 2700 мм → 3200 мм");
    press(h, "Сохранить высоту");
    assert!(matches!(h.state().session.model.elements.get(camera),Some(Element::Component(c)) if c.offset == -400. && c.type_name=="3200"));
    assert_eq!(h.get_by_role_and_label(Role::TextInput, height).value().as_deref(), Some("2800 мм"));
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(h.state().session.model, before);
    h.get_by_label("Паспорт типа").click();
    h.run();
    shot(h, "passport");
    assert!(h.get_by_label("Затронуто экземпляров · 1").rect().height() < 32.);
    h.get_by_label("Корпус и УГО").click();
    h.run();
    shot(h, "symbol");
    for label in ["Корпус прибора · мм", "УГО на чертеже · мм", "Сбросить УГО", "Сохранить паспорт"]
    {
        let rect = h.get_by_label(label).rect();
        assert!(h.ctx.content_rect().contains_rect(rect), "{label} {rect:?}");
    }
    key(h, Key::Escape);
    assert_eq!(h.state().selection, [camera]);
    assert_eq!(h.state().session.model, before);
}
#[test]
fn focus_ios5_dark_camera_narrow() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_camera_narrow(&mut h, None);
}
#[test]
#[ignore]
fn focus_ios5_dark_camera_narrow_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_camera_narrow(&mut focus_render_plan(BOX), Some(&out));
}

fn check_group_narrow(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    narrow_large_text(h);
    let shot = |h: &mut Harness<BimApp>, name: &str| {
        if let Some(dir) = out {
            h.render().unwrap().save(dir.join(format!("{name}.png"))).unwrap();
        }
    };
    press(h, "Прибор");
    press(h, "Камера");
    let level = h.state().plan_level().unwrap();
    let cameras = camera_group(h, level);
    let before = h.state().session.model.clone();
    shot(h, "group");
    let bounds = h.state().options_rect.expand(1.);
    let field = h.get_by_role_and_label(Role::TextInput, "ΔZ").rect();
    assert!(bounds.contains_rect(field), "{bounds:?} {field:?}");
    let panel = h.ctx.memory(|m| m.area_rect(egui::Id::new("focus-overlay").with(false))).unwrap();
    assert!((panel.width() - 240.).abs() < 1., "{panel:?}");
    for label in ["Камера · 2700", "Правка 2 · Закреплено 1", "2700 мм … 2900 мм", "Сдвиг ΔZ", "Высота H"]
    {
        let rect = h.get_by_label(label).rect();
        assert!(bounds.contains_rect(rect), "{label} {rect:?}");
    }
    assert!(h.query_all_by_label("Уровень 1").any(|node| bounds.contains_rect(node.rect())));
    type_into(h, "ΔZ", "0,1 м");
    shot(h, "preview");
    for label in ["2800 мм … 3000 мм", "Изменить 2", "Отмена"] {
        let rect = h.get_by_label(label).rect();
        assert!(bounds.contains_rect(rect), "{label} {rect:?}");
    }
    key(h, Key::Escape);
    assert_eq!(h.state().selection, cameras);
    assert_eq!(h.state().session.model, before);
    press(h, "Разные значения");
    shot(h, "values");
    for label in ["База · 2700 мм", "2700 мм × 2", "2900 мм × 1"] {
        let rect = h.get_by_label(label).rect();
        assert!(bounds.contains_rect(rect), "{label} {rect:?}");
    }
    press(h, "Разные значения");
    type_into(h, "ΔZ", "150");
    press(h, "Высота H");
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "H").value().unwrap_or_default(), "");
    type_into(h, "H", "2,8 м");
    press(h, "Изменить 2");
    for (&id, expected) in cameras.iter().zip([100., 100., 0.]) {
        assert!(matches!(h.state().session.model.elements.get(id), Some(Element::Component(c)) if c.offset == expected));
    }
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(h.state().session.model, before);
    press(h, "Сдвиг ΔZ");
    type_into(h, "ΔZ", "100");
    key(h, Key::Enter);
    for (&id, expected) in cameras.iter().zip([100., 300., 0.]) {
        assert!(matches!(h.state().session.model.elements.get(id), Some(Element::Component(c)) if c.offset == expected));
    }
    assert!(h.state().session.model.is_pinned(cameras[2]));
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_ios5_dark_group_narrow() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_group_narrow(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_group_narrow_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_group_narrow(&mut focus_render_plan(BOX), Some(&out));
}

fn check_wall_narrow(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    narrow_large_text(h);
    let shot = |h: &mut Harness<BimApp>, name: &str| {
        if let Some(dir) = out {
            h.render().unwrap().save(dir.join(format!("{name}.png"))).unwrap();
        }
    };
    let before = walls(h);
    press(h, "Стена");
    shot(h, "wall");
    press(h, "Прямоугольник");
    shot(h, "rect");
    let panel = h.ctx.memory(|m| m.area_rect(egui::Id::new("focus-overlay").with(false))).unwrap();
    assert!((panel.width() - 240.).abs() < 1., "{panel:?}");
    let bounds = h.state().options_rect.expand(1.);
    let strip = h.get_by_label("Слои стены").rect();
    for rect in [
        strip,
        h.get_by_role_and_label(Role::TextInput, "Смещение:").rect(),
        h.get_by_role_and_label(Role::ComboBox, "Линия привязки:").rect(),
        h.get_by_role_and_label(Role::ComboBox, "Высота:").rect(),
        h.get_by_label("Изменить тип").rect(),
    ] {
        assert!(bounds.contains_rect(rect), "{bounds:?} {rect:?}");
    }
    use bimcraft_core::model::Location;
    for (p, line) in [(strip.right_center() - vec2(3., 0.), Location::InteriorFinish), (strip.center(), Location::Centre)] {
        click_at(h, p);
        assert_eq!(h.state().wall_location, line);
    }
    click(h, P2(1200., 1500.));
    h.hover_at(h.state().screen(P2(4000., 4200.)));
    h.run();
    shot(h, "corner");
    h.get_by_label("Укажите противоположный угол. Esc отменяет ввод.");
    key(h, Key::Escape);
    assert_eq!(walls(h), before);
    if h.state().tool == Tool::Modify {
        press(h, "Стена");
    }
    click(h, P2(1200., 1500.));
    click(h, P2(4000., 4200.));
    shot(h, "built");
    assert_eq!(walls(h).len(), before.len() + 4);
    key(h, Key::Escape);
    click(h, P2(2400., 1500.));
    shot(h, "selected");
    assert_eq!(h.state().selection.len(), 1);
    let wall = h.state().selection[0];
    let model = h.state().session.model.clone();
    let label = "Смещение низа от этажа";
    let field = h.get_by_role_and_label(Role::TextInput, label).rect();
    let caption = h.get_by_role_and_label(Role::Label, label).rect();
    let bounds = h.state().options_rect.expand(1.);
    assert!(bounds.contains_rect(field) && bounds.contains_rect(caption), "{field:?} {caption:?} {bounds:?}");
    press(h, "Свернуть панель инструментов");
    press(h, "Развернуть панель инструментов");
    type_into(h, label, "100");
    key(h, Key::Enter);
    assert!(matches!(h.state().session.model.elements.get(wall), Some(Element::Wall(w)) if w.base_offset==100.));
    shot(h, "offset");
    for id in ids(h, "wall").into_iter().filter(|id| *id != wall) {
        assert_eq!(h.state().session.model.elements.get(id), model.elements.get(id));
    }
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(h.state().session.model, model);

    click(h, P2(3000., 0.));
    let host = find(h, |e| matches!(e,Element::Wall(w) if w.start==P2(0.,0.) && w.end==P2(8000.,0.)));
    assert_eq!(h.state().selection, [host]);
    let button = h.get_by_role_and_label(Role::Button, "Дверь").rect();
    assert!(button.bottom() < h.state().options_rect.top());
    press(h, "Дверь");
    let at = P2(3000., 60.);
    h.hover_at(h.state().screen(at));
    h.run();
    shot(h, "door");
    assert!(super::inspector::preview_leaf(h, P2(2600., 100.), P2(2600., 900.)));
    key(h, Key::Space);
    shot(h, "flipped");
    assert!(super::inspector::preview_leaf(h, P2(3400., 100.), P2(3400., 900.)));
    assert_eq!(h.state().session.model, model);
    click(h, at);
    let id = ids(h, "door")[0];
    assert!(
        matches!(h.state().session.model.elements.get(id),Some(Element::Door(o)) if o.host==model.guid(host) && o.flip_hand && (o.offset-3000.).abs()<10.)
    );
    key(h, Key::Escape);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(h.state().session.model, model);
}

#[test]
fn focus_ios5_dark_wall_narrow() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_wall_narrow(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_wall_narrow_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_wall_narrow(&mut focus_render_plan(BOX), Some(&out));
}

fn check_structure_narrow(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    narrow_large_text(h);
    let shot = |h: &mut Harness<BimApp>, name: &str| {
        if let Some(dir) = out {
            h.render().unwrap().save(dir.join(format!("{name}.png"))).unwrap();
        }
    };
    let beam = ids(h, "beam")[0];
    let before = h.state().session.model.clone();
    click(h, P2(2300., 1000.));
    shot(h, "beam");
    assert_eq!(h.state().selection, [beam]);
    for label in ["Начало · Z 2800 мм", "Конец · Z 3100 мм"] {
        let rect = h.get_by_label(label).rect();
        assert!(h.state().options_rect.expand(1.).contains_rect(rect), "{label} {rect:?}");
    }
    if h.query_by_label("Отметки сечения").is_some() {
        press(h, "Отметки сечения");
    }
    shot(h, "section");
    let panel = h.ctx.memory(|m| m.area_rect(egui::Id::new("focus-overlay").with(false))).unwrap();
    assert!((panel.width() - 240.).abs() < 1.);
    for label in ["Верх", "Ось", "Низ", "2800 мм", "3100 мм", "2549 мм", "2849 мм", "2299 мм", "2599 мм"] {
        assert!(h.query_all_by_label(label).any(|node| h.state().options_rect.expand(1.).contains_rect(node.rect())), "{label}");
    }
    assert_eq!(h.state().session.model, before);
    let floor = ids(h, "floor")[0];
    let edge = P2(0., 3000.);
    h.hover_at(h.state().screen(edge));
    h.run();
    let (_, _, count) = h.state().canvas.pick_position().unwrap();
    for _ in 1..count {
        if h.state().canvas.pick_position().unwrap().0 == floor {
            break;
        }
        key(h, Key::Tab);
    }
    click(h, edge);
    assert_eq!(h.state().selection, [floor]);
    h.get_by_label("Плита без уклона. Проведите стрелку в сторону подъёма.");
    check_floor_boundary(h, |h, name| {
        shot(h, name);
        if matches!(name, "drag" | "edit" | "gap") {
            let panel = h.ctx.memory(|m| m.area_rect(egui::Id::new("focus-overlay").with(false))).unwrap();
            for corner in [P2(0., 0.), P2(0., 6000.), P2(8000., 6000.), P2(8000., 0.)] {
                let point = h.state().screen(corner);
                assert!(
                    h.state().view_rect.shrink(10.).contains(point) && !panel.expand(10.).contains(point),
                    "{name} {corner:?} {panel:?}"
                );
            }
            for label in ["Применить", "Отмена"] {
                assert!(panel.contains_rect(h.get_by_label(label).rect()));
            }
        }
    });
}

fn narrow_structure_script() -> String {
    format!("{BOX}\nfloor {{}}\nbeam {{\"points\":[[1000,1000],[5000,1000]],\"offset\":2800,\"end_offset\":3100}}")
}

#[test]
fn focus_ios5_dark_structure_narrow() {
    let mut h = app(&narrow_structure_script());
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_structure_narrow(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_structure_narrow_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_structure_narrow(&mut focus_render_plan(&narrow_structure_script()), Some(&out));
}

fn narrow_axis_script() -> String {
    format!(
        r#"{BOX}
room {{"point":[1000,1000],"number":"17","name":"Архив"}}
grid {{"start":[1500,-500],"end":[1500,6500]}}
grid {{"start":[3100,-500],"end":[3100,6500]}}
sheet {{"name":"Планы"}}
place {{"sheet":"A101","view":"Level 1"}}"#
    )
}

fn check_axis_narrow(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    use bimcraft_core::{model::Model, render, sheet};
    narrow_large_text(h);
    let shot = |h: &mut Harness<BimApp>, name: &str| {
        if let Some(dir) = out {
            h.render().unwrap().save(dir.join(format!("{name}.png"))).unwrap();
        }
    };
    let axes = ids(h, "grid");
    let id = ids(h, "room")[0];
    let page = ids(h, "sheet")[0];
    let image = |m: &Model| render::png(&sheet::draw(m, page).unwrap()).unwrap();
    let before = h.state().session.model.clone();
    let paper = image(&before);
    drag(h, P2(4000., 3000.), P2(2400., 4100.));
    shot(h, "caption");
    let moved = h.state().session.model.clone();
    let (saved, _) = Model::read(&moved.to_json().unwrap()).unwrap();
    let Some(Element::Room(room)) = saved.elements.get(id) else { panic!() };
    assert_eq!(room.point, P2(1000., 1000.));
    assert!(room.caption_at.unwrap().dist(P2(2400., 4100.)) < 10.);
    press(h, "Подписи помещений");
    press(h, "План этажа");
    shot(h, "modes");
    let bounds = h.state().options_rect.expand(1.);
    for label in ["Только номер", "Номер и площадь", "Номер и название", "Название, номер и площадь", "Скрыть подпись", "3D", "Лист"]
    {
        assert!(h.query_all_by_label(label).any(|node| bounds.contains_rect(node.rect())), "{label} {bounds:?}");
    }
    press(h, "Только номер");
    shot(h, "number");
    let labels = h.state().session.model.low_voltage_graphics.room_labels;
    assert_eq!(labels.plan, bimcraft_core::low_voltage::systems::RoomLabel::Number);
    assert_eq!(labels.sheet, before.low_voltage_graphics.room_labels.sheet);
    assert_eq!(labels.model_3d, before.low_voltage_graphics.room_labels.model_3d);
    assert!(image(&h.state().session.model) == paper);
    for model in [&moved, &before] {
        press(h, "Отменить");
        assert_eq!(&h.state().session.model, model);
    }
    if h.state().focus_room_labels {
        h.get_by_role_and_label(Role::Button, "Подписи помещений").click();
        h.run();
    }
    let at = P2(1500., 2000.);
    click(h, at);
    shot(h, "axis");
    assert_eq!(h.state().selection, [axes[0]]);
    let polar = h.get_by_label("Полярная привязка").rect();
    assert!(h.state().options_rect.expand(1.).contains_rect(polar));
    let step = h.get_by_label("Шаг угла").rect();
    let axis_name = h.get_by_role_and_label(Role::TextInput, "Имя оси").rect();
    assert!(h.state().options_rect.expand(1.).contains_rect(axis_name));
    press(h, "Полярная привязка");
    assert_eq!(step, h.get_by_label("Шаг угла").rect());
    click_with(h, P2(3100., 2000.), Modifiers::COMMAND);
    shot(h, "group");
    assert_eq!(h.state().selection, axes);
    let from = h.state().screen(at);
    h.hover_at(from);
    h.run();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.run();
    for (shift, label, name) in [
        (P2(3200., 400.), "0° · ", "edge"),
        (P2(1200., 400.), "0° · ", "east"),
        (P2(1100., 1000.), "45° · ", "up"),
        (P2(1100., -1000.), "315° · ", "down"),
    ] {
        h.hover_at(h.state().screen(at + shift));
        h.run();
        shot(h, name);
        let reading = h
            .output()
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.text().starts_with(label) && t.galley.text().ends_with("мм") => {
                    Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
                }
                _ => None,
            })
            .expect("angle and distance");
        let panel = h.ctx.memory(|m| m.area_rect(egui::Id::new("focus-overlay").with(false))).unwrap();
        assert!(h.state().view_rect.contains_rect(reading) && !panel.intersects(reading), "{reading:?} {panel:?}");
        if name == "edge" {
            let pointer = h.state().screen(at + shift);
            assert!(reading.right() < pointer.x && reading.top() > pointer.y, "{reading:?} {pointer:?}");
        }
        assert_eq!(h.state().session.model, before);
    }
    let end = h.state().screen(at + P2(1100., -1000.));
    h.event(Event::PointerButton { pos: end, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run();
    for axis in axes {
        let Some(Element::Grid(a)) = before.elements.get(axis) else { panic!() };
        let Some(Element::Grid(b)) = h.state().session.model.elements.get(axis) else { panic!() };
        let delta = b.start - a.start;
        assert!(delta.dist(P2(1050., -1050.)) < 12. && delta.dist(b.end - a.end) < 0.001, "{delta:?}");
    }
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_ios5_dark_axis_narrow() {
    let mut h = app(&narrow_axis_script());
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_axis_narrow(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_axis_narrow_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_axis_narrow(&mut focus_render_plan(&narrow_axis_script()), Some(&out));
}

fn narrow_large_text(h: &mut Harness<BimApp>) {
    h.set_size(vec2(680., 800.));
    h.run();
    h.ctx.style_mut_of(egui::Theme::Dark, |s| {
        for font in s.text_styles.values_mut() {
            font.size *= 1.5;
        }
    });
    h.run();
}

fn narrow_view_script() -> String {
    format!(
        r#"{BOX}
room {{"point":[2000,3000],"name":"Архив"}}
schedule {{"name":"Стены по типу","category":"walls","fields":["Type",{{"name":"Count","total":true}}],"sort":["Type"],"grouped":true}}"#
    )
}

fn check_view_narrow(h: &mut Harness<BimApp>, out: Option<&std::path::Path>, keyboard: bool) {
    narrow_large_text(h);
    let shot = |h: &mut Harness<BimApp>, name: &str| {
        if let Some(dir) = out {
            h.render().unwrap().save(dir.join(format!("{name}.png"))).unwrap();
        }
    };
    press(h, "Прибор");
    press(h, "Камера");
    click(h, P2(2000., 1000.));
    key(h, Key::Escape);
    let devices = ids(h, "component");
    assert_eq!(devices.len(), 1);
    let camera = devices[0];
    let walls = ids(h, "wall");
    let room = ids(h, "room")[0];
    let schedule = ids(h, "schedule")[0];
    let plan = h.state().sheet;
    let level = h.state().plan_level().unwrap();
    let key = h.state().plan_key().unwrap();
    h.state_mut().session.execute("parameter", &json!({"name":"Mark","kind":"text","categories":["component"]})).unwrap();
    h.state_mut().run("modify", json!({"id":camera,"params":{"Mark":"К-07"}})).unwrap();
    h.state_mut().canvas.set_view(key, 2500., 1800., 0.155);
    h.run();
    let origin = h.state().canvas.view(key).unwrap();
    let before = h.state().session.model.clone();
    shot(h, "initial");
    click(h, P2(2000., 1000.));
    shot(h, "plan");
    assert_eq!(h.state().selection, [camera]);
    for (action, sheet) in [("Показать в 3D", Sheet::View3D), ("Вернуться на план", plan)] {
        let bounds = h.state().options_rect.expand(1.);
        let button = h.get_by_role_and_label(Role::Button, action);
        assert!(bounds.contains_rect(button.rect()) && bounds.contains_rect(h.get_by_label("К-07").rect()));
        if keyboard {
            if sheet == Sheet::View3D {
                let mut end = 0.;
                for label in ["Tab — перебор", "Shift+F6 · Параметры", "F7 · 3D", "F6 · Инструменты"] {
                    let rect = visible_text(h, label);
                    assert!(rect.left() - end >= 12., "{label} {rect:?} {end}");
                    end = rect.right();
                }
            } else {
                visible_text(h, "F7 · Вернуться на план");
            }
            desktop_key(h, Key::F7);
        } else {
            button.click();
            h.run();
        }
        assert_eq!(h.state().sheet, sheet);
        assert_eq!(h.state().selection, [camera]);
        if sheet == Sheet::View3D {
            shot(h, "scene");
            let orbit = h.state().orbit.camera.unwrap();
            let scene = &h.state().orbit.scene.as_ref().unwrap().1;
            let (a, b) = scene.boxes(&[camera].into_iter().collect())[&camera];
            for k in 0..3 {
                assert!((orbit.target[k] - f64::midpoint(a[k], b[k])).abs() < 0.1);
            }
            let right = h.state().plan_reading_area(&h.ctx).right();
            for x in [a[0], b[0]] {
                for y in [a[1], b[1]] {
                    for z in [a[2], b[2]] {
                        let screen_x = h.state().view_rect.left()
                            + h.state().view_rect.width() * orbit.project([x, y, z]).0 as f32 / orbit.width as f32;
                        assert!(screen_x < right, "{screen_x} {right}");
                    }
                }
            }
            let center = h.state().view_rect.center();
            drag_screen(h, center, center + vec2(44., 23.), PointerButton::Middle);
            assert_ne!(h.state().orbit.camera.unwrap().target, orbit.target);
        }
    }
    shot(h, "back");
    let back = h.state().canvas.view(key).unwrap();
    assert_eq!((origin.cx, origin.cy, origin.scale), (back.cx, back.cy, back.scale));
    assert_eq!(h.state().session.model, before);
    h.state_mut().run("graphics", json!({"view":level,"hide_elements":[walls[0]],"hide":["room"]})).unwrap();
    let hidden = h.state().session.model.clone();
    for (sheet, selection, name) in [(Sheet::Table(schedule), walls.clone(), "walls"), (Sheet::Schedule("room"), vec![room], "room")] {
        if h.query_by_label("Свернуть панель инструментов").is_some() {
            press(h, "Свернуть панель инструментов");
        }
        h.state_mut().open_sheet(sheet);
        h.run();
        shot(h, &format!("{name}-table"));
        let captions: &[&str] = if name == "walls" {
            &["Итого", "Количество", "Типовой 200 мм"]
        } else {
            &["Ведомость помещений", "Уровень 1", "Площадь (м²)", "45,24"]
        };
        for label in captions {
            assert!(h.query_all_by_label(label).any(|n| h.state().view_rect.contains_rect(n.rect())), "{label}");
        }
        let button = h.get_by_role_and_label(Role::Button, "На плане");
        assert!(h.state().view_rect.contains_rect(button.rect()));
        if keyboard {
            visible_text(h, "Shift+F6 · К строкам ведомости");
            parameters_key(h);
            shot(h, &format!("{name}-focus"));
            assert!(h.get_by_role_and_label(Role::Button, "На плане").is_focused());
            visible_text(h, "Enter — показать на плане");
            desktop_key(h, Key::Enter);
            assert!(!h.ctx.egui_wants_keyboard_input());
        } else {
            button.click();
            h.run();
        }
        shot(h, name);
        assert_eq!(h.state().sheet, plan);
        assert_eq!(h.state().selection, selection);
        let bounds = h.state().options_rect.expand(1.);
        let panel = h.ctx.memory(|m| m.area_rect(egui::Id::new("focus-overlay").with(false))).unwrap();
        assert!((panel.width() - 240.).abs() < 1.);
        assert!(bounds.contains_rect(h.get_by_label(&format!("Состав строки · {}", selection.len())).rect()));
        for id in &selection {
            let rect = h.get_by_label_contains(&format!("№{id} ·")).rect();
            assert!(bounds.contains_rect(rect), "{bounds:?} {rect:?}");
        }
        if name == "walls" {
            h.get_by_label_contains("Скрыт на плане");
            let area = h.state().plan_reading_area(&h.ctx);
            for corner in [P2(0., 0.), P2(8000., 6000.)] {
                assert!(area.contains(h.state().screen(corner)), "{area:?} {:?}", h.state().screen(corner));
            }
        } else {
            h.get_by_label_contains("Скрыта категория");
            h.get_by_label_contains("1 · Архив");
        }
        assert!(h.state().graphics_shown().hides("room"));
        assert!(h.state().graphics_shown().elements[&gid(h, walls[0])].hidden);
        assert_eq!(h.state().session.model, hidden);
    }
}

#[test]
fn focus_ios5_dark_view_narrow() {
    let mut h = app(&narrow_view_script());
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_view_narrow(&mut h, None, false);
}
#[test]
#[ignore]
fn focus_ios5_dark_view_narrow_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_view_narrow(&mut focus_render_plan(&narrow_view_script()), Some(&out), false);
}

fn route680(script: &str, out: Option<&std::path::Path>) -> Harness<'static, BimApp> {
    let mut h = if out.is_some() {
        focus_render_plan(script)
    } else {
        let mut h = app(script);
        h.state_mut().use_desktop_settings(None);
        h.state_mut().lang = crate::lang::Lang::Russian;
        h
    };
    narrow_large_text(&mut h);
    h
}

fn route_shot(h: &mut Harness<BimApp>, out: Option<&std::path::Path>, name: &str) {
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join(format!("{name}.png"))).unwrap();
    }
}

fn check_route680_port(out: Option<&std::path::Path>, keyboard: bool) {
    let mut h = route680(
        &format!(
            r#"{BOX}
@a = component {{"family":"Fire Alarm Panel","at":[2000,3000]}}
electrical_terminal {{"device":"@a","name":"OUT","system":"sps"}}
electrical_terminal {{"device":"@a","name":"DC","system":"power"}}"#
        ),
        out,
    );
    super::export::load_cables(&mut h, out);
    h.state_mut().types.insert("wire", super::export::SPS_CABLE.into());
    let before = h.state().session.model.clone();
    h.state_mut().selection = ids(&h, "component");
    h.run();
    route_shot(&mut h, out, "ports");
    let port = h.get_by_label_contains("OUT   ·");
    assert!(h.state().options_rect.expand(1.).contains_rect(port.rect()), "{:?} {:?}", port.rect(), h.state().options_rect);
    if keyboard {
        parameters_key(&mut h);
        route_shot(&mut h, out, "port-focus");
        assert!(h.get_by_label_contains("OUT   ·").is_focused());
        desktop_key(&mut h, Key::Tab);
        assert!(h.get_by_label_contains("DC   ·").is_focused());
        parameters_key(&mut h);
        desktop_key(&mut h, Key::Enter);
    } else {
        port.click();
        h.run();
    }
    route_shot(&mut h, out, "out");
    let action = "Проложить кабель от клеммы";
    assert!(h.state().options_rect.expand(1.).contains_rect(h.get_by_label(action).rect()));
    if keyboard {
        assert!(h.get_by_label(action).is_focused());
        desktop_key(&mut h, Key::Enter);
    } else {
        press(&mut h, action);
    }
    route_shot(&mut h, out, "start");
    for label in ["Укажите точку или клемму", "Tab · Точный ввод", "Esc · Отмена"] {
        visible_text(&h, label);
    }
    assert_eq!(h.state().tee_source(), Some("sps"));
    key(&mut h, Key::Escape);
    assert!(h.state().wire_start_connection.is_none());
    assert_eq!(h.state().session.model, before);
}

fn check_route680_tray(out: Option<&std::path::Path>, keyboard: bool) {
    for (button, origin, sign, name) in
        [("Продолжить от конца", P2(4000., 2200.), 1., "end"), ("Продолжить от начала", P2(1000., 1000.), -1., "begin")]
    {
        let mut h = route680(
            &format!(
                r#"{BOX}
cable_carrier {{"points":[[1000,1000],[4000,2200]],"offset":2100,"type":"Tray 100 x 50","justify":"centre"}}"#
            ),
            out,
        );
        let before = h.state().session.model.clone();
        click(&mut h, P2(2500., 1600.));
        route_shot(&mut h, out, "tray");
        assert_eq!(h.state().selection, ids(&h, "cablecarrier"));
        let action = h.get_by_label(button).rect();
        assert!(h.state().options_rect.expand(1.).contains_rect(action), "{action:?}");
        if keyboard {
            parameters_key(&mut h);
            if sign > 0. {
                desktop_key(&mut h, Key::Tab);
            }
            route_shot(&mut h, out, &format!("focus-{name}"));
            assert!(h.get_by_label(button).is_focused());
            let angle = if sign > 0. { "21,8°" } else { "201,8°" };
            visible_text(&h, &format!("Z 2100 мм · {angle} · Enter — продолжить"));
            desktop_key(&mut h, Key::Enter);
        } else {
            press(&mut h, button);
        }
        let target = origin + P2(700., 280.) * sign;
        let cursor = target + P2(0., 15.);
        h.hover_at(h.state().screen(cursor));
        h.run();
        route_shot(&mut h, out, name);
        let length = painted_text(&h).into_iter().find(|s| s.starts_with("Длина на плане ·")).unwrap();
        let length = visible_text(&h, &length);
        let height = visible_text(&h, "Высота от этажа · 2100 мм");
        let area = h.state().plan_reading_area(&h.ctx);
        assert!(area.contains_rect(height) && area.contains_rect(length) && !height.intersects(length), "{area:?} {height:?} {length:?}");
        assert_eq!(before, h.state().session.model);
        click(&mut h, cursor);
        let spans = ids(&h, "cablecarrier");
        assert_eq!(spans.len(), 2, "{}", h.state().status.text);
        let m = &h.state().session.model;
        let g = m.run_geom(m.elements.get(spans[1]).unwrap()).unwrap();
        assert_eq!(g.a, [origin.0, origin.1, 2100.]);
        assert_eq!(g.b[2], 2100.);
        let end = P2(g.b[0], g.b[1]);
        assert!(end.dist(target) < 12. && (end - origin).cross(P2(1., 0.4)).abs() < 0.01, "{end:?}");
        key(&mut h, Key::Escape);
        press(&mut h, "Отменить");
        assert_eq!(before, h.state().session.model);
    }
}

fn check_route680_bend(out: Option<&std::path::Path>, keyboard: bool) {
    let mut h = route680(BOX, out);
    super::export::load_cables(&mut h, out);
    h.state_mut()
        .run("wire", json!({"points":[[1000,1000],[3500,1000],[3500,3000]],"type":super::export::SPS_CABLE,"system":"sps","offset":1000}))
        .unwrap();
    h.run();
    let wires = ids(&h, "wire");
    let before = h.state().session.model.clone();
    click(&mut h, P2(2250., 1000.));
    click_with(&mut h, P2(3500., 2000.), Modifiers::COMMAND);
    assert_eq!(h.state().selection, wires);
    for apply in [false, true] {
        route_shot(&mut h, out, "cables");
        let button = h.get_by_label("Правка под 90°").rect();
        assert!(h.state().options_rect.expand(1.).contains_rect(button), "{button:?}");
        if keyboard {
            parameters_key(&mut h);
            route_shot(&mut h, out, "edit");
            assert!(h.get_by_label("Правка под 90°").is_focused());
            desktop_key(&mut h, Key::Enter);
            parameters_key(&mut h);
            route_shot(&mut h, out, "x");
            for (axis, value) in [("X", "300"), ("Y", "500")] {
                assert!(h.ctx.text_edit_focused());
                visible_text(&h, &format!("Сдвиг по {axis}, мм · Tab — дальше"));
                h.event(Event::Text(value.into()));
                h.run();
                desktop_key(&mut h, Key::Tab);
            }
        } else {
            press(&mut h, "Правка под 90°");
            drag(&mut h, P2(2250., 1000.), P2(2550., 1500.));
        }
        route_shot(&mut h, out, "bend");
        assert_eq!(h.state().session.model, before);
        if apply {
            let button = h.get_by_label("Применить правку").rect();
            assert!(h.state().options_rect.expand(1.).contains_rect(button), "{button:?}");
            if keyboard {
                assert!(h.get_by_label("Применить правку").is_focused());
                desktop_key(&mut h, Key::Enter);
            } else {
                press(&mut h, "Применить правку");
            }
        } else {
            desktop_key(&mut h, Key::Escape);
            assert!(h.state().ortho.is_none());
            assert_eq!(h.state().session.model, before);
        }
    }
    let m = &h.state().session.model;
    let a = m.run_of(wires[0]).unwrap();
    let b = m.run_of(wires[1]).unwrap();
    assert!((a.start.1 - 1500.).abs() < 20. && (b.start.0 - 3800.).abs() < 20.);
    assert_eq!(a.end, b.start);
    assert_eq!(a.start.1, a.end.1);
    assert_eq!(b.start.0, b.end.0);
    press(&mut h, "Отменить");
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_ios5_dark_route680_port() {
    check_route680_port(None, false);
}
#[test]
#[ignore]
fn focus_ios5_dark_route680_visual_port() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_route680_port(Some(&out), false);
}

#[test]
fn focus_ios5_dark_route680_tray() {
    check_route680_tray(None, false);
}
#[test]
#[ignore]
fn focus_ios5_dark_route680_visual_tray() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_route680_tray(Some(&out), false);
}

#[test]
fn focus_ios5_dark_route680_bend() {
    check_route680_bend(None, false);
}
#[test]
#[ignore]
fn focus_ios5_dark_route680_visual_bend() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_route680_bend(Some(&out), false);
}

fn visible_in_options(h: &Harness<BimApp>, label: &str) {
    let button = h.get_by_label(label).rect();
    let panel = h.state().options_rect.expand(1.);
    assert!(panel.contains_rect(button), "{label} {button:?} {panel:?}");
}

fn check_kns680_bypass(out: Option<&std::path::Path>, keyboard: bool) {
    let mut h = route680(I3_PLAN, out);
    super::export::load_cables(&mut h, out);
    let host = ids(&h, "cablecarrier")[0];
    h.state_mut().run("wire", json!({"in_carrier":host,"system":"sps","type":super::export::SPS_CABLE})).unwrap();
    let wire = ids(&h, "wire")[0];
    h.state_mut().selection = vec![host];
    h.run();
    let before = h.state().session.model.clone();
    route_shot(&mut h, out, "actions");
    visible_in_options(&h, "Проверить коллизии КНС");
    if keyboard {
        parameters_key(&mut h);
        for _ in 0..3 {
            desktop_key(&mut h, Key::Tab);
        }
        assert!(h.get_by_label("Проверить коллизии КНС").is_focused());
        desktop_key(&mut h, Key::Enter);
    } else {
        press(&mut h, "Проверить коллизии КНС");
    }
    route_shot(&mut h, out, "clash");
    visible_in_options(&h, "Предпросмотр обхода");
    if keyboard {
        desktop_key(&mut h, Key::Tab);
        assert!(h.get_by_label("Предпросмотр обхода").is_focused());
        desktop_key(&mut h, Key::Enter);
        parameters_key(&mut h);
        assert!(h.ctx.text_edit_focused());
        visible_text(&h, "Зазор, мм · Tab — дальше");
    } else {
        press(&mut h, "Предпросмотр обхода");
    }
    h.run();
    route_shot(&mut h, out, "bypass");
    assert_eq!(h.state().session.model, before);
    let panel = h.state().options_rect.expand(1.);
    for text in ["Δ +", &format!("Кабель #{wire} ·"), "FR1-01-U-5504"] {
        let row = h.get_by_label_contains(text).rect();
        assert!(panel.contains_rect(row), "{text} {row:?}");
    }
    visible_in_options(&h, "Применить правку");
    if keyboard {
        desktop_key(&mut h, Key::Tab);
        desktop_key(&mut h, Key::Tab);
        assert!(h.get_by_label("Применить правку").is_focused());
        desktop_key(&mut h, Key::Enter);
    } else {
        press(&mut h, "Применить правку");
    }
    assert!(ids(&h, "cablecarrier").len() >= 3);
    press(&mut h, "Отменить");
    assert_eq!(h.state().session.model, before);
}

fn check_kns680_pitch(out: Option<&std::path::Path>, keyboard: bool) {
    let mut h = route680(I3_PLAN, out);
    let host = ids(&h, "cablecarrier")[0];
    click(&mut h, P2(2700., 0.));
    assert_eq!(h.state().selection, [host]);
    let before = h.state().session.model.clone();
    for view in ["pitch", "pitch3d"] {
        if view == "pitch3d" {
            press(&mut h, "Перейти в 3D");
            assert_eq!(h.state().sheet, Sheet::View3D);
            h.state_mut().selection = vec![host];
            h.run();
        }
        route_shot(&mut h, out, &format!("{view}-actions"));
        visible_in_options(&h, "Комплектующие КНС");
        if h.query_by_label("Шаг опор (мм)").is_none() {
            if keyboard {
                parameters_key(&mut h);
                desktop_key(&mut h, Key::Tab);
                desktop_key(&mut h, Key::Tab);
                assert!(h.get_by_label("Комплектующие КНС").is_focused());
                desktop_key(&mut h, Key::Enter);
            } else {
                press(&mut h, "Комплектующие КНС");
            }
        }
        route_shot(&mut h, out, view);
        visible_in_options(&h, &format!("Только участок №{host}"));
        let pitch = h.get_by_role_and_label(Role::SpinButton, "Шаг опор (мм)").rect();
        assert!(h.state().options_rect.expand(1.).contains_rect(pitch), "{pitch:?}");
        let reach = h.get_by_role_and_label(Role::SpinButton, "Вылет опоры (мм)").rect();
        assert!(h.state().options_rect.expand(1.).contains_rect(reach), "{reach:?}");
        visible_in_options(&h, "Применить крепления");
    }
    assert_eq!(h.state().session.model, before);
    if keyboard {
        parameters_key(&mut h);
        for _ in 0..3 {
            desktop_key(&mut h, Key::Tab);
        }
        route_shot(&mut h, out, "step");
        assert!(h.ctx.text_edit_focused());
        visible_text(&h, "Шаг опор, мм · Только этот участок");
        visible_in_options(&h, "Применить крепления");
        h.event(Event::Text("1200".into()));
        h.run();
        for _ in 0..5 {
            desktop_key(&mut h, Key::Tab);
        }
        assert!(h.get_by_label("Применить крепления").is_focused());
        visible_in_options(&h, "Применить крепления");
        route_shot(&mut h, out, "apply-step");
    } else {
        type_role(&mut h, Role::SpinButton, "Шаг опор (мм)", "1200");
    }
    assert_eq!(h.state().session.model, before);
    if keyboard {
        desktop_key(&mut h, Key::Enter);
    } else {
        press(&mut h, "Применить крепления");
    }
    assert_eq!(h.state().session.model.run_of(host).unwrap().supports.unwrap().pitch, 1200.);
    press(&mut h, "Отменить");
    assert_eq!(h.state().session.model, before);
}

fn check_kns680_color(out: Option<&std::path::Path>, keyboard: bool) {
    let mut h = route680(BOX, out);
    let before = h.state().session.model.clone();
    h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    h.run();
    h.event(Event::Text("цвет".into()));
    h.step();
    assert!(painted_text(&h).iter().any(|s| s == "Системы и цвета"));
    h.run();
    route_shot(&mut h, out, "search");
    if keyboard {
        desktop_key(&mut h, Key::Enter);
    } else {
        h.query_all_by_role_and_label(Role::Button, "Системы и цвета")
            .find(|row| row.rect().center().x < h.state().options_rect.left())
            .unwrap()
            .click();
    }
    h.run();
    h.get_by_label("Цвета систем проекта");
    route_shot(&mut h, out, "systems");
    let apply = h.get_by_role_and_label(Role::Button, "Применить").rect();
    let colors: Vec<_> = h.query_all_by_role(Role::ColorWell).map(|r| r.rect()).collect();
    assert_eq!(colors.len(), 12);
    assert!(colors.iter().all(|c| c.bottom() < apply.top()));
    let swatch = h.get_by_role_and_label(Role::ColorWell, "ОТС · Охранная сигнализация");
    assert!(swatch.rect().bottom() < h.get_by_role_and_label(Role::Button, "Применить").rect().top());
    if keyboard {
        for _ in 0..14 {
            if h.get_by_role_and_label(Role::ColorWell, "ОТС · Охранная сигнализация").is_focused() {
                break;
            }
            desktop_key(&mut h, Key::Tab);
        }
        assert!(h.get_by_role_and_label(Role::ColorWell, "ОТС · Охранная сигнализация").is_focused());
        route_shot(&mut h, out, "ots-focus");
        visible_text(&h, "Tab — выбор · Enter — открыть · Esc — закрыть");
        desktop_key(&mut h, Key::Enter);
    } else {
        swatch.click();
    }
    h.run();
    route_shot(&mut h, out, "ots");
    assert!(egui::Popup::is_any_open(&h.ctx));
    key(&mut h, Key::Escape);
    if keyboard {
        assert!(!egui::Popup::is_any_open(&h.ctx));
        assert!(h.state().low_voltage_appearance.is_some());
    }
    if h.state().low_voltage_appearance.is_some() {
        if keyboard {
            desktop_key(&mut h, Key::Escape);
        } else {
            press(&mut h, "Отмена");
        }
    }
    assert!(h.state().low_voltage_appearance.is_none());
    assert_eq!(h.state().interface, crate::settings::Interface::Engineer);
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_ios5_dark_kns680_bypass() {
    check_kns680_bypass(None, false);
}
#[test]
#[ignore]
fn focus_ios5_dark_kns680_visual_bypass() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_kns680_bypass(Some(&out), false);
}

#[test]
fn focus_ios5_dark_kns680_pitch() {
    check_kns680_pitch(None, false);
}
#[test]
#[ignore]
fn focus_ios5_dark_kns680_visual_pitch() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_kns680_pitch(Some(&out), false);
}

#[test]
fn focus_ios5_dark_kns680_color() {
    check_kns680_color(None, false);
}
#[test]
#[ignore]
fn focus_ios5_dark_kns680_visual_color() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_kns680_color(Some(&out), false);
}

fn tab_to_command(h: &mut Harness<BimApp>, n: usize, label: &str) {
    for _ in 0..n {
        desktop_key(h, Key::Tab);
    }
    assert!(h.query_all_by_label(label).any(|r| r.is_focused()), "{label}");
    desktop_key(h, Key::Enter);
}
fn keyboard_sheets(h: &mut Harness<BimApp>) {
    desktop_key(h, Key::F10);
    tab_to_command(h, 2, "Листы");
    assert!(h.get_by_label("По комплектам").is_focused());
}
fn check_line680_report(out: Option<&std::path::Path>, keyboard: bool) {
    let mut h = route680(BOX, out);
    super::export::load_cables(&mut h, out);
    let script=r#"
family {"name":"Smoke Detector","symbols":[{"arc":{"centre":[0,0],"radius":180,"from":0,"to":180}},{"arc":{"centre":[0,0],"radius":180,"from":180,"to":360}},{"line":[[-95,65],[95,65],[-95,-65],[95,-65]]}]}
@a = component {"family":"Fire Alarm Panel","at":[1000,3000]}
@b = component {"family":"Smoke Detector","at":[3500,3000]}
@out = electrical_terminal {"device":"@a","name":"OUT","system":"sps","purpose":"als","limit_ma":150}
@input = electrical_terminal {"device":"@b","name":"IN","system":"sps","purpose":"als","standby_ma":20,"fire_ma":200}
wire {"points":[[1000,3000],[3500,3000]],"type":"$CABLE","offset":0,"start_connection":{"device":"@a","terminal":"@out","point":[0,0,0]},"end_connection":{"device":"@b","terminal":"@input","point":[0,0,0]}}
"#.replace("$CABLE",super::export::SPS_CABLE);
    h.state_mut().session.script(&script).unwrap();
    h.run();
    let device = find(&h, |e| matches!(e,Element::Component(c) if c.family=="Smoke Detector"));
    click(&mut h, P2(2250., 3000.));
    assert_eq!(h.state().selection, [ids(&h, "wire")[0]]);
    let before = h.state().session.model.clone();
    route_shot(&mut h, out, "wire");
    visible_in_options(&h, "Расчёт линии");
    if keyboard {
        parameters_key(&mut h);
        assert!(h.get_by_label("Расчёт линии").is_focused());
        desktop_key(&mut h, Key::Enter);
    } else {
        press(&mut h, "Расчёт линии");
    }
    route_shot(&mut h, out, "report");
    h.get_by_label_contains("Токи взяты из входных портов");
    let input = format!("#{device}  ·  #");
    let row = h.get_by_label_contains(&input).rect();
    h.get_by_label("Перегрузка");
    let limit = h.get_by_label("Предел порта · 150 мА").rect();
    assert!(limit.height() < 35. && limit.right() <= h.ctx.content_rect().right(), "{limit:?}");
    h.get_by_label("Пожар · 200 мА");
    let locate = h.get_by_label("К объекту").rect();
    let warning = h.get_by_label("Перегрузка").rect();
    if keyboard {
        assert!(h.get_by_label("К объекту").is_focused());
        visible_text(&h, "Enter — к объекту · Esc — закрыть расчёт");
        desktop_key(&mut h, Key::Enter);
    } else {
        click_at(&mut h, locate.center());
    }
    route_shot(&mut h, out, "located");
    assert_eq!(h.state().selection, [device]);
    assert_eq!(row, h.get_by_label_contains(&input).rect());
    assert_eq!(h.get_by_label("Перегрузка").rect(), warning);
    let pos = h.state().screen(P2(3500., 3000.));
    assert!(h.state().plan_reading_area(&h.ctx).shrink(28.).contains(pos) && pos.y + 28. < 400., "{pos:?}");
    assert!(h.state().focus_layout.navigator.is_none());
    if keyboard {
        desktop_key(&mut h, Key::Escape);
    } else {
        press(&mut h, "Close window");
    }
    assert_eq!(h.state().focus_layout.navigator, Some(crate::engineer::layout::Navigator::Systems));
    assert_eq!(h.state().session.model, before);
}

fn check_line680_nodes(out: Option<&std::path::Path>, keyboard: bool) {
    let mut h = route680(
        r#"@a = component {"family":"Fire Alarm Panel","at":[1000,3000]}
@b = component {"family":"Smoke Detector","at":[3500,3000]}
electrical_node {"name":"Узел пожарной сигнализации на первом этаже учебного корпуса","devices":["@a","@b"]}"#,
        out,
    );
    let before = h.state().session.model.clone();
    if keyboard {
        keyboard_sheets(&mut h);
    } else {
        press(&mut h, "Листы");
    }
    if keyboard {
        tab_to_command(&mut h, 3, "Схемы");
    } else {
        press(&mut h, "Схемы");
    }
    route_shot(&mut h, out, "diagrams");
    let row = h.get_by_label("Узлы оборудования").rect();
    if keyboard {
        tab_to_command(&mut h, 2, "Узлы оборудования");
    } else {
        press(&mut h, "Узлы оборудования");
    }
    route_shot(&mut h, out, "nodes");
    assert!(h.state().electrical_nodes.is_some());
    if keyboard {
        assert!(h.query_all_by_label_contains("Узел пожарной сигнализации").any(|n| n.is_focused()));
        visible_text(&h, "Enter — открыть узел · Esc — закрыть");
    }
    let screen = h.ctx.content_rect();
    for label in ["Поставить УГО узла", "Создать узел из выделения", "Close window"] {
        let rect = h.get_by_label(label).rect();
        assert!(screen.contains_rect(rect), "{label} {rect:?}");
    }
    if keyboard {
        desktop_key(&mut h, Key::Escape);
    } else {
        press(&mut h, "Close window");
    }
    assert!(h.state().electrical_nodes.is_none());
    if keyboard {
        assert!(h.get_by_label("Узлы оборудования").is_focused());
    }
    assert_eq!(h.get_by_label("Узлы оборудования").rect(), row);
    assert_eq!(h.state().session.model, before);
}

fn check_line680_spec(out: Option<&std::path::Path>, keyboard: bool) {
    let mut h = route680(
        r#"@wall = wall {"points":[[3000,-1000],[3000,3000]],"height":3000}
@tray = cable_carrier {"points":[[1000,500],[4000,500]],"offset":1800,"type":"Tray 100 x 50"}
passage {"host":"@wall.ids.0","route":"@tray.ids.0","insert":"D110","seal":"Заделка проходки","width":500,"height":400}"#,
        out,
    );
    super::export::load_cables(&mut h, out);
    h.state_mut().run("spec_structure", json!({"groups":[{"name":"СОТ · Видеонаблюдение","systems":["sot"]}]})).unwrap();
    for y in [1000, 2000] {
        h.state_mut().run("wire", json!({"points":[[1000,y],[3500,y]],"system":"sot","type":super::export::SOT_CABLE})).unwrap();
    }
    h.run();
    let before = h.state().session.model.clone();
    if keyboard {
        keyboard_sheets(&mut h);
    } else {
        press(&mut h, "Листы");
    }
    route_shot(&mut h, out, "sheets");
    if keyboard {
        tab_to_command(&mut h, 6, "Спецификация и ВОР");
    } else {
        press(&mut h, "Спецификация и ВОР");
    }
    route_shot(&mut h, out, "spec");
    for text in ["СОТ · Видеонаблюдение", "На плане · 2", "LC1-C5E04-328-T-P-R", "5 м"] {
        assert!(h.ctx.content_rect().contains_rect(h.get_by_label(text).rect()));
    }
    if keyboard {
        let status = visible_text(&h, "Tab — вкладки · Enter — выбрать · Esc — закрыть");
        let window = h.ctx.memory(|m| m.area_rect(egui::Id::new(Some("Спецификация и ВОР")))).unwrap();
        assert!(window.bottom() < status.top(), "{window:?} {status:?}");
        tab_to_command(&mut h, 1, "ВОР");
    } else {
        press(&mut h, "ВОР");
    }
    route_shot(&mut h, out, "work");
    h.get_by_label("Монтаж закладной");
    h.get_by_label("D110");
    assert!(h.state().focus_layout.bill_of_quantities);
    if keyboard {
        desktop_key(&mut h, Key::Escape);
    } else {
        press(&mut h, "Close window");
    }
    assert!(h.state().specification.is_none());
    if keyboard {
        assert!(h.get_by_label("Спецификация и ВОР").is_focused());
        desktop_key(&mut h, Key::Enter);
        assert!(h.get_by_label("ВОР").is_focused());
        h.get_by_label("Монтаж закладной");
        desktop_key(&mut h, Key::Escape);
        assert!(h.state().specification.is_none());
    }
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_ios5_dark_line680_report() {
    check_line680_report(None, false);
}
#[test]
#[ignore]
fn focus_ios5_dark_line680_visual_report() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_line680_report(Some(&out), false);
}

#[test]
fn focus_ios5_dark_line680_nodes() {
    check_line680_nodes(None, false);
}
#[test]
#[ignore]
fn focus_ios5_dark_line680_visual_nodes() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_line680_nodes(Some(&out), false);
}

#[test]
fn focus_ios5_dark_line680_spec() {
    check_line680_spec(None, false);
}
#[test]
#[ignore]
fn focus_ios5_dark_line680_visual_spec() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_line680_spec(Some(&out), false);
}

fn parameters_key(h: &mut Harness<BimApp>) {
    let ctx = h.ctx.clone();
    let mut raw = egui::RawInput::default();
    for pressed in [true, false] {
        raw.events.push(Event::Key { key: Key::F6, physical_key: Some(Key::F6), pressed, repeat: false, modifiers: Modifiers::SHIFT });
    }
    eframe::App::raw_input_hook(h.state_mut(), &ctx, &mut raw);
    h.input_mut().events.append(&mut raw.events);
    h.run();
}

fn check_keys107(out: Option<&std::path::Path>) {
    let mut h = route680(BOX, out);
    h.state_mut().session.execute("family", &json!({"name":"Camera","types":{"2700":{},"3200":{"Mounting Height":3200}}})).unwrap();
    h.run();
    let initial = h.state().session.model.clone();
    desktop_key(&mut h, Key::F6);
    for _ in 0..3 {
        desktop_key(&mut h, Key::ArrowDown);
    }
    route_shot(&mut h, out, "device");
    assert!(h.get_by_role_and_label(Role::Button, "Прибор").is_focused());
    desktop_key(&mut h, Key::Enter);
    route_shot(&mut h, out, "camera");
    let button = h.get_by_role_and_label(Role::Button, "Камера").rect();
    let hint = visible_text(&h, "Камера");
    assert!(hint.right() < button.left() && hint.right() > button.left() - 80.);
    assert!(h.get_by_role_and_label(Role::Button, "Камера").is_focused());
    desktop_key(&mut h, Key::Enter);
    route_shot(&mut h, out, "placing");
    for label in ["Укажите место · Пробел — 90°", "Esc · Отмена", "Shift+F6 · Параметры"] {
        visible_text(&h, label);
    }
    assert_eq!(h.state().tool, Tool::Component);
    assert_eq!(h.state().session.model, initial);
    h.get_by_label("Shift+F6 · Параметры");
    parameters_key(&mut h);
    route_shot(&mut h, out, "height");
    let label = "Высота от этажа";
    assert!(h.get_by_role_and_label(Role::TextInput, label).is_focused());
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.event(Event::Text("2,8 м".into()));
    h.run();
    desktop_key(&mut h, Key::F6);
    assert!(h.get_by_role_and_label(Role::TextInput, label).is_focused());
    desktop_key(&mut h, Key::Enter);
    click(&mut h, P2(1500., 1500.));
    click(&mut h, P2(2500., 1500.));
    desktop_key(&mut h, Key::Escape);
    let devices = ids(&h, "component");
    assert_eq!(devices.len(), 2);
    for &id in &devices {
        assert!(matches!(h.state().session.model.elements.get(id),Some(Element::Component(c)) if c.offset==100.));
    }
    click(&mut h, P2(1500., 1500.));
    let before = h.state().session.model.clone();
    parameters_key(&mut h);
    route_shot(&mut h, out, "selected");
    assert!(h.get_by_label("Паспорт типа").is_focused());
    let sheet = h.state().sheet;
    desktop_key(&mut h, Key::F7);
    assert_eq!(h.state().sheet, sheet);
    assert!(h.get_by_label("Паспорт типа").is_focused());
    desktop_key(&mut h, Key::Enter);
    route_shot(&mut h, out, "passport");
    h.get_by_label("Затронуто экземпляров · 2");
    for _ in 0..4 {
        if h.get_by_label("Корпус и УГО").is_focused() {
            break;
        }
        desktop_key(&mut h, Key::Tab);
    }
    assert!(h.get_by_label("Корпус и УГО").is_focused());
    desktop_key(&mut h, Key::Enter);
    route_shot(&mut h, out, "symbol");
    h.get_by_label("УГО на чертеже · мм");
    desktop_key(&mut h, Key::Escape);
    assert_eq!(h.state().session.model, before);
    parameters_key(&mut h);
    desktop_key(&mut h, Key::Tab);
    assert!(h.get_by_role_and_label(Role::ComboBox, "Выбор типа").is_focused());
    desktop_key(&mut h, Key::Enter);
    route_shot(&mut h, out, "types");
    assert!(h.get_by_label("Камера: 2700").is_focused());
    assert!(!painted_text(&h).iter().any(|s| s == "Свободен"));
    for (key, label) in [(Key::ArrowDown, "Камера: 3200"), (Key::ArrowUp, "Камера: 2700"), (Key::ArrowDown, "Камера: 3200")]
    {
        desktop_key(&mut h, key);
        assert!(h.get_by_label(label).is_focused(), "{label}");
    }
    desktop_key(&mut h, Key::Enter);
    route_shot(&mut h, out, "choice");
    h.get_by_label("Высота установки · 2700 мм → 3200 мм");
    assert_eq!(h.state().session.model, before);
    desktop_key(&mut h, Key::Escape);
    assert_eq!(h.state().session.model, before);
    h.state_mut().run("modify", json!({"id":devices[1],"offset":200})).unwrap();
    h.run();
    click_with(&mut h, P2(2500., 1500.), Modifiers::COMMAND);
    assert_eq!(h.state().selection, devices);
    let group = h.state().session.model.clone();
    parameters_key(&mut h);
    route_shot(&mut h, out, "group");
    assert!(h.get_by_label("Разные значения").is_focused());
    desktop_key(&mut h, Key::Enter);
    route_shot(&mut h, out, "mixed");
    visible_in_options(&h, "2800 мм × 1");
    visible_in_options(&h, "2900 мм × 1");
    assert_eq!(h.state().session.model, group);
    desktop_key(&mut h, Key::F6);
    h.hover_at(h.state().screen(P2(1500., 1500.)));
    h.run();
    route_shot(&mut h, out, "return");
    assert!(painted_text(&h).iter().any(|s| s == "Свободен"));
}

#[test]
fn focus_ios5_dark_keys107() {
    check_keys107(None);
}
#[test]
#[ignore]
fn focus_ios5_dark_keys107_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_keys107(Some(&out));
}

fn visible_text(h: &Harness<BimApp>, label: &str) -> egui::Rect {
    let (text, clip) = h
        .output()
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some((t, s.clip_rect)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing {label}"));
    let rect = text.visual_bounding_rect();
    assert!(!text.galley.elided && clip.expand(1.).contains_rect(rect), "{label} {rect:?} {clip:?}");
    rect
}
fn check_keys811(out: Option<&std::path::Path>) {
    let mut h = route680(BOX, out);
    let view = h.state().view_rect;
    let original = walls(&h);
    desktop_key(&mut h, Key::F6);
    desktop_key(&mut h, Key::ArrowDown);
    assert!(h.get_by_role_and_label(Role::Button, "Стена").is_focused());
    desktop_key(&mut h, Key::Enter);
    route_shot(&mut h, out, "wall");
    visible_text(&h, "Shift+F6 · Параметры");
    parameters_key(&mut h);
    desktop_key(&mut h, Key::Tab);
    route_shot(&mut h, out, "method");
    assert!(h.get_by_role_and_label(Role::Button, "Прямоугольник").is_focused());
    desktop_key(&mut h, Key::Enter);
    route_shot(&mut h, out, "rectangle");
    visible_text(&h, "Укажите угол прямоугольника.");
    assert_eq!(h.state().shape(), crate::draw::Shape::Rectangle);
    click(&mut h, P2(1200., 1500.));
    visible_text(&h, "Укажите противоположный угол. Esc отменяет ввод.");
    click(&mut h, P2(4000., 4200.));
    assert_eq!(walls(&h).len(), original.len() + 4);
    desktop_key(&mut h, Key::Escape);
    click(&mut h, P2(2400., 1500.));
    let wall = h.state().selection[0];
    let before = h.state().session.model.clone();
    let label = "Смещение низа от этажа";
    parameters_key(&mut h);
    visible_text(&h, "Enter — применить · Esc — отменить");
    route_shot(&mut h, out, "offset");
    let field = h.get_by_role_and_label(Role::TextInput, label);
    assert!(field.is_focused());
    assert!(h.state().options_rect.expand(1.).contains_rect(field.rect()));
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.event(Event::Text("100".into()));
    h.run();
    desktop_key(&mut h, Key::Enter);
    assert!(matches!(h.state().session.model.elements.get(wall), Some(Element::Wall(w)) if w.base_offset==100.));
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(h.state().session.model, before);
    click(&mut h, P2(3000., 0.));
    let host = h.state().selection[0];
    desktop_key(&mut h, Key::F6);
    for key in [Key::ArrowDown, Key::ArrowDown, Key::ArrowRight, Key::ArrowRight, Key::ArrowRight] {
        desktop_key(&mut h, key);
    }
    route_shot(&mut h, out, "door-button");
    assert!(h.get_by_role_and_label(Role::Button, "Дверь").is_focused());
    desktop_key(&mut h, Key::Enter);
    let at = P2(3000., 60.);
    h.hover_at(h.state().screen(at));
    h.run();
    route_shot(&mut h, out, "door");
    visible_text(&h, "Укажите место двери на стене. Пробел — сторона петель.");
    assert!(super::inspector::preview_leaf(&h, P2(2600., 100.), P2(2600., 900.)));
    desktop_key(&mut h, Key::Space);
    route_shot(&mut h, out, "flipped");
    assert!(super::inspector::preview_leaf(&h, P2(3400., 100.), P2(3400., 900.)));
    assert_eq!(h.state().session.model, before);
    click(&mut h, at);
    let id = ids(&h, "door")[0];
    assert!(
        matches!(h.state().session.model.elements.get(id),Some(Element::Door(o)) if o.host==before.guid(host) && o.flip_hand && (o.offset-3000.).abs()<10.)
    );
    assert_eq!(h.state().view_rect, view);
}

fn check_shift811(out: Option<&std::path::Path>) {
    let mut h = route680(BOX, out);
    press(&mut h, "Прибор");
    press(&mut h, "Камера");
    let level = h.state().plan_level().unwrap();
    let cameras = camera_group(&mut h, level);
    let before = h.state().session.model.clone();
    parameters_key(&mut h);
    for _ in 0..3 {
        if h.get_by_role_and_label(Role::TextInput, "ΔZ").is_focused() {
            break;
        }
        desktop_key(&mut h, Key::Tab);
    }
    route_shot(&mut h, out, "shift");
    assert!(h.get_by_role_and_label(Role::TextInput, "ΔZ").is_focused());
    h.event(Event::Text("0,1 м".into()));
    h.run();
    visible_text(&h, "Enter — применить · Esc — отменить");
    route_shot(&mut h, out, "preview");
    visible_in_options(&h, "2800 мм … 3000 мм");
    assert_eq!(h.state().session.model, before);
    desktop_key(&mut h, Key::Enter);
    for (&id, expected) in cameras.iter().zip([100., 300., 0.]) {
        assert!(matches!(h.state().session.model.elements.get(id),Some(Element::Component(c)) if c.offset==expected));
    }
    assert!(h.state().session.model.is_pinned(cameras[2]));
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(h.state().session.model, before);
}
#[test]
fn focus_ios5_dark_keys811_wall() {
    check_keys811(None);
}
#[test]
fn focus_ios5_dark_keys811_shift() {
    check_shift811(None);
}
#[test]
#[ignore]
fn focus_ios5_dark_keys811_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_shift811(Some(&out));
    check_keys811(Some(&out));
}

fn check_structure_keys1214(out: Option<&std::path::Path>) {
    let mut h = route680(&narrow_structure_script(), out);
    let before = h.state().session.model.clone();
    click(&mut h, P2(2300., 1000.));
    press(&mut h, "Действия");
    parameters_key(&mut h);
    route_shot(&mut h, out, "beam");
    assert!(h.query_all_by_label("Свойства").any(|n| n.is_focused() && h.state().options_rect.contains_rect(n.rect())));
    for label in ["Начало · Z 2800 мм", "Конец · Z 3100 мм", "2549 мм", "2849 мм", "2299 мм", "2599 мм"] {
        visible_in_options(&h, label);
    }
    desktop_key(&mut h, Key::F6);
    h.set_size(vec2(680., 680.));
    h.run();
    parameters_key(&mut h);
    route_shot(&mut h, out, "folded");
    assert!(h.get_by_label("Отметки сечения").is_focused());
    desktop_key(&mut h, Key::Enter);
    route_shot(&mut h, out, "section");
    for label in ["2800 мм", "3100 мм", "2549 мм", "2849 мм", "2299 мм", "2599 мм"] {
        visible_in_options(&h, label);
        visible_text(&h, label);
    }
    desktop_key(&mut h, Key::F6);
    h.set_size(vec2(680., 800.));
    h.run();
    assert_eq!(h.state().session.model, before);
    let floor = ids(&h, "floor")[0];
    let edge = P2(0., 3000.);
    h.hover_at(h.state().screen(edge));
    h.run();
    let count = h.state().canvas.pick_position().unwrap().2;
    for _ in 1..count {
        if h.state().canvas.pick_position().unwrap().0 == floor {
            break;
        }
        desktop_key(&mut h, Key::Tab);
    }
    click(&mut h, edge);
    assert_eq!(h.state().selection, [floor]);
    parameters_key(&mut h);
    route_shot(&mut h, out, "floor");
    assert!(h.get_by_role_and_label(Role::Button, "Редактировать контур").is_focused());
    let hint = visible_text(&h, "Редактировать контур");
    let gap = h.state().options_rect.left() - hint.right();
    assert!((0.0..24.).contains(&gap), "{hint:?} {gap}");
    desktop_key(&mut h, Key::Enter);
    route_shot(&mut h, out, "edit");
    assert!(h.state().focus_floor_draft());
    visible_text(&h, "Shift+F6 · Параметры");
    click(&mut h, P2(4000., 6000.));
    desktop_key(&mut h, Key::Delete);
    assert_eq!(h.state().sketch.as_ref().unwrap().lines.len(), 3);
    parameters_key(&mut h);
    assert!(h.get_by_label("Применить").is_focused());
    desktop_key(&mut h, Key::Enter);
    route_shot(&mut h, out, "gap");
    assert_eq!(h.state().sketch.as_ref().unwrap().wrong.len(), 2);
    assert!(h.state().status.text.contains("Контур не замкнут"));
    parameters_key(&mut h);
    desktop_key(&mut h, Key::Tab);
    assert!(h.get_by_label("Отмена").is_focused());
    desktop_key(&mut h, Key::Enter);
    assert!(h.state().sketch.is_none());
    assert_eq!(h.state().selection, [floor]);
    assert_eq!(h.state().session.model, before);
    parameters_key(&mut h);
    desktop_key(&mut h, Key::Enter);
    drag(&mut h, P2(0., 0.), P2(900., 700.));
    parameters_key(&mut h);
    desktop_key(&mut h, Key::Enter);
    assert!(h.state().sketch.is_none());
    assert_ne!(h.state().session.model, before);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(h.state().session.model, before);
}
fn check_axis_keys1214(out: Option<&std::path::Path>) {
    let mut h = route680(&narrow_axis_script(), out);
    let before = h.state().session.model.clone();
    let at = P2(1500., 2000.);
    click(&mut h, at);
    parameters_key(&mut h);
    route_shot(&mut h, out, "angle");
    visible_text(&h, "Шаг угла · от 1° до 180°");
    assert!(h.ctx.text_edit_focused());
    h.event(Event::Text("30".into()));
    h.run();
    desktop_key(&mut h, Key::Enter);
    route_shot(&mut h, out, "axis");
    assert!(h.state().angled_move && !h.state().constrain);
    assert_eq!(h.state().move_angle_deg, 30.);
    let from = h.state().screen(at);
    h.hover_at(from);
    h.run();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.run();
    h.hover_at(h.state().screen(at + P2(1500., 900.)));
    h.run();
    route_shot(&mut h, out, "ray");
    let angle = painted_text(&h).into_iter().find(|s| s.starts_with("30° · ") && s.ends_with("мм")).unwrap();
    let rect = visible_text(&h, &angle);
    let panel = h.ctx.memory(|m| m.area_rect(egui::Id::new("focus-overlay").with(false))).unwrap();
    assert!(h.state().view_rect.contains_rect(rect) && !panel.intersects(rect));
    assert_eq!(h.state().session.model, before);
}
#[test]
fn focus_ios5_dark_keys1214_structure() {
    check_structure_keys1214(None);
}
#[test]
fn focus_ios5_dark_keys1214_axis() {
    check_axis_keys1214(None);
}
#[test]
#[ignore]
fn focus_ios5_dark_keys1214_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_axis_keys1214(Some(&out));
    check_structure_keys1214(Some(&out));
}

fn check_keys1517(out: Option<&std::path::Path>) {
    use bimcraft_core::{low_voltage::systems::RoomLabel, render, sheet};
    let mut h = route680(&narrow_axis_script(), out);
    let before = h.state().session.model.clone();
    let id = ids(&h, "room")[0];
    let page = ids(&h, "sheet")[0];
    visible_text(&h, "Shift+F6 · Подписи");
    parameters_key(&mut h);
    route_shot(&mut h, out, "empty");
    assert!(h.get_by_label("План этажа").is_focused());
    desktop_key(&mut h, Key::F6);
    assert!(!h.state().focus_room_labels);
    let from = h.state().screen(P2(4000., 3000.));
    let to = h.state().screen(P2(2400., 4100.));
    h.hover_at(from);
    h.run();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.run();
    h.hover_at(to);
    h.run();
    route_shot(&mut h, out, "drag");
    visible_text(&h, "Перенос подписи · Помещение 17");
    assert_eq!(h.state().session.model, before);
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run();
    assert_eq!(h.state().selection, [id]);
    let moved = h.state().session.model.clone();
    let Some(Element::Room(room)) = moved.elements.get(id) else { panic!() };
    let Some(Element::Room(old)) = before.elements.get(id) else { panic!() };
    assert_eq!(room.point, old.point);
    assert_eq!(moved.room_outline(room), before.room_outline(old));
    assert!(room.caption_at.unwrap().dist(P2(2400., 4100.)) < 10.);
    let paper = render::png(&sheet::draw(&moved, page).unwrap()).unwrap();
    parameters_key(&mut h);
    route_shot(&mut h, out, "plan");
    assert!(h.get_by_label("План этажа").is_focused());
    desktop_key(&mut h, Key::Enter);
    desktop_key(&mut h, Key::Tab);
    route_shot(&mut h, out, "modes");
    assert!(h.get_by_label("Только номер").is_focused());
    visible_in_options(&h, "Только номер");
    desktop_key(&mut h, Key::Enter);
    route_shot(&mut h, out, "number");
    assert!(h.get_by_label("План этажа").is_focused());
    let model = &h.state().session.model;
    let modes = model.low_voltage_graphics.room_labels;
    assert_eq!(modes.plan, RoomLabel::Number);
    assert_eq!(modes.sheet, moved.low_voltage_graphics.room_labels.sheet);
    assert_eq!(modes.model_3d, moved.low_voltage_graphics.room_labels.model_3d);
    assert!(render::png(&sheet::draw(model, page).unwrap()).unwrap() == paper);
    desktop_key(&mut h, Key::F6);
    route_shot(&mut h, out, "return");
    assert!(!h.state().focus_room_labels && !h.ctx.egui_wants_keyboard_input());
    for expected in [&moved, &before] {
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run();
        assert_eq!(&h.state().session.model, expected);
    }
}
#[test]
fn focus_ios5_dark_keys1517() {
    check_keys1517(None);
}
#[test]
#[ignore]
fn focus_ios5_dark_keys1517_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_keys1517(Some(&out));
}

#[test]
fn focus_ios5_dark_keys1819() {
    let mut h = app(&narrow_view_script());
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_view_narrow(&mut h, None, true);
}
#[test]
#[ignore]
fn focus_ios5_dark_keys1819_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_view_narrow(&mut focus_render_plan(&narrow_view_script()), Some(&out), true);
}
fn check_rows1819(out: Option<&std::path::Path>) {
    let mut h = route680(
        &format!(
            r#"{BOX}
schedule {{"name":"Стены","category":"walls","fields":["Type","Length"],"sort":["Length"]}}"#
        ),
        out,
    );
    let plan = h.state().sheet;
    let schedule = ids(&h, "schedule")[0];
    h.state_mut().open_sheet(Sheet::Table(schedule));
    h.run();
    let model = h.state().session.model.clone();
    let (_, sc) = h.state().shown_schedule().unwrap();
    let rows = bimcraft_core::schedule::table(&model, &sc).unwrap().ids;
    assert_eq!(rows.len(), 4);
    h.state_mut().selection = rows[1].clone();
    h.run();
    parameters_key(&mut h);
    let focused = |h: &Harness<BimApp>| h.query_all_by_role_and_label(Role::Button, "На плане").position(|n| n.is_focused());
    assert_eq!(focused(&h), Some(1));
    for (key, i) in [
        (Key::ArrowUp, 0),
        (Key::ArrowUp, 0),
        (Key::ArrowDown, 1),
        (Key::ArrowDown, 2),
        (Key::ArrowDown, 3),
        (Key::ArrowDown, 3),
        (Key::ArrowUp, 2),
    ] {
        desktop_key(&mut h, key);
        assert_eq!(focused(&h), Some(i));
        visible_text(&h, &format!("Строка {}/4 · ↑ ↓ · Enter — на плане", i + 1));
        assert_eq!(h.state().selection, rows[1]);
    }
    route_shot(&mut h, out, "rows");
    desktop_key(&mut h, Key::Enter);
    assert_eq!(h.state().sheet, plan);
    assert_eq!(h.state().selection, rows[2]);
    assert_eq!(h.state().session.model, model);
    for i in 0..26 {
        let y = 7000 + 500 * i;
        h.state_mut().session.execute("wall", &json!({"points":[[0,y],[9000+i*100,y]]})).unwrap();
    }
    h.state_mut().open_sheet(Sheet::Table(schedule));
    let model = h.state().session.model.clone();
    let rows = bimcraft_core::schedule::table(&model, &sc).unwrap().ids;
    h.state_mut().selection = rows[29].clone();
    h.run();
    parameters_key(&mut h);
    route_shot(&mut h, out, "scroll");
    visible_text(&h, "Строка 30/30 · ↑ ↓ · Enter — на плане");
    for i in [29, 28] {
        if i == 28 {
            desktop_key(&mut h, Key::ArrowUp);
        }
        let link = h.query_all_by_role_and_label(Role::Button, "На плане").find(|n| n.is_focused()).unwrap();
        assert!(h.state().view_rect.contains_rect(link.rect()), "{:?}", link.rect());
        visible_text(&h, &format!("Строка {}/30 · ↑ ↓ · Enter — на плане", i + 1));
    }
    desktop_key(&mut h, Key::Enter);
    assert_eq!(h.state().sheet, plan);
    assert_eq!(h.state().selection, rows[28]);
    assert_eq!(h.state().session.model, model);
}
#[test]
fn focus_ios5_dark_keys1819_rows() {
    check_rows1819(None);
}
#[test]
#[ignore]
fn focus_ios5_dark_keys1819_rows_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_rows1819(Some(&out));
}
#[test]
fn focus_ios5_dark_keys2022_port() {
    check_route680_port(None, true);
}
#[test]
fn focus_ios5_dark_keys2022_tray() {
    check_route680_tray(None, true);
}
#[test]
fn focus_ios5_dark_keys2022_bend() {
    check_route680_bend(None, true);
}
#[test]
#[ignore]
fn focus_ios5_dark_keys2022_visual_port() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_route680_port(Some(&out), true);
}
#[test]
#[ignore]
fn focus_ios5_dark_keys2022_visual_tray() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_route680_tray(Some(&out), true);
}
#[test]
#[ignore]
fn focus_ios5_dark_keys2022_visual_bend() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_route680_bend(Some(&out), true);
}

#[test]
fn focus_ios5_dark_keys2325_bypass() {
    check_kns680_bypass(None, true);
}
#[test]
#[ignore]
fn focus_ios5_dark_keys2325_visual_bypass() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_kns680_bypass(Some(&out), true);
}

#[test]
fn focus_ios5_dark_keys2325_pitch() {
    check_kns680_pitch(None, true);
}
#[test]
#[ignore]
fn focus_ios5_dark_keys2325_visual_pitch() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_kns680_pitch(Some(&out), true);
}

#[test]
fn focus_ios5_dark_keys2325_color() {
    check_kns680_color(None, true);
}
#[test]
#[ignore]
fn focus_ios5_dark_keys2325_visual_color() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_kns680_color(Some(&out), true);
}

#[test]
fn focus_ios5_dark_keys2629_report() {
    check_line680_report(None, true);
}
#[test]
#[ignore]
fn focus_ios5_dark_keys2629_visual_report() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_line680_report(Some(&out), true);
}

#[test]
fn focus_ios5_dark_keys2629_nodes() {
    check_line680_nodes(None, true);
}
#[test]
#[ignore]
fn focus_ios5_dark_keys2629_visual_nodes() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_line680_nodes(Some(&out), true);
}

#[test]
fn focus_ios5_dark_keys2629_spec() {
    check_line680_spec(None, true);
}
#[test]
#[ignore]
fn focus_ios5_dark_keys2629_visual_spec() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_line680_spec(Some(&out), true);
}

#[test]
#[ignore = "uses the local Sinda and device family fixtures"]
fn focus_sinda_rubezh_placement_preview() {
    let dir = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    let mut h = focus_render_plan("");
    assert!(h.state_mut().open_path(&dir.join("model.bimc")));
    h.run();
    let family = "Приёмно-контрольные приборы · РУБЕЖ";
    assert!(!h.state().session.model.families.contains_key(family));
    h.state_mut().run("family", json!({"path":dir.join("rubezh.bimf")})).unwrap();
    h.run();
    press(&mut h, "Прибор");
    press(&mut h, "Семейства проекта");
    type_role(&mut h, Role::TextInput, "Найти прибор", "RBZ-319538");
    press(&mut h, "Разместить прибор");
    assert_eq!(h.state().placing(), Some((family.into(), "R3-Рубеж-2ОП".into())));
    let pointer = h.state().plan_reading_area(&h.ctx).center();
    let center = h.state().view_rect.center();
    let level = h.state().plan_level().unwrap();
    let offset = center - h.state().view_rect.min;
    h.state_mut().canvas.hold(level, P2(2500., 2500.), offset, 0.021);
    h.hover_at(pointer);
    h.run();
    h.render().unwrap().save(dir.join("blocked.png")).unwrap();
    let before = h.state().session.model.clone();
    click_at(&mut h, pointer);
    assert_eq!(before, h.state().session.model);
    assert_eq!(h.state().status.text, crate::lang::t("No wall surface at this height"));
    press(&mut h, "Привязка к стене стороной крепления");
    h.hover_at(pointer);
    h.run();
    assert!(
        h.output().shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Circle(c) if c.radius == 7.0 && c.center.distance(pointer) <= 14.0
        )),
        "missing equipment placement marker"
    );
    h.render().unwrap().save(dir.join("preview.png")).unwrap();
    click_at(&mut h, pointer);
    let m = &h.state().session.model;
    let (id, c) = m
        .elements
        .iter()
        .find_map(|(&id, e)| match e {
            Element::Component(c) if c.family == family => Some((id, c)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{}; {:?}", h.state().status.text, h.state().tool));
    assert_eq!(c.type_name, "R3-Рубеж-2ОП");
    assert!(!m.component_marks(c).is_empty());
    let count = m.elements.values().filter(|e| matches!(e, Element::ElectricalTerminal(t) if t.device==m.guid(id))).count();
    assert!(count >= 4, "терминалов {count}");
    h.render().unwrap().save(dir.join("placed.png")).unwrap();
}

#[test]
#[ignore = "uses the local Sinda ODS-only fixture"]
fn focus_sinda_rubezh_ods_body() {
    let dir = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    let mut h = focus_render_plan("");
    assert!(h.state_mut().open_path(&dir.join("model.bimc")));
    h.run();
    let path = dir.join("test-catalogue.ods");
    std::fs::copy(dir.join("import-only.ods"), &path).unwrap();
    h.state_mut().run("catalogue_link", json!({"path":path})).unwrap();
    h.run();
    h.step();
    h.run();
    press(&mut h, "Закрыть");
    press(&mut h, "Прибор");
    press(&mut h, "Семейства проекта");
    type_role(&mut h, Role::TextInput, "Найти прибор", "RBZ-319538");
    press(&mut h, "Разместить прибор");
    assert_eq!(h.state().placing(), Some(("Приёмно-контрольные приборы · РУБЕЖ".into(), "R3-Рубеж-2ОП".into())));
    let pointer = h.state().plan_reading_area(&h.ctx).center();
    let level = h.state().plan_level().unwrap();
    let offset = h.state().view_rect.center() - h.state().view_rect.min;
    h.state_mut().canvas.hold(level, P2(6500., 6500.), offset, 0.65);
    h.hover_at(pointer);
    h.run();
    h.render().unwrap().save(dir.join("ods-preview.png")).unwrap();
    click_at(&mut h, pointer);
    let m = &h.state().session.model;
    let c = m
        .elements
        .values()
        .find_map(|e| match e {
            Element::Component(c) if c.type_name == "R3-Рубеж-2ОП" => Some(c),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{}", h.state().status.text));
    assert!(m.families[&c.family].device_passports.is_empty());
    assert_eq!(m.component_pieces(c).len(), 1);
    assert_eq!(m.families[&c.family].device_bounds(&c.type_name), Some([[-100., -25., 0.], [100., 25., 160.]]));
    h.render().unwrap().save(dir.join("ods-placed.png")).unwrap();
}
