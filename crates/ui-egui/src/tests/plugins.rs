//! Plugins in the window: their tab on the ribbon, its buttons, and the Plugins window that switches one off.

use std::path::Path;

use bimcraft_core::sample::SAMPLE;
use bimcraft_plugin::Plugins;
use serde_json::json;

use super::*;

/// A folder whose module is the sample plugin's build named beside it: the app's own `refresh` then finds it,
/// as it would a plugin a user built. Without the build it writes nothing and says so: the window's tests then skip.
fn folder(path: &Path) -> Option<()> {
    let module = bimcraft_plugin::testing::sample_wasm_or_skip()?;
    let plugin = path.join("sample");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(plugin.join("sample_plugin.wasm"), module).unwrap();
    let manifest = json!({
        "id": "sample",
        "version": "0.1.0",
        "name": "Sample",
        "abi": 1,
        "module": "sample_plugin.wasm",
        "functions": [
            {"id": "summary", "label": "Area Summary", "tab": "Areas", "panel": "Rooms", "order": 1},
            {"id": "write_note", "label": "Write Area Note", "tab": "Areas", "panel": "Rooms", "order": 2}
        ]
    });
    std::fs::write(plugin.join("plugin.json"), serde_json::to_string_pretty(&manifest).unwrap()).unwrap();
    Some(())
}

/// The window's plugins for `path`, read as the app reads them.
/// The window with the folder's plugins, or none when the sample plugin wasn't built: a test then skips.
fn window_with_plugins(path: &Path) -> Option<Harness<'static, BimApp>> {
    bimcraft_plugin::testing::sample_wasm_or_skip()?;
    Some(app_with_plugins(path))
}

/// What the Plugins window's row and a ribbon button call, without the drawing: the grant (as `permit_plugin` keeps it)
/// and a function run as its button runs it. The window itself is what the tests above draw.
impl BimApp {
    fn set_permission_for_test(&mut self, id: &str, permission: &str, granted: bool) {
        self.plugins.set_permission(id, permission, granted).unwrap();
        self.plugins.register(&mut self.session);
        self.plugin_tabs = self.plugins.tabs();
    }

    fn run_plugin_for_test(&mut self, id: &str, label: &str, ctx: &egui::Context) {
        self.run_plugin_function(id, label.to_string(), ctx);
    }
}

fn app_with_plugins(path: &Path) -> Harness<'static, BimApp> {
    let plugins = Plugins::load_from(Some(path));
    assert!(plugins.plugins[0].status.is_loaded(), "{:?}", plugins.plugins[0].status);
    let mut h = app(SAMPLE);
    h.state_mut().use_plugins(plugins);
    h.run();
    h
}

#[test]
fn the_plugins_window_asks_for_file_access_and_the_user_grants_it() {
    // The row is built from the manifest alone: it needs no built module.
    let dir = tempfile::tempdir().unwrap();
    let Some(()) = folder(dir.path()) else { return };
    // The manifest asks for the permission; nothing is granted until the user says so.
    let manifest = dir.path().join("sample").join("plugin.json");
    let mut value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&manifest).unwrap()).unwrap();
    value["permissions"] = json!(["files"]);
    value["description"] = json!("Counts the rooms' areas and writes the total back.");
    std::fs::write(&manifest, serde_json::to_string_pretty(&value).unwrap()).unwrap();
    let mut h = app(SAMPLE);
    h.state_mut().use_plugins(Plugins::load_from(Some(dir.path())));
    h.run();
    press(&mut h, "Manage");
    press(&mut h, "Plugins");
    h.run();
    // The window says which plugin asks and why, and that it may not yet.
    assert!(h.query_by_label("File access").is_some(), "the window asks");
    assert!(h.query_by_label_contains("Counts the rooms").is_some(), "with the plugin's own reason");
    assert!(!h.state().plugins.permission_granted("sample", "files"));
    press(&mut h, "Allow file access");
    h.run();
    h.run();
    assert!(dir.path().join("state.json").is_file(), "the grant is kept beside the folder's plugins");
    assert!(h.query_by_label("Revoke file access").is_some(), "and the row says it is allowed");
    h.get_by_label("Revoke file access").click();
    h.run();
    h.run();
    let kept = std::fs::read_to_string(dir.path().join("state.json")).unwrap();
    assert!(!kept.contains("files"), "taken back: {kept}");
}

#[test]
fn find_lists_a_plugin_s_function_and_runs_it_as_its_button_does() {
    let dir = tempfile::tempdir().unwrap();
    folder(dir.path());
    let Some(mut h) = window_with_plugins(dir.path()) else { return };
    // Ctrl+K finds the plugin's function by its label and the plugin's name.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run();
    assert!(h.state().find.is_some(), "Ctrl+K opens Find");
    h.event(egui::Event::Text("summ".to_string()));
    h.run();
    h.get_by_label_contains("Summary · Sample").click();
    h.run();
    // Enter runs the first match, which is the plugin's function: it answers from the model, as the ribbon button does.
    key(&mut h, egui::Key::Enter);
    h.run();
    assert!(!h.state().status.error, "{}", h.state().status.text);
    assert!(h.state().find.is_none(), "and Find closes");
}

#[test]
fn a_plugin_function_that_needs_a_file_asks_for_it_in_the_system_dialog() {
    let dir = tempfile::tempdir().unwrap();
    let Some(()) = folder(dir.path()) else { return };
    // The same as the plugin's own `open_file`: a function whose manifest makes `path` required.
    let manifest = dir.path().join("sample").join("plugin.json");
    let mut value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&manifest).unwrap()).unwrap();
    value["permissions"] = json!(["files"]);
    value["functions"].as_array_mut().unwrap().push(json!({
        "id": "open_file", "label": "Open File", "tab": "Areas", "panel": "Rooms", "order": 3,
        "params": {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}
    }));
    std::fs::write(&manifest, serde_json::to_string_pretty(&value).unwrap()).unwrap();
    let Some(mut h) = window_with_plugins(dir.path()) else { return };
    let project = dir.path().join("Other.bimcraft");
    std::fs::write(&project, h.state().session.model.to_json().unwrap()).unwrap();

    // Without the permission the click says what to allow and begins no dialog at all: a folder the plugin may not
    // read is not put in front of the user.
    let ctx = h.ctx.clone();
    let status = {
        let app = h.state_mut();
        app.run_plugin_for_test("plugin:sample:open_file", "Open File", &ctx);
        app.status.text.clone()
    };
    assert!(crate::dialog::BEGUN.with(|b| b.borrow_mut().pop()).is_none(), "no file dialog without the permission");
    assert!(status.contains("Allow file access"), "the window says what to do: {status}");
    assert!(status.contains("Sample"), "and names the plugin: {status}");
    assert!(h.state().plugin_pick.is_none(), "nothing waits for a file");

    // Allowed, the click asks for the file and runs the function with it.
    h.state_mut().set_permission_for_test("sample", "files", true);
    let ctx = h.ctx.clone();
    h.state_mut().run_plugin_for_test("plugin:sample:open_file", "Open File", &ctx);
    let tx = crate::dialog::BEGUN.with(|b| b.borrow_mut().pop()).expect("the click begins a file dialog");
    tx.send(Some(vec![project.clone()])).unwrap();
    h.run();
    h.run();
    assert!(!h.state().status.error, "{}", h.state().status.text);
    assert!(h.state().session.path.as_deref() == Some(project.as_path()), "the project is the file the dialog gave");
}

#[test]
fn a_plugin_tab_is_on_the_ribbon_and_its_button_runs_the_plugin() {
    let dir = tempfile::tempdir().unwrap();
    folder(dir.path());
    let Some(mut h) = window_with_plugins(dir.path()) else { return };
    assert!(h.query_by_label("Areas").is_some(), "the plugin's tab is in the ribbon");
    press(&mut h, "Areas");
    let before = h.state().session.history().len();
    press(&mut h, "Area Summary");
    assert!(!h.state().status.error, "{}", h.state().status.text);
    assert_eq!(h.state().session.history().len(), before, "a read makes no undo step");
    // The plugin's command is a command of the session, with its plugin marked for agents.
    let catalog = h.state().session.catalog();
    let entry = catalog.as_array().unwrap().iter().find(|c| c["id"] == json!("plugin:sample:summary")).cloned().unwrap();
    assert_eq!(entry["plugin"], json!("sample"));
}

#[test]
fn a_new_project_keeps_the_plugins_their_tab_and_their_commands() {
    let dir = tempfile::tempdir().unwrap();
    folder(dir.path());
    let Some(mut h) = window_with_plugins(dir.path()) else { return };
    assert!(h.query_by_label("Areas").is_some());
    // File > New > Project: New is a list of Project and Family here.
    new_project(&mut h);
    assert!(h.state().session.model.name == "Project", "a new project");
    assert_eq!(h.state().plugin_tabs.len(), 1, "the plugin's tab stays");
    assert_eq!(h.state().plugins.plugins[0].status, bimcraft_plugin::Status::Loaded);
    assert!(h.state().session.external_command("plugin:sample:summary").is_some(), "its commands stay registered");
    assert!(h.query_by_label("Areas").is_some(), "and the tab is drawn again");
}

#[test]
fn the_plugins_window_lists_a_plugin_and_switches_it_off_so_its_tab_goes() {
    let dir = tempfile::tempdir().unwrap();
    folder(dir.path());
    let Some(mut h) = window_with_plugins(dir.path()) else { return };
    press(&mut h, "Manage");
    press(&mut h, "Plugins");
    let body = h.state().plugins.log().iter().map(|e| e.text.clone()).collect::<Vec<_>>().join(" ");
    assert!(body.contains("loaded"), "the window has the log: {body}");
    press(&mut h, "Disable");
    h.run();
    assert_eq!(h.state().plugin_tabs.len(), 0, "the disabled plugin's tab is gone");
    assert!(h.state().session.external_command("plugin:sample:summary").is_none());
    assert!(h.state().plugins.plugins[0].status == bimcraft_plugin::Status::Disabled);
    // Switched back on, the folder is read again — this time with the built module, as an app's own read would
    // have it (`use_plugins` after the state change; the file names a module the folder doesn't keep).
    press(&mut h, "Enable");
    h.run();
    h.run();
    assert_eq!(h.state().plugin_tabs.len(), 1, "and back with it");
    assert!(h.state().session.external_command("plugin:sample:summary").is_some());
}

#[test]
fn script_examples_open_an_editor_and_output_paths_request_save() {
    let dir = tempfile::tempdir().unwrap();
    let Some(()) = folder(dir.path()) else { return };
    let file = dir.path().join("sample/plugin.json");
    let mut manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    manifest["functions"][0]["params"] =
        json!({"type":"object","examples":[{"level":42}],"x-bimcraft-form":true,"properties":{"level":{"title":"Test height"}}});
    manifest["functions"][1]["params"] = json!({"required":["path"],"properties":{"path":{"format":"save-path"}}});
    std::fs::write(file, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let mut h = app_with_plugins(dir.path());
    let ctx = h.ctx.clone();
    h.state_mut().run_plugin_for_test("plugin:sample:summary", "Area Summary", &ctx);
    assert!(h.state().plugin_input.is_some());
    h.run();
    assert!(h.query_by_label("Test height").is_some());
    assert_eq!(h.state().missing_path("plugin:sample:write_note"), Some(("path".into(), true)));
}

#[test]
#[ignore = "acceptance with a real project and installed detector WASM"]
fn focus_scripts_places_smoke_detector_in_selected_room() {
    place_detector(false, false);
}

#[test]
#[ignore]
fn focus_p1_catalogue_and_repeat_placement() {
    place_detector(true, false);
}

#[test]
fn focus_p1_partial_import_matches_existing_type() {
    let mut h = app("");
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 900.));
    h.run();
    import_detector(&mut h, None);
}

fn import_detector(h: &mut Harness<BimApp>, out: Option<&Path>) {
    use bimcraft_core::ods;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("ДИП.ods");
    let before = h.state().session.model.clone();
    let rows = ods::catalogue_rows(&before);
    let mut item = rows.iter().find(|r| r[2] == "Smoke Detector: 3000").unwrap().clone();
    item[0].clear();
    item[9] = "ДИП-27".into();
    std::fs::write(&path, ods::write(&[rows[0].clone(), item]).unwrap()).unwrap();
    press(h, "Прибор");
    press(h, "Семейства проекта");
    type_role(h, Role::TextInput, "Найти прибор", "ДИП-27");
    press(h, "Каталог оборудования");
    let import = |h: &mut Harness<BimApp>, file| {
        press(h, "Импортировать каталог…");
        crate::dialog::BEGUN.with(|b| b.borrow_mut().pop()).unwrap().send(file).unwrap();
        h.run();
    };
    import(h, None);
    assert_eq!(h.state().session.model, before);
    import(h, Some(vec![path.clone()]));
    h.get_by_label("ДИП.ods · Ошибка импорта");
    h.get_by_label_contains("Изделие «Smoke Detector: 3000»");
    assert_eq!(h.state().session.model, before);
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("conflict.png")).unwrap();
    }
    press(h, "Обновить изделие");
    import(h, Some(vec![path]));
    h.get_by_label("ДИП.ods · Импортировано строк — 1");
    let current = ods::catalogue_rows(&h.state().session.model);
    assert_eq!(current.len(), rows.len());
    assert!(current.iter().any(|r| r[2] == "Smoke Detector: 3000" && r[9] == "ДИП-27"));
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("import.png")).unwrap();
    }
    key(h, Key::Escape);
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Найти прибор").value().as_deref(), Some("ДИП-27"));
    pick(h, Role::Button, "Дымовой извещатель (ДИП) · 3000");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("matched.png")).unwrap();
    }
    key(h, Key::Escape);
    assert!(h.state().device_library.is_none());
}

#[test]
#[ignore]
fn focus_ios5_dark_plugin_narrow() {
    place_detector(false, true);
}

fn place_detector(with_catalogue: bool, narrow: bool) {
    let src = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_PROJECT").unwrap());
    let plugins = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_PLUGINS").unwrap());
    let room_number = std::env::var("BIMCRAFT_TEST_ROOM").unwrap();
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(src.file_name().unwrap());
    std::fs::copy(src.as_path(), &path).unwrap();
    let mut state = BimApp::new(Session::new());
    assert!(state.open_path(&path));
    state.interface = crate::settings::Interface::Engineer;
    state.lang = crate::lang::Lang::Russian;
    state.theme_wanted = Some(egui::ThemePreference::Dark);
    state.light_canvas = false;
    state.use_plugins(Plugins::load_from(Some(&plugins)));
    let mut h = Harness::builder()
        .with_size([1280., 800.])
        .with_step_dt(0.25)
        .with_max_steps(32)
        .renderer(egui_kittest::wgpu::WgpuTestRenderer::new())
        .build_ui_state(|ui, state: &mut BimApp| state.show(ui), state);
    h.run();
    if with_catalogue {
        import_detector(&mut h, Some(&out));
    }
    let room = find(&h, |e| matches!(e, Element::Room(r) if r.number == room_number));
    let Element::Room(r) = h.state().session.model.elements.get(room).unwrap() else { panic!("room") };
    let at = r.point;
    if narrow {
        h.set_size(vec2(680., 800.));
        h.ctx.style_mut_of(egui::Theme::Dark, |s| {
            for f in s.text_styles.values_mut() {
                f.size *= 1.5;
            }
        });
        h.run();
        if h.state().show_catalogue {
            h.render().unwrap().save(out.join("catalogue.png")).unwrap();
            press(&mut h, "Закрыть");
            assert!(!h.state().show_catalogue);
        }
        h.render().unwrap().save(out.join("plan.png")).unwrap();
        h.hover_at(h.state().screen(at));
        h.run();
        if let Some((_, _, total)) = h.state().canvas.pick_position() {
            for _ in 1..total {
                if h.state().canvas.pick_position().unwrap().0 == room {
                    break;
                }
                key(&mut h, Key::Tab);
            }
            assert_eq!(h.state().canvas.pick_position().unwrap().0, room);
        }
        h.render().unwrap().save(out.join("candidate.png")).unwrap();
    }
    click(&mut h, at);
    assert_eq!(h.state().selection, [room]);
    if narrow {
        h.render().unwrap().save(out.join("room.png")).unwrap();
    }
    let cmd = "Расстановка ИП по помещениям";
    let launch = |h: &mut Harness<BimApp>| {
        press(h, crate::lang::t("Automation"));
        h.render().unwrap().save(out.join("scripts.png")).unwrap();
        if narrow {
            assert!(h.get_by_label(cmd).rect().bottom() <= h.state().view_rect.top());
            h.get_by_label(cmd).click();
            h.run();
        } else {
            press(h, cmd);
        }
        h.get_by_label("Выбрать помещения на плане (1)");
    };
    launch(&mut h);
    let initial = h.state().session.model.clone();
    h.render().unwrap().save(out.join("parameters.png")).unwrap();
    if narrow {
        press(&mut h, "Выбрать помещения на плане (1)");
        assert!(!h.state().plugin_modal_open());
        press(&mut h, crate::lang::t("Done"));
        assert!(h.state().plugin_modal_open());
        key(&mut h, Key::Escape);
        assert!(h.state().plugin_input.is_none());
        assert_eq!(h.state().session.model, initial);
        assert_eq!(h.state().selection, [room]);
        h.key_press_modifiers(Modifiers::COMMAND, Key::K);
        h.run();
        h.event(Event::Text("Расстановка ИП".into()));
        h.run();
        h.render().unwrap().save(out.join("search.png")).unwrap();
        let result = h.get_by_label_contains(cmd).rect();
        assert!(result.height() > 50. && result.right() < 680., "{result:?}");
        key(&mut h, Key::Enter);
        h.get_by_label(cmd);
        h.get_by_label("Выбрать помещения на плане (1)");
    }
    press(&mut h, crate::lang::t("Preview"));
    h.get_by_label(&format!("Помещение {room} · позиций 1 · было приборов 0 · добавлено 0"));
    assert_eq!(initial, h.state().session.model);
    h.render().unwrap().save(out.join("preview.png")).unwrap();
    if narrow {
        h.get_by_label_contains(&format!("Предпросмотр · Помещение {room_number}"));
        h.get_by_label_contains("К добавлению · 1 ИП");
        key(&mut h, Key::Escape);
        assert!(h.state().plugin_report.is_none());
        assert!(h.state().plugin_input.is_some());
        assert_eq!(h.state().selection, [room]);
    } else {
        press(&mut h, crate::lang::t("Close"));
    }
    press_near(&mut h, crate::lang::t("Apply"), crate::lang::t("Preview"));
    h.get_by_label(&format!("Помещение {room} · позиций 1 · было приборов 0 · добавлено 1"));
    h.render().unwrap().save(out.join("result.png")).unwrap();
    if narrow {
        h.get_by_label_contains(&format!("Результат · Помещение {room_number}"));
    }
    press(&mut h, crate::lang::t("Close"));
    let m = &h.state().session.model;
    let added: Vec<_> =
        m.elements.iter().filter(|(id, e)| initial.elements.get(**id).is_none() && matches!(e, Element::Component(_))).collect();
    assert_eq!(added.len(), 1);
    let (id, Element::Component(c)) = added[0] else { panic!("detector") };
    assert_eq!(m.families[&c.family].category, bimcraft_core::family::Category::SmokeDetector);
    let Some(Element::Room(placed_room)) = m.elements.get(room) else { panic!("room") };
    assert!(m.room_region(placed_room).unwrap().contains(c.at));
    if with_catalogue {
        assert_eq!(format!("{}: {}", c.family, c.type_name), "Smoke Detector: 3000");
    }
    let detector = m.guid(*id);
    let after = m.clone();
    launch(&mut h);
    if narrow {
        press(&mut h, crate::lang::t("Preview"));
        h.get_by_label_contains("К добавлению · 0 ИП");
        h.render().unwrap().save(out.join("repeat.png")).unwrap();
        assert_eq!(h.state().session.model, after);
        key(&mut h, Key::Escape);
    }
    press_near(&mut h, crate::lang::t("Apply"), crate::lang::t("Preview"));
    h.get_by_label(&format!("Помещение {room} · позиций 1 · было приборов 1 · добавлено 0"));
    assert_eq!(h.state().session.model, after);
    press(&mut h, crate::lang::t("Close"));
    press(&mut h, crate::lang::t("Save"));
    let saved = std::fs::read_to_string(&path).unwrap();
    let (model, _) = bimcraft_core::model::Model::read(&saved).unwrap();
    assert_eq!(model.elements.get(detector), after.elements.get(detector));
    if narrow {
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run();
        assert_eq!(h.state().session.model, initial);
        return;
    }
    std::fs::copy(path, out.join("Пример — ДИП.bimc")).unwrap();
}

#[test]
fn focus_automation_opens_actions_below_the_tab() {
    let mut h = app("");
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.run();
    press(&mut h, "Automation");
    assert!(h.get_by_label("Run Script").rect().top() >= h.get_by_label("Automation").rect().bottom());
    press(&mut h, "Run Script");
    assert!(h.state().run_script.is_some());
    press(&mut h, "Command catalog");
    let first = &bimcraft_core::engine::commands()[0];
    press(&mut h, &format!("{} · {}", first.label, first.id));
    assert_eq!(h.state().run_script.as_ref().unwrap().text, format!("{} {{}}", first.id));
}

#[test]
fn focus_all_tools_opens_discipline_commands() {
    let mut h = app("");
    h.state_mut().interface = crate::settings::Interface::Engineer;
    h.state_mut().tools_hidden.insert("Beam".into());
    h.run();
    press(&mut h, "All Tools");
    press(&mut h, "Structure");
    assert_eq!(h.state().tab, Tab::Structure);
    press(&mut h, "Beam");
    assert_eq!(h.state().tool, Tool::Run("beam", None));
    assert!(h.state().tools_hidden.contains("Beam"));
}

#[test]
fn focus_find_hidden_plugin_shows_owner_access_and_enter() {
    check_hidden_sample(None);
}

#[test]
#[ignore]
fn focus_hidden_sample_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_hidden_sample(Some(&out));
}

fn check_hidden_sample(out: Option<&Path>) {
    let dir = tempfile::tempdir().unwrap();
    let Some(()) = folder(dir.path()) else {
        assert!(out.is_none());
        return;
    };
    let path = dir.path().join("sample/plugin.json");
    let mut manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    manifest["permissions"] = json!(["files"]);
    manifest["functions"][1]["params"] = json!({"required":["path"],"properties":{"path":{"type":"string"}}});
    std::fs::write(&path, manifest.to_string()).unwrap();
    let mut h = if out.is_some() {
        let mut h = super::stage4::focus_render_plan(SAMPLE);
        h.state_mut().use_plugins(Plugins::load_from(Some(dir.path())));
        h
    } else {
        app_with_plugins(dir.path())
    };
    let shot = |h: &mut Harness<BimApp>, name: &str| {
        if let Some(path) = out {
            h.render().unwrap().save(path.join(format!("{name}.png"))).unwrap();
        }
    };
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.state_mut().tools_hidden.insert("plugin:sample:summary".into());
    h.run();
    let before = h.state().session.model.clone();
    let search = |h: &mut Harness<BimApp>, text: &str| {
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
        h.run();
        h.event(egui::Event::Text(text.into()));
        h.run();
    };
    h.set_size(vec2(680., 800.));
    h.ctx.style_mut_of(egui::Theme::Dark, |s| {
        for font in s.text_styles.values_mut() {
            font.size *= 1.5;
        }
    });
    h.run();
    search(&mut h, "Write Area");
    shot(&mut h, "access");
    h.get_by_label_contains("Write Area Note · Sample");
    assert!(painted_text(&h).iter().any(|s| s.contains("Нужен доступ к файлам")));
    key(&mut h, egui::Key::Escape);
    search(&mut h, "Area Summary");
    h.get_by_label_contains("Area Summary · Sample");
    assert!(painted_text(&h).iter().any(|s| s.contains("Доступно") && s.contains("Сочетание не назначено") && s.contains("Enter")));
    key(&mut h, egui::Key::Escape);
    let name = "Area Summary · Sample";
    h.state_mut().shortcuts_dialog.search = "Area Summary".into();
    shortcut(&mut h, "KS");
    h.get_by_label("Сочетания клавиш");
    press_near(&mut h, "Правка", name);
    type_into(&mut h, name, "ZZ");
    shot(&mut h, "keys");
    press_near(&mut h, "Сохранить", name);
    assert_eq!(h.state().custom_shortcuts.get("ZZ").map(String::as_str), Some("plugin:sample:summary"));
    key(&mut h, egui::Key::Escape);
    search(&mut h, "Area Summary");
    assert!(painted_text(&h).iter().any(|s| s.contains("Ctrl+ZZ") && s.contains("Enter") && !s.contains("не назначено")));
    shot(&mut h, "sample");
    key(&mut h, egui::Key::Enter);
    assert!(h.state().find.is_none());
    assert!(h.state().plugins.log().iter().any(|entry| entry.text.contains("room(s)")), "{}", h.state().status.text);
    let runs = |h: &Harness<BimApp>| h.state().plugins.log().iter().filter(|entry| entry.text.contains("room(s)")).count();
    let count = runs(&h);
    shortcut(&mut h, "ZZ");
    assert_eq!(runs(&h), count + 1);
    assert!(h.state().tools_hidden.contains("plugin:sample:summary"));
    assert_eq!(before, h.state().session.model);
}
