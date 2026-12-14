//! File > Export… (Ctrl+P): the dialog, its preview, and an export written on a thread of its own while the status bar shows
//! it and Cancel stops it.

use super::*;
use egui_kittest::kittest::NodeT;
use std::sync::Arc;
use std::time::Duration;

/// Frames until `done` says so, a few seconds at most: the preview and the export are made on threads of their own.
fn until(h: &mut Harness<BimApp>, done: impl Fn(&BimApp) -> bool) {
    for _ in 0..2000 {
        if done(h.state()) {
            return;
        }
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("it never came: {}", h.state().status.text);
}

fn answer(h: &mut Harness<BimApp>, path: &std::path::Path) {
    let tx = crate::dialog::BEGUN.with(|b| b.borrow_mut().pop()).expect("a file dialog was begun");
    tx.send(Some(vec![path.to_path_buf()])).unwrap();
    h.run();
}

#[test]
fn ctrl_p_opens_the_export_dialog_on_the_plan_and_export_writes_the_pdf_on_a_thread_while_editing_goes_on() {
    let mut h = app(SAMPLE);
    assert!(matches!(h.state().sheet, Sheet::Plan(_)), "the sample opens on a plan");
    h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    h.step(); // The preview is still rendering; `until` waits for it below.
    let d = h.state().export_dialog.as_ref().expect("Ctrl+P opens the Export dialog");
    assert_eq!(d.format, "pdf");
    assert_eq!(d.source, h.state().export_source());
    until(&mut h, |app| app.export_dialog.as_ref().is_some_and(|d| d.preview_ready()));
    // The plan at its own scale is one page; fitted to A4 it is one too, at the scale that fills it.
    assert!(h.query_by_label_contains("1 page").is_some(), "the dialog says how many pages");
    // As tall as its form, not the window: the button sits under the form, not at the screen's foot.
    let (top, bottom) = (h.get_by_label("Format").rect().top(), h.get_by_label("Export…").rect().bottom());
    assert!(bottom - top < 600.0, "the dialog is {} tall", bottom - top);
    h.get_by_role_and_label(Role::RadioButton, "Fit to page").click_accesskit();
    h.step();
    assert_eq!(h.state().export_dialog.as_ref().unwrap().options.page.scale, bimcraft_core::export::page::Scale::Fit);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("plan {1}.pdf");
    h.get_by_label("Export…").click_accesskit();
    h.step();
    assert!(h.state().export_dialog.is_none(), "Export… closes the dialog and asks where");
    let tx = crate::dialog::BEGUN.with(|b| b.borrow_mut().pop()).expect("a file dialog was begun");
    tx.send(Some(vec![file.clone()])).unwrap();
    h.step();
    assert!(h.state().exporting(), "the file is written on a thread of its own");
    // The project can be edited while it is written: the export is of the project as it was.
    h.state_mut().session.execute("level", &json!({"elevation": 9000})).unwrap();
    until(&mut h, |app| !app.exporting());
    let bytes = std::fs::read(&file).unwrap_or_else(|e| panic!("{e}: {}", h.state().status.text));
    assert!(bytes.starts_with(b"%PDF"), "a PDF, named as the dialog gave it, braces and all");
    assert!(!h.state().status.error && h.state().status.text.contains("plan {1}.pdf"), "{}", h.state().status.text);
    // Its settings are kept for the next export.
    h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    h.step();
    assert_eq!(h.state().export_dialog.as_ref().unwrap().options.page.scale, bimcraft_core::export::page::Scale::Fit);
}

#[test]
fn a_cancelled_export_writes_nothing_more_and_says_so() {
    let mut h = app(SAMPLE);
    let dir = tempfile::tempdir().unwrap();
    let m = &h.state().session.model;
    let items = m
        .sheets()
        .into_iter()
        .chain(m.levels().into_iter().map(|(id, _)| id))
        .map(|id| bimcraft_core::export::Item { view: Some(m.guid(id)), format: "png".into() })
        .collect::<Vec<_>>();
    assert!(items.len() > 1);
    let job = bimcraft_core::export::Job { items, folder: dir.path().to_path_buf(), ..Default::default() };
    let (open, gate) = std::sync::mpsc::channel();
    assert!(h.state_mut().start_export_after(job, Some(gate)));
    // While it runs the status bar shows it, with its Cancel. (A frame at a time: the window looks again while it runs.)
    h.step();
    h.get_by_label("Cancel Export").click();
    h.step();
    h.step();
    assert!(h.query_by_label("Cancelling…").is_some());
    open.send(()).unwrap();
    until(&mut h, |app| !app.exporting());
    let status = &h.state().status.text;
    assert!(status.starts_with("Export cancelled"), "{status}");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "nothing was written: it was stopped before the first");
}

#[test]
fn the_format_list_offers_what_the_view_can_be_written_as_and_a_model_format_writes_the_project() {
    let mut h = app(SAMPLE);
    h.state_mut().open_export(Some("dxf"));
    h.run();
    assert_eq!(h.state().export_dialog.as_ref().unwrap().format, "dxf", "a plan is a line drawing");
    // A table format can't take a plan, so the dialog doesn't open on it but on one that can.
    h.state_mut().export_dialog = None;
    h.state_mut().open_export(Some("csv"));
    h.run();
    assert_ne!(h.state().export_dialog.as_ref().unwrap().format, "csv");
    // IFC from a plan is the whole project.
    h.state_mut().export_dialog = None;
    h.state_mut().open_export(Some("ifc"));
    h.run();
    assert_eq!(h.state().export_dialog.as_ref().unwrap().format, "ifc4");
    assert!(h.query_by_label_contains("The whole project").is_some());
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("house.ifc");
    press(&mut h, "Export…");
    answer(&mut h, &file);
    until(&mut h, |app| !app.exporting());
    assert!(std::fs::read_to_string(&file).unwrap().contains("FILE_SCHEMA(('IFC4'))"));
}

#[test]
fn a_custom_region_is_drawn_in_the_plan_while_the_dialog_steps_aside_and_the_export_holds_only_it() {
    let mut h = app(SAMPLE);
    h.state_mut().open_export(Some("dxf"));
    h.run();
    // A CAD drawing takes the colour setting too, though it has no pages.
    assert!(h.query_by_label("Greyscale").is_some());
    pick(&mut h, Role::RadioButton, "Custom region");
    assert!(h.query_by_label("No region drawn yet").is_some());
    press(&mut h, "Draw region…");
    assert!(h.state().export_dialog.as_ref().is_some_and(|d| d.picking), "the dialog steps aside");
    assert!(h.query_by_label("Export…").is_none());
    assert!(matches!(h.state().tool, Tool::ExportRegion(None)));
    // Two corners, opposite: the second brings the dialog back with them.
    click(&mut h, P2(-500.0, 2500.0));
    assert!(matches!(h.state().tool, Tool::ExportRegion(Some(_))));
    click(&mut h, P2(6200.0, 7800.0));
    let d = h.state().export_dialog.as_ref().expect("the dialog is back");
    assert!(!d.picking && d.custom);
    let r = d.region().expect("the region drawn");
    // Where the clicks were, give or take the snap.
    for (got, want) in r.iter().zip([-500.0, 2500.0, 6200.0, 7800.0]) {
        assert!((got - want).abs() < 300.0, "{r:?}");
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("kitchen.dxf");
    press(&mut h, "Export…");
    answer(&mut h, &file);
    until(&mut h, |app| !app.exporting());
    let dxf = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{e}: {}", h.state().status.text));
    // Its extents are the region's, in the model's millimetres.
    let after = |key: &str| -> f64 {
        let at = dxf.find(key).unwrap();
        dxf[at..].lines().nth(2).unwrap().trim().parse().unwrap()
    };
    assert!(after("$EXTMIN") >= r[0] - 1.0 && after("$EXTMAX") <= r[2] + 1.0, "{} to {}", after("$EXTMIN"), after("$EXTMAX"));
    // Esc while drawing brings the dialog back as it was.
    h.state_mut().open_export(Some("pdf"));
    h.run();
    pick(&mut h, Role::RadioButton, "Custom region");
    press(&mut h, "Draw region…");
    key(&mut h, Key::Escape);
    h.run();
    assert!(h.query_by_label("Export…").is_some(), "back, the region still to draw");
    assert!(!h.state().export_dialog.as_ref().unwrap().picking);
}

#[test]
fn a_printer_prints_the_pdf_the_page_setup_makes_and_the_status_says_where_it_went() {
    let mut h = app(SAMPLE);
    let spooler = Arc::new(crate::export::print::Fake { names: vec!["Office".into(), "Plotter".into()], ..Default::default() });
    h.state_mut().spooler = spooler.clone();
    h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    h.run();
    until(&mut h, |app| app.export_dialog.as_ref().is_some_and(|d| d.printers_found() && d.preview_ready()));
    // The printers are listed under the file.
    h.get_all_by_role(Role::ComboBox).find(|n| n.value().as_deref() == Some("File")).expect("the destination").click_accesskit();
    h.run();
    assert!(h.query_by_label("Plotter").is_some());
    h.get_by_label("Office").click();
    h.run();
    let d = h.state().export_dialog.as_ref().unwrap();
    assert_eq!(d.destination, crate::export::Destination::Printer("Office".into()));
    assert_eq!(d.format, "pdf", "a printer prints PDF");
    h.state_mut().export_dialog.as_mut().unwrap().copies = 2;
    h.state_mut().export_dialog.as_mut().unwrap().options.page.paper = Some("A4".into());
    h.state_mut().export_dialog.as_mut().unwrap().options.page.scale = bimcraft_core::export::page::Scale::Fit;
    press(&mut h, "Print");
    assert!(h.state().export_dialog.is_none(), "Print asks for no file");
    until(&mut h, |app| !app.exporting());
    let jobs = spooler.jobs.lock().unwrap().clone();
    assert_eq!(jobs.len(), 1, "{}", h.state().status.text);
    let (printer, copies, media, head) = &jobs[0];
    assert_eq!((printer.as_str(), *copies, media.as_deref()), ("Office", 2, Some("A4")));
    assert!(head.starts_with(b"%PDF"));
    assert_eq!(h.state().status.text, "Sent to Office.");
}

#[test]
fn a_pdf_can_be_an_archive_with_cut_marks_and_the_dialog_says_so() {
    let mut h = app(SAMPLE);
    h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    h.run();
    until(&mut h, |app| app.export_dialog.as_ref().is_some_and(|d| d.preview_ready()));
    // One page: cut marks are for a drawing across several.
    assert!(h.get_by_label("Draw cut marks").accesskit_node().is_disabled());
    {
        let d = h.state_mut().export_dialog.as_mut().unwrap();
        d.options.page.paper = Some("A4".into());
        d.options.page.scale = bimcraft_core::export::page::Scale::Custom(20.0);
        d.options.page.margin = 10.0;
        d.options.pdf.archive = bimcraft_core::pdf::Archive::A2b;
    }
    h.run();
    pick(&mut h, Role::CheckBox, "Draw cut marks");
    assert!(h.state().export_dialog.as_ref().unwrap().options.pdf.cut_marks);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("archive.pdf");
    press(&mut h, "Export…");
    answer(&mut h, &file);
    until(&mut h, |app| !app.exporting());
    let pdf = std::fs::read(&file).unwrap_or_else(|e| panic!("{e}: {}", h.state().status.text));
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("<pdfaid:part>2</pdfaid:part>") && text.contains("<pdfaid:conformance>B</pdfaid:conformance>"));
    assert!(text.matches("/Type/Page/").count() > 1, "tiled at 1 : 20");
}

fn print_sheet() -> String {
    let mut script = stage4::d1_plan().lines().filter(|l| !l.starts_with("graphics ")).collect::<Vec<_>>().join("\n");
    script.push_str(
        r#"
place {"sheet":"А-07","view":"{3D}","at":[288,164],"scale":150}"#,
    );
    script
}

fn check_print(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    let id = ids(h, "sheet")[0];
    h.state_mut().open_sheet(Sheet::Paper(id));
    h.run();
    let before = h.state().session.model.clone();
    let dir = tempfile::tempdir().unwrap();
    let shot = |h: &mut Harness<BimApp>, name: &str| {
        if let Some(out) = out {
            h.render().unwrap().save(out.join(format!("{name}.png"))).unwrap();
        }
    };
    // The last picture is the 3D viewport in the modal, after the one on the sheet behind it.
    let picture = |h: &Harness<BimApp>| {
        let images: Vec<_> = h
            .output()
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Mesh(m) if m.vertices.len() == 4 && m.texture_id != egui::TextureId::default() => Some(m.calc_bounds()),
                _ => None,
            })
            .collect();
        assert!(images.len() >= 2, "{images:?}");
        *images.last().unwrap()
    };
    let mut original = Vec::new();
    for inspect in [false, true] {
        h.key_press_modifiers(Modifiers::COMMAND, Key::P);
        h.step();
        until(h, |a| a.export_dialog.as_ref().is_some_and(|d| d.preview_ready()));
        h.run();
        let setup = h.state().export_dialog.as_ref().unwrap().options.page.clone();
        if inspect {
            shot(h, "overview");
            let small = picture(h);
            press(h, "Размер печати");
            h.get_by_label("К параметрам экспорта");
            shot(h, "detail");
            let enlarged = picture(h);
            assert!(enlarged.width() > small.width() * 4.);
            key(h, Key::ArrowRight);
            assert!((picture(h).left() - enlarged.left() + 48.).abs() < 1.);
            key(h, Key::ArrowLeft);
            let centre = h.ctx.content_rect().center();
            drag_screen(h, centre, centre - vec2(380., 235.), PointerButton::Primary);
            shot(h, "stamp");
            let moved = picture(h);
            assert!(moved.left() < enlarged.left() && moved.top() < enlarged.top());
            key(h, Key::Escape);
            assert_eq!(h.state().export_dialog.as_ref().unwrap().options.page, setup);
            click_at(h, picture(h).center());
            h.get_by_label("К параметрам экспорта");
            let before_calibration = picture(h);
            type_role(h, Role::SpinButton, "Измерьте отрезок линейкой и введите длину", "42,5");
            let calibrated = picture(h);
            assert!((calibrated.width() / before_calibration.width() - 50.8 / 42.5).abs() < 0.01, "{before_calibration:?} {calibrated:?}");
            shot(h, "calibrated");
            press(h, "К параметрам экспорта");
        }
        let path = dir.path().join(format!("sheet-{inspect}.pdf"));
        press(h, "Экспорт…");
        answer(h, &path);
        until(h, |a| !a.exporting());
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.starts_with(b"%PDF"));
        if inspect {
            assert!(original == bytes);
            if let Some(out) = out {
                std::fs::write(out.join("sheet.pdf"), bytes).unwrap();
            }
        } else {
            original = bytes;
        }
        assert_eq!(h.state().session.model, before);
    }
}

#[test]
fn focus_print_size_keeps_sheet_and_pdf() {
    let mut h = app(&print_sheet());
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    h.set_size(vec2(903., 900.));
    h.run();
    check_print(&mut h, None);
}

#[test]
#[ignore]
fn focus_print_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    let mut h = stage4::focus_render_plan(&print_sheet());
    check_print(&mut h, Some(&out));
    h.state_mut().theme_wanted = Some(egui::ThemePreference::Light);
    h.state_mut().light_canvas = true;
    h.set_size(vec2(602., 600.));
    h.run();
    h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    h.step();
    until(&mut h, |a| a.export_dialog.as_ref().is_some_and(|d| d.preview_ready()));
    h.run();
    h.get_by_label("Размер печати").scroll_to_me();
    h.run();
    h.render().unwrap().save(out.join("narrow.png")).unwrap();
    assert!(h.ctx.content_rect().contains_rect(h.get_by_label("Размер печати").rect()));
    press(&mut h, "Размер печати");
    h.render().unwrap().save(out.join("light.png")).unwrap();
    assert!(h.ctx.content_rect().contains_rect(h.get_by_label("К параметрам экспорта").rect()));
    key(&mut h, Key::Escape);
    key(&mut h, Key::Escape);
    assert!(h.state().export_dialog.is_none());
}

fn proof_ready(h: &mut Harness<BimApp>, shown: Id) {
    until(h, |a| a.export_dialog.as_ref().is_some_and(|d| d.proof_ready(shown)));
    h.run();
}

fn check_dark_proof(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    h.set_size(vec2(1280., 800.));
    let s = &mut h.state_mut().session;
    let mut template = json!(bimcraft_core::titleblock::form3::template());
    template["name"] = json!("СПДС");
    s.execute("title_block", &template).unwrap();
    let rows = s
        .script(
            r#"@plan = sheet {"number":"12","name":"Подключение","size":"A3","title_block":"СПДС"}
text {"view":"@plan","at":[255,45],"text":"К узлу"}
@cover = sheet {"number":"11","name":"Общие данные","size":"A2","title_block":"СПДС"}
@extra = sheet {"number":"99","name":"Вне комплекта","size":"A3","title_block":"СПДС"}
text {"view":"@extra","at":[270,45],"text":"Заказчик"}
print_set {"name":"ИОС5","views":["@cover","@plan"],"first_sheet":"66"}"#,
        )
        .unwrap();
    let (plan, note, cover) = (rows[0]["id"].as_u64().unwrap(), rows[1]["id"].as_u64().unwrap(), rows[2]["id"].as_u64().unwrap());
    let before = s.model.clone();
    h.state_mut().open_sheet(Sheet::Paper(cover));
    h.run();
    h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    h.run();
    pick(h, Role::RadioButton, crate::lang::t("Print set"));
    h.state_mut().export_dialog.as_mut().unwrap().copies = 3;
    h.state_mut().export_dialog.as_mut().unwrap().options.page.margin = 7.;
    proof_ready(h, cover);
    let d = h.state().export_dialog.as_ref().unwrap();
    assert_eq!(d.of, crate::export::Of::Set("ИОС5".into()));
    let mut options = d.options.clone();
    h.get_by_label("Листов в одном файле · 2");
    h.get_by_label("Замечаний на листах · 1");
    assert!(h.query_by_label_contains("Заказчик").is_none());
    press(h, "К замечаниям");
    proof_ready(h, plan);
    h.get_by_label("На штампе · К узлу");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("overview.png")).unwrap();
    }
    press(h, "Размер печати");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("inspect.png")).unwrap();
    }
    press(h, "К замечанию · 67");
    assert!(h.state().export_dialog.is_none());
    assert_eq!(h.state().sheet, Sheet::Paper(plan));
    assert_eq!(h.state().selection, [note]);
    assert_eq!(h.state().session.model, before);
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("selected.png")).unwrap();
    }
    drag(h, P2(255., 45.), P2(235., 80.));
    press(h, "Вернуться к печати");
    proof_ready(h, plan);
    h.get_by_label("Лист 67 · Замечаний нет");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("rechecked.png")).unwrap();
    }
    key(h, Key::Escape);
    let d = h.state().export_dialog.as_ref().unwrap();
    assert_eq!(d.source, Some(cover));
    assert_eq!(d.of, crate::export::Of::Set("ИОС5".into()));
    assert_eq!(d.copies, 3);
    assert_eq!(d.options, options);
    h.get_by_label("Замечаний на листах · 0");
    assert!(h.query_by_label("На штампе · К узлу").is_none());
    h.get_by_label("Поля обрезают края листа");
    press(h, "Поля PDF · 0 мм");
    options.page.margin = 0.;
    assert_eq!(h.state().export_dialog.as_ref().unwrap().options, options);
    assert!(h.query_by_label("Поля обрезают края листа").is_none());
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("full-frame.png")).unwrap();
    }
    let tmp = tempfile::tempdir().unwrap();
    let file = out.unwrap_or(tmp.path()).join("proof.pdf");
    press(h, "Экспорт…");
    answer(h, &file);
    until(h, |a| !a.exporting());
    let bytes = std::fs::read(file).unwrap();
    assert!(bytes.starts_with(b"%PDF"));
    h.state_mut().open_sheet(Sheet::Paper(cover));
    h.state_mut().open_export(Some("pdf"));
    let d = h.state_mut().export_dialog.as_mut().unwrap();
    d.of = crate::export::Of::Set("ИОС5".into());
    d.options = options;
    d.copies = 3;
    proof_ready(h, cover);
    let direct = tmp.path().join("direct.pdf");
    press(h, "Экспорт…");
    answer(h, &direct);
    until(h, |a| !a.exporting());
    assert!(bytes == std::fs::read(direct).unwrap());
    assert_eq!(h.state().session.model.print_sets, before.print_sets);
    press(h, "Отменить");
    assert_eq!(h.state().session.model, before);
}

#[test]
fn focus_ios5_dark_proof_returns_to_selected_set() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_dark_proof(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_proof_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_dark_proof(&mut stage4::focus_render_plan(BOX), Some(&out));
}

#[test]
fn focus_ios5_dark_proof_mark_returns_after_crop() {
    let mut h = app(&stage4::ios5_crop_script());
    h.set_size(vec2(1280., 800.));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    let sheet = ids(&h, "sheet")[0];
    h.state_mut().open_sheet(Sheet::Paper(sheet));
    h.run();
    h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    proof_ready(&mut h, sheet);
    press(&mut h, "Марка за границей вида · К-07");
    assert_eq!(h.state().sheet, Sheet::Plan(100000));
    drag(&mut h, P2(4400., 2500.), P2(6100., 2500.));
    h.get_by_label("К-07 · Марка видна на листе");
    h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    proof_ready(&mut h, sheet);
    h.get_by_label("Замечаний на листах · 0");
    key(&mut h, Key::Escape);
    assert!(h.state().export_dialog.is_none());
}

fn check_large_proof(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    h.set_size(vec2(680., 640.));
    let s = &mut h.state_mut().session;
    let mut template = json!(bimcraft_core::titleblock::form3::template());
    template["name"] = json!("СПДС");
    s.execute("title_block", &template).unwrap();
    let mut pages = Vec::new();
    for i in 1..=32 {
        let name = if i == 31 {
            "Схема подключения оборудования диспетчерской и распределительных шкафов".to_owned()
        } else {
            format!("План этажа {i}")
        };
        let row = s.execute("sheet", &json!({"number":i.to_string(),"name":name,"size":"A3","title_block":"СПДС"})).unwrap();
        pages.push(row["id"].as_u64().unwrap());
    }
    let selected = pages[30];
    for i in 0..10 {
        s.execute("text", &json!({"view":selected,"at":[245+i%5*32,25+i/5*20],"text":format!("ШК-{:02}",i+1)})).unwrap();
    }
    s.execute("text", &json!({"view":pages[31],"at":[260,35],"text":"ШК-11"})).unwrap();
    s.execute("print_set", &json!({"name":"ИОС5","views":pages,"first_sheet":"66"})).unwrap();
    h.state_mut().open_sheet(Sheet::Paper(pages[0]));
    h.run();
    h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    h.run();
    pick(h, Role::RadioButton, crate::lang::t("Print set"));
    proof_ready(h, pages[0]);
    press(h, "Просмотр · 11");
    let open = |h: &mut Harness<BimApp>| {
        h.get_all_by_role(Role::ComboBox).find(|n| n.value().is_some_and(|v| v.contains(" / "))).unwrap().click();
        h.run();
    };
    open(h);
    type_into(h, "Номер или название листа", "диспетчерской");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("find.png")).unwrap();
    }
    h.get_by_label_contains("31 / 32").click();
    proof_ready(h, selected);
    h.get_by_label("Замечаний на листах · 11");
    press(h, "Следующий");
    proof_ready(h, pages[31]);
    h.get_by_label("На штампе · ШК-11");
    press(h, "Следующий");
    proof_ready(h, selected);
    for label in ["На штампе · ШК-01", "На штампе · ШК-10", "Размер печати", "Настройки PDF…", "Экспорт…"]
    {
        assert!(h.ctx.content_rect().contains_rect(h.get_by_label(label).rect()), "{label}");
    }
    h.get_by_label("На штампе · ШК-10").scroll_to_me();
    h.run();
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("many.png")).unwrap();
    }
    press(h, "На штампе · ШК-10");
    assert_eq!(h.state().sheet, Sheet::Paper(selected));
    pages.pop();
    pages.swap(1, 30);
    h.state_mut().session.execute("print_set", &json!({"name":"ИОС5","views":pages,"first_sheet":"66"})).unwrap();
    press(h, "Вернуться к печати");
    proof_ready(h, selected);
    h.get_by_label("Замечаний на листах · 10");
    assert!(h.query_by_label("Следующий").is_none());
    assert!(h.get_all_by_role(Role::ComboBox).any(|n| n.value().is_some_and(|v| v.starts_with("2 / 31    Лист 67"))));
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("reordered.png")).unwrap();
    }
    open(h);
    type_into(h, "Номер или название листа", "9999");
    h.get_by_label("Нет совпадений");
    type_into(h, "Номер или название листа", "66");
    h.get_by_label_contains("1 / 31    Лист 66").click();
    proof_ready(h, pages[0]);
    press(h, "Параметры");
    h.get_by_label("Листов в одном файле · 31");
    press(h, "Просмотр · 10");
    press(h, "К замечаниям");
    proof_ready(h, selected);
    h.set_size(vec2(1280., 800.));
    h.run();
    h.get_by_label("Замечаний на листах · 10");
    h.get_by_label("Листов в одном файле · 31");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("wide.png")).unwrap();
    }
}

#[test]
fn focus_ios5_dark_proof_set_narrow() {
    let mut h = app(BOX);
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_large_proof(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_proof_set_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_large_proof(&mut stage4::focus_render_plan(BOX), Some(&out));
}

fn check_spec_pdf(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    let s = &mut h.state_mut().session;
    s.execute("language", &json!({"code":"ru"})).unwrap();
    s.execute("project_info",&json!({"name":"Учебный проект","number":"0377-СС","building":"Учебный корпус","organization":"Мастерская","author":"Петров","status":"Р"})).unwrap();
    for i in 1..=34 {
        s.execute("wire", &json!({"points":[[0,i*200],[6000,i*200]],"system":"sot","cable":format!("Кабель связи {i:02}")})).unwrap();
    }
    let revision = s.revision();
    let before = s.execute("electrical_specification", &json!({})).unwrap();
    assert!(before["items"].as_array().unwrap().len() >= 34);
    h.run();
    press(h, "Листы");
    press(h, "Спецификация и ВОР");
    press(h, "СО · PDF");
    let wait = |h: &mut Harness<BimApp>| {
        until(h, |a| a.specification.as_ref().is_some_and(|v| v.proof_ready()));
        h.run();
    };
    wait(h);
    type_into(h, "Обозначение СО", "0377-СС.СО");
    press(h, "Обновить");
    wait(h);
    h.get_by_label("Форма 3 · А3");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("first.png")).unwrap();
    }
    press(h, "Строки");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("rows.png")).unwrap();
    }
    press(h, "Штамп");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("stamp.png")).unwrap();
    }
    press(h, "Далее");
    h.get_by_label("Форма 6 · А3");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("continuation.png")).unwrap();
    }
    press(h, "Весь лист");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("second.png")).unwrap();
    }
    h.get_by_label("Уточнить на листе · 9");
    press(h, "К позиции 26");
    h.get_by_label("▶ 26");
    press(h, "К листу СО · 2");
    press(h, "Строки");
    let row = h.get_by_label("Открыть позицию 28").rect();
    click_at(h, row.left_center() + vec2(40., 0.));
    let selected = h.get_by_label("▶ 28").rect();
    assert!(h.ctx.content_rect().contains_rect(selected));
    h.get_by_label_contains("Не заполнено ·");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("position.png")).unwrap();
    }
    press(h, "К листу СО · 2");
    h.get_by_label("Форма 6 · А3");
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Обозначение СО").value().as_deref(), Some("0377-СС.СО"));
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("return.png")).unwrap();
    }
    for n in 29..=34 {
        press(h, &format!("К позиции {n}"));
        h.get_by_label(&format!("▶ {n}"));
        press(h, "К листу СО · 2");
    }
    h.get_by_label("Открыть позицию 34");
    h.get_by_label("К позиции 26");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("last.png")).unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let path = out.unwrap_or(dir.path()).join("spec.pdf");
    press(h, "Сохранить PDF…");
    answer(h, &path);
    let bytes = std::fs::read(path).unwrap();
    assert!(bytes.starts_with(b"%PDF"));
    let check = dir.path().join("direct.pdf");
    bimcraft_core::low_voltage::quantity::specification_proof(&h.state().session.model, "0377-СС.СО").unwrap().save_pdf(&check).unwrap();
    assert!(bytes == std::fs::read(check).unwrap());
    type_into(h, "Обозначение СО", "Новый шифр");
    assert!(h.query_by_label("Сохранить PDF…").is_none());
    press(h, crate::lang::t("Specification"));
    assert_eq!(h.state_mut().session.revision(), revision);
    assert_eq!(h.state_mut().session.execute("electrical_specification", &json!({})).unwrap(), before);
}

#[test]
fn focus_ios5_dark_spec_pages() {
    let mut h = app(BOX);
    h.set_size(vec2(1280., 800.));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_spec_pdf(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_spec_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_spec_pdf(&mut stage4::focus_render_plan(BOX), Some(&out));
}

pub(super) const SOT_CABLE: &str = "ITK F/UTP кат.5E 4х2х0,52 solid PVCLS нг(А)-LSLTx (LC1-C5E04-328-T-P-R)";
const SECOND_CABLE: &str = "ITK U/UTP кат. 5E PVCLSнг(А)-LSLTx 4х2х0,52 (LC1-C5E04-128-T-P-R)";

pub(super) const SPS_CABLE: &str = "ITK КПСнг(А)-FRLSLTх 1х2х0,5 (FR1-01-U-5504)";

pub(super) fn load_cables(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    use bimcraft_core::ods;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("cables.ods");
    let mut rows = vec![ods::catalogue_rows(&h.state().session.model)[0].clone()];
    for (name, d) in [(SOT_CABLE, "6.1"), (SECOND_CABLE, "5.2"), (SPS_CABLE, "6.5")] {
        let (mark, article) = name.strip_prefix("ITK ").unwrap().trim_end_matches(')').rsplit_once(" (").unwrap();
        rows.push(
            ["", "wire", name, d, d, "true", "Copper", &format!("Кабель {mark}"), "ITK", article, "ITK", "", "", "", "", ""]
                .map(String::from)
                .to_vec(),
        );
    }
    std::fs::write(&path, ods::write(&rows).unwrap()).unwrap();
    let path = std::env::var_os("BIMCRAFT_TEST_CABLES").filter(|_| out.is_some()).map(std::path::PathBuf::from).unwrap_or(path);
    h.state_mut().session.execute("catalogue_import", &json!({"path":path})).unwrap();
    h.state_mut().session.execute("language", &json!({"code":"ru"})).unwrap();
    h.run();
    if h.state().show_catalogue {
        press(h, "Закрыть");
    }
}
fn check_grouped_wire(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    load_cables(h, out);
    h.state_mut().set_tool(Tool::Run("wire", None));
    h.run();
    let selector = h.get_by_label("Тип кабеля").rect().center();
    click_at(h, selector);
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("catalogue.png")).unwrap();
    }
    let search = h.get_by_label("Марка или артикул").rect();
    type_into(h, "Марка или артикул", "328-t-p-r");
    assert_eq!(search, h.get_by_label("Марка или артикул").rect());
    assert!(h.query_by_label(SECOND_CABLE).is_none());
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("filter.png")).unwrap();
    }
    let point = h.get_by_label(SOT_CABLE).rect().center();
    click_at(h, point);
    let name = h.state().types["wire"].clone();
    assert_eq!(name, SOT_CABLE);
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("chosen.png")).unwrap();
    }
    h.state_mut().set_tool(Tool::Modify);
    let s = &mut h.state_mut().session;
    s.execute(
        "project_info",
        &json!({"name":"Учебный проект","number":"0377-СС","building":"Учебный корпус","organization":"Мастерская","status":"Р"}),
    )
    .unwrap();
    let mut wires = Vec::new();
    for i in 1..=34 {
        let wire = s.execute("wire", &json!({"points":[[0,i*200],[6000,i*200]],"system":"sot","type":name})).unwrap();
        wires.push(wire["ids"][0].as_u64().unwrap());
    }
    let before = s.execute("electrical_specification", &json!({})).unwrap();
    assert_eq!(before["items"].as_array().unwrap().len(), 1);
    assert_eq!(before["items"][0]["length_mm"], 204000.);
    assert_eq!(before["items"][0]["quantity"], 204.);
    assert_eq!(before["rows"][0][1], "Кабель F/UTP кат.5E 4х2х0,52 solid PVCLS нг(А)-LSLTx");
    assert_eq!(before["rows"][0][3], "LC1-C5E04-328-T-P-R");
    assert_eq!(before["rows"][0][4], "ITK");
    assert_eq!(before["items"][0]["elements"].as_array().unwrap().len(), 34);
    let revision = s.revision();
    h.run();
    press(h, "Листы");
    press(h, "Спецификация и ВОР");
    press(h, "СО · PDF");
    let wait = |h: &mut Harness<BimApp>| {
        until(h, |a| a.specification.as_ref().is_some_and(|v| v.proof_ready()));
        h.run();
    };
    wait(h);
    h.get_by_label("№1 · ITK · LC1-C5E04-328-T-P-R · Отрезков 34 · Всего 204 м");
    type_into(h, "Обозначение СО", "0377-СС.СО");
    press(h, "Обновить");
    wait(h);
    let dir = tempfile::tempdir().unwrap();
    let file = out.unwrap_or(dir.path()).join("grouped.pdf");
    press(h, "Сохранить PDF…");
    answer(h, &file);
    assert!(std::fs::read(file).unwrap().starts_with(b"%PDF"));
    press(h, "Строки");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("grouped-row.png")).unwrap();
    }
    press(h, "Открыть позицию 1");
    h.get_by_label("▶ 1");
    press(h, "На плане · 34");
    assert!(h.state().focus_layout.navigator.is_none());
    h.get_by_label("LC1-C5E04-328-T-P-R · 204 м");
    let mut selected = h.state().selection.clone();
    selected.sort_unstable();
    assert_eq!(selected, wires);
    let first = h.get_by_label(&format!("№{} · Кабель · 6 м", wires[0])).rect();
    let second = h.get_by_label(&format!("№{} · Кабель · 6 м", wires[1])).rect();
    assert!(first.top() < second.top());
    assert!(h.state().options_rect.contains_rect(first));
    assert_eq!(h.state_mut().session.revision(), revision);
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("plan.png")).unwrap();
    }
    let target = wires[27];
    type_into(h, "Номер участка", "999999999");
    h.get_by_label("Участок не найден");
    assert_eq!(h.state().selection.len(), 34);
    type_into(h, "Номер участка", &target.to_string());
    let label = format!("№{target} · Кабель · 6 м");
    assert!(h.query_by_label(&format!("№{} · Кабель · 6 м", wires[0])).is_none());
    let point = h.get_by_label(&label).rect().center();
    h.hover_at(point);
    h.run();
    assert_eq!(h.state().schedule_hover, Some(target));
    assert_eq!(h.state().selection.len(), 34);
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("located.png")).unwrap();
    }
    press(h, &label);
    assert_eq!(h.state().selection, vec![target]);
    assert_eq!(h.state_mut().session.revision(), revision);
    // A different designation sorts ahead of the original, shifting the row number.
    h.state_mut().session.execute("wire", &json!({"points":[[0,8000],[3000,8000]],"system":"ots","type":SECOND_CABLE})).unwrap();
    h.run();
    press(h, "Вернуться к СО");
    assert_eq!(h.state().focus_layout.navigator, Some(crate::engineer::layout::Navigator::Sheets));
    wait(h);
    h.get_by_label("№2 · ITK · LC1-C5E04-328-T-P-R · Отрезков 34 · Всего 204 м");
    h.get_by_label("Открыть позицию 2");
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Обозначение СО").value().as_deref(), Some("0377-СС.СО"));
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("renumbered.png")).unwrap();
    }
    press(h, "Открыть позицию 2");
    h.get_by_label("▶ 2");
    press(h, "На плане · 34");
    h.state_mut().session.execute("wire", &json!({"points":[[0,9000],[3000,9000]],"system":"sot","type":name})).unwrap();
    h.run();
    press(h, "Вернуться к СО");
    h.get_by_label("Состав позиции изменился. Выберите строку заново.");
    assert!(h.query_by_label_contains("▶ ").is_none());
    h.get_by_label("На плане · 35");
}

#[test]
fn focus_ios5_dark_wire_group_and_plan_return() {
    let mut h = app(BOX);
    h.set_size(vec2(1280., 800.));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_grouped_wire(&mut h, None);
}

#[test]
#[ignore]
fn focus_ios5_dark_wire_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_grouped_wire(&mut stage4::focus_render_plan(BOX), Some(&out));
}

fn check_wire_leg(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    load_cables(h, out);
    let s = &mut h.state_mut().session;
    s.script(r#"language {"code":"ru"}
@wire = wire {"points":[[1000,1000],[7000,1000]],"offset":2000,"system":"sps","type":"ITK КПСнг(А)-FRLSLTх 1х2х0,5 (FR1-01-U-5504)","reserve":10}
@device = component {"family":"Fire Alarm Panel","at":[7000,2500],"offset":2000}
wire_connect {"wire":"@wire.ids.0","device":"@device","end":1,"point":[0,0,0]}"#).unwrap();
    let before = s.execute("electrical_specification", &json!({})).unwrap();
    let item = before["items"].as_array().unwrap().iter().find(|item| item["kind"] == "wire").unwrap();
    assert_eq!(item["elements"].as_array().unwrap().len(), 2, "{item}");
    assert!((item["length_mm"].as_f64().unwrap() - 8250.).abs() < 0.001, "{item}");
    let leg = item["elements"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(serde_json::Value::as_u64)
        .find(|&id| s.model.run_of(id).unwrap().feeder.is_some())
        .unwrap();
    let revision = s.revision();
    h.run();
    press(h, "Листы");
    press(h, "Спецификация и ВОР");
    press(h, "На плане · 2");
    h.get_by_label("Трасса 6 м · Подводки 1,5 м");
    h.get_by_label("Запас 0,75 м");
    h.get_by_label("FR1-01-U-5504 · 8,25 м");
    let label = format!("№{leg} · Подводка · 1,5 м");
    let pos = h.get_by_label(&label).rect().center();
    h.hover_at(pos);
    h.run();
    assert_eq!(h.state().schedule_hover, Some(leg));
    assert_eq!(h.state().selection.len(), 2);
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("leg.png")).unwrap();
    }
    press(h, &label);
    assert_eq!(h.state().selection, [leg]);
    press(h, "Вернуться к СО");
    h.get_by_label("8,25 м");
    assert_eq!(h.state_mut().session.revision(), revision);
    assert_eq!(h.state_mut().session.execute("electrical_specification", &json!({})).unwrap(), before);
}
#[test]
fn focus_ios5_dark_wire_leg() {
    let mut h = app(BOX);
    h.set_size(vec2(1280., 800.));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_wire_leg(&mut h, None);
}
#[test]
#[ignore]
fn focus_ios5_dark_wire_leg_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_wire_leg(&mut stage4::focus_render_plan(BOX), Some(&out));
}

fn check_wire_levels(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    use crate::engineer::directory::Visibility;
    load_cables(h, out);
    let lower = h.state().plan_level().unwrap();
    let s = &mut h.state_mut().session;
    let upper = s.execute("level", &json!({"name":"Этаж 2","elevation":3600})).unwrap()["id"].as_u64().unwrap();
    let mut wires = Vec::new();
    for i in 0..10 {
        let level = if i < 2 { upper } else { lower };
        let x = if i < 2 { 15000 } else { 0 };
        let y = i * 500;
        let id = s.execute("wire", &json!({"level":level,"type":SOT_CABLE,"system":"sot","points":[[x,y],[x+6000,y]]})).unwrap()["ids"][0]
            .as_u64()
            .unwrap();
        wires.push(id);
    }
    let before = s.execute("electrical_specification", &json!({})).unwrap();
    let revision = s.revision();
    h.run();
    press(h, "Системы");
    let hidden = Visibility::Hide(Arc::new([wires[0]].into_iter().collect()));
    h.state_mut().network_view.visibility = Some(hidden.clone());
    h.run();
    press(h, "Листы");
    press(h, "Спецификация и ВОР");
    press(h, "На плане · 10");
    assert_eq!(h.state().plan_level(), Some(lower));
    h.get_by_label("LC1-C5E04-328-T-P-R · 60 м");
    let local = format!("№{} · Кабель · 6 м", wires[2]);
    h.get_by_label(&local);
    type_into(h, "Номер участка", &wires[1].to_string());
    h.get_by_label(&format!("№{} · Кабель · 6 м · Этаж 2", wires[1]));
    assert!(h.query_by_label(&local).is_none());
    pick(h, Role::ComboBox, "Этаж трассы");
    press(h, "Этаж 2 · 2 из 10");
    assert_eq!(h.state().plan_level(), Some(upper));
    assert_eq!(h.state().selection.len(), 10);
    let masked = format!("№{} · Кабель · 6 м · Скрыт выбором систем", wires[0]);
    let pos = h.get_by_label(&masked).rect().center();
    h.hover_at(pos);
    h.run();
    assert_eq!(h.state().schedule_hover, None);
    let second = format!("№{} · Кабель · 6 м", wires[1]);
    let pos = h.get_by_label(&second).rect().center();
    h.hover_at(pos);
    h.run();
    assert_eq!(h.state().schedule_hover, Some(wires[1]));
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("levels.png")).unwrap();
    }
    press(h, &second);
    assert_eq!(h.state().selection, [wires[1]]);
    press(h, "Вернуться к СО");
    h.get_by_label("На плане · 10");
    press(h, "На плане · 10");
    assert_eq!(h.state().plan_level(), Some(upper));
    pick(h, Role::ComboBox, "Этаж трассы");
    press(h, "Уровень 1 · 8 из 10");
    assert_eq!(h.state().plan_level(), Some(lower));
    type_into(h, "Номер участка", &wires[0].to_string());
    let remote = format!("№{} · Кабель · 6 м · Этаж 2", wires[0]);
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("search.png")).unwrap();
    }
    press(h, &remote);
    assert_eq!(h.state().plan_level(), Some(upper));
    assert_eq!(h.state().selection, [wires[0]]);
    assert_eq!(h.state().status.text, format!("№{} · Скрыт выбором систем", wires[0]));
    h.get_by_label("На этом плане кабель не виден");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("hidden.png")).unwrap();
    }
    for x in [15000., 18000.] {
        h.state_mut().selection = vec![wires[0]];
        h.run();
        drag(h, P2(x, 0.), P2(x, -800.));
        assert_eq!(h.state_mut().session.revision(), revision);
    }
    press(h, "Вернуться к СО");
    h.get_by_label("На плане · 10");
    assert!(h.state().network_view().unwrap().visibility.as_ref() == Some(&hidden));
    assert_eq!(h.state_mut().session.revision(), revision);
    assert_eq!(h.state_mut().session.execute("electrical_specification", &json!({})).unwrap(), before);
}
#[test]
fn focus_ios5_dark_wire_levels() {
    let mut h = app(BOX);
    h.set_size(vec2(903., 900.));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_wire_levels(&mut h, None);
}
#[test]
#[ignore]
fn focus_ios5_dark_wire_levels_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_wire_levels(&mut stage4::focus_render_plan(BOX), Some(&out));
}

fn check_work_plan(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    load_cables(h, out);
    let s = &mut h.state_mut().session;
    let setup = s
        .script(
            r#"@wall = wall {"points":[[0,0],[6000,0]],"height":3000}
@tray = cable_carrier {"points":[[3000,-2400],[3000,2400]],"offset":1800,"type":"Tray 100 x 50"}"#,
        )
        .unwrap();
    let tray = &setup[1]["ids"][0];
    for cable in [SOT_CABLE, SECOND_CABLE] {
        s.execute("wire", &json!({"in_carrier":tray,"system":"sot","type":cable})).unwrap();
    }
    s.execute("passage", &json!({"host":setup[0]["ids"][0],"route":tray,"insert":"Гильза D110","seal":"Состав","width":500,"height":400}))
        .unwrap();
    let before = s.execute("electrical_specification", &json!({})).unwrap();
    let revision = s.revision();
    assert_eq!(before["work"].as_array().unwrap().len(), 2);
    let seal = |r: &serde_json::Value| {
        r["work"].as_array().unwrap().iter().find(|w| w["work"] == "Заделка проходки").unwrap()["position"].as_u64().unwrap() as usize
    };
    let pos = seal(&before);
    let opening = before["items"][pos - 1]["elements"][0].as_u64().unwrap();
    assert_eq!(before["items"][pos - 2]["elements"][0], opening);
    h.run();
    press(h, "Листы");
    press(h, "Спецификация и ВОР");
    type_into(h, "Поиск в СО", "328-t-p-r");
    h.get_by_label("LC1-C5E04-328-T-P-R");
    assert!(h.query_by_label("LC1-C5E04-128-T-P-R").is_none());
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("article.png")).unwrap();
    }
    press(h, "На плане · 1");
    assert_eq!(
        h.state().selection,
        [before["items"].as_array().unwrap().iter().find(|i| i["name"] == SOT_CABLE).unwrap()["elements"][0].as_u64().unwrap()]
    );
    press(h, "Вернуться к СО");
    h.get_by_label("Сбросить поиск");
    press(h, "Сбросить поиск");
    h.get_by_label("LC1-C5E04-128-T-P-R");
    press(h, "ВОР");
    h.get_by_label("Монтаж закладной");
    h.get_by_label("Заделка проходки");
    press(h, &format!("№{pos} · План"));
    assert_eq!(h.state().selection, [opening]);
    assert!(h.state().options_rect.contains_rect(h.get_by_label("ПР-01").rect()));
    h.get_by_label("ПР-01 · Заделка проходки");
    let model = h.state_mut().view_model();
    assert_eq!(h.state().work_marker(&h.ctx, &model), Some((P2(3000., 0.), "ПР-01 · Создано".to_owned(), false)));
    assert_eq!(h.state_mut().session.revision(), revision);
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("opening.png")).unwrap();
    }
    let s = &mut h.state_mut().session;
    s.execute("wire", &json!({"points":[[0,4000],[3000,4000]],"system":"ots","type":SECOND_CABLE})).unwrap();
    let after = s.execute("electrical_specification", &json!({})).unwrap();
    let next = seal(&after);
    assert_ne!(next, pos);
    let revision = s.revision();
    h.run();
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowLeft);
    h.run();
    assert!(h.get_by_label(&format!("▶ {next} · План")).is_focused());
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("work.png")).unwrap();
    }
    key(h, Key::Enter);
    assert_eq!(h.state().selection, [opening]);
    h.get_by_label("ПР-01 · Заделка проходки");
    press(h, "Вернуться к ВОР");
    press(h, "Спецификация");
    h.get_by_label(&format!("▶ {next}"));
    assert_eq!(h.state_mut().session.revision(), revision);
    assert_eq!(h.state_mut().session.execute("electrical_specification", &json!({})).unwrap(), after);
    let plan = h.state().plan_level().unwrap();
    h.state_mut().session.execute("graphics", &json!({"view":plan,"hide_elements":[opening]})).unwrap();
    h.run();
    press(h, "ВОР");
    press(h, &format!("№{next} · План"));
    h.get_by_label_contains("Скрыт на плане");
    let model = h.state_mut().view_model();
    assert!(h.state().work_marker(&h.ctx, &model).is_none());
    assert!(h.state().graphics_shown().elements[&gid(h, opening)].hidden);
    h.state_mut().session.execute("passage", &json!({"mark":"ПР-01","seal":""})).unwrap();
    h.run();
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowLeft);
    h.run();
    h.get_by_label("Состав позиции изменился. Выберите строку заново.");
    key(h, Key::Enter);
    h.get_by_label("Монтаж закладной");
    assert!(h.query_by_label("Заделка проходки").is_none());
    assert!(h.query_by_label_contains("▶ ").is_none());
}

#[test]
fn focus_ios5_dark_work_plan() {
    let mut h = app("");
    h.set_size(vec2(903., 900.));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_work_plan(&mut h, None);
}
#[test]
#[ignore]
fn focus_ios5_dark_work_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_work_plan(&mut stage4::focus_render_plan(""), Some(&out));
}

fn check_request(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    load_cables(h, out);
    let s = &mut h.state_mut().session;
    let setup = s
        .script(
            r#"@wall = wall {"points":[[0,0],[6000,0]],"height":3000}
@tray = cable_carrier {"points":[[3000,-2400],[3000,2400]],"offset":1800,"type":"Tray 100 x 50"}"#,
        )
        .unwrap();
    let tray = setup[1]["ids"][0].as_u64().unwrap();
    s.execute("wire", &json!({"in_carrier":tray,"system":"sot","type":SOT_CABLE})).unwrap();
    s.execute(
        "passage",
        &json!({"action":"request","host":setup[0]["ids"][0],"route":tray,"insert":"Гильза D110","seal":"Состав","width":500,"height":400}),
    )
    .unwrap();
    let before = s.execute("electrical_specification", &json!({})).unwrap();
    let pos = before["work"][0]["position"].as_u64().unwrap();
    assert_eq!(before["work"][0]["work"], "Монтаж закладной");
    let revision = s.revision();
    h.run();
    press(h, "Листы");
    press(h, "Спецификация и ВОР");
    press(h, "ВОР");
    press(h, &format!("№{pos} · План"));
    assert_eq!(h.state().selection, [tray]);
    assert!(h.state().options_rect.contains_rect(h.get_by_label("Задание · Отверстия нет").rect()));
    let model = h.state_mut().view_model();
    assert_eq!(h.state().work_marker(&h.ctx, &model), Some((P2(3000., 0.), "ПР-01 · Задание".into(), true)));
    assert!(model.passages[0].opening.is_none());
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("request.png")).unwrap();
    }
    let reference = "Ссылка на согласование";
    h.get_by_role_and_label(Role::TextInput, reference).scroll_to_me();
    h.run();
    type_into(h, reference, "АР-17");
    assert_eq!(h.state_mut().session.revision(), revision);
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("reference.png")).unwrap();
    }
    press(h, "Согласовать");
    let s = &mut h.state_mut().session;
    let opening = s.model.elements.id(s.model.passages[0].opening.expect("approved")).unwrap();
    let approved = s.execute("electrical_specification", &json!({})).unwrap();
    assert_eq!(approved["work"][0]["status"], "Согласовано");
    let next = approved["work"][0]["position"].as_u64().unwrap();
    let revision = s.revision();
    press(h, "Вернуться к ВОР");
    press(h, &format!("▶ {next} · План"));
    assert_eq!(h.state().selection, [opening]);
    assert!(h.state().options_rect.contains_rect(h.get_by_label("ПР-01").rect()));
    h.get_by_label("Согласовано · 500×400 мм");
    let reference = h.get_by_label("Основание · АР-17").rect();
    assert!(h.state().options_rect.contains_rect(reference), "{reference:?} in {:?}", h.state().options_rect);
    let model = h.state_mut().view_model();
    assert_eq!(h.state().work_marker(&h.ctx, &model), Some((P2(3000., 0.), "ПР-01 · Согласовано".into(), false)));
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("approved.png")).unwrap();
    }
    let s = &mut h.state_mut().session;
    assert_eq!(s.revision(), revision);
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.execute("electrical_specification", &json!({})).unwrap(), before);
    h.run();
    press(h, "Вернуться к ВОР");
    press(h, &format!("▶ {pos} · План"));
    assert!(h.state().options_rect.contains_rect(h.get_by_label("Задание · Отверстия нет").rect()));
    assert_eq!(h.state().selection, [tray]);
    // Same mark, work and route, but a different host must require a fresh choice.
    let s = &mut h.state_mut().session;
    s.execute("passage", &json!({"mark":"ПР-01","action":"remove"})).unwrap();
    let wall = s.execute("wall", &json!({"points":[[0,1200],[6000,1200]],"height":3000})).unwrap();
    s.execute("passage",&json!({"mark":"ПР-01","action":"request","host":wall["ids"][0],"route":tray,"insert":"Гильза D110","seal":"Состав","width":500,"height":400})).unwrap();
    let moved = s.execute("electrical_specification", &json!({})).unwrap();
    assert_eq!(moved["work"], before["work"]);
    h.run();
    press(h, "Вернуться к ВОР");
    h.get_by_label("Состав позиции изменился. Выберите строку заново.");
    assert!(h.query_by_label_contains("▶ ").is_none());
    press(h, &format!("№{pos} · План"));
    let model = h.state_mut().view_model();
    assert_eq!(h.state().work_marker(&h.ctx, &model).unwrap().0, P2(3000., 1200.));
}

#[test]
fn focus_ios5_dark_request_plan() {
    let mut h = app("");
    h.set_size(vec2(903., 900.));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_request(&mut h, None);
}
#[test]
#[ignore]
fn focus_ios5_dark_request_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_request(&mut stage4::focus_render_plan(""), Some(&out));
}

fn check_spec_keys(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    load_cables(h, out);
    let s = &mut h.state_mut().session;
    let mut y = 0;
    for system in ["sot", "skud", "lan", "sks"] {
        for cable in [SOT_CABLE, SECOND_CABLE] {
            y += 300;
            s.execute("wire", &json!({"type":cable,"points":[[0,y],[6000,y]],"system":system})).unwrap();
        }
    }
    let fire =
        s.execute("wire", &json!({"type":SPS_CABLE,"points":[[0,3200],[6000,3200]],"system":"sps"})).unwrap()["ids"][0].as_u64().unwrap();
    let before = s.execute("electrical_specification", &json!({})).unwrap();
    let rows = before["items"].as_array().unwrap();
    assert_eq!(rows.len(), 9);
    let revision = s.revision();
    h.run();
    press(h, "Листы");
    press(h, "Спецификация и ВОР");
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    h.run();
    let search = "Поиск в СО";
    assert!(
        h.get_by_role_and_label(Role::TextInput, search).is_focused(),
        "focused={:?}, typed={:?}, taken={}",
        h.ctx.memory(|m| m.focused()),
        h.state().typed,
        h.state().keys_taken(&h.ctx)
    );
    h.event(Event::Text("5504".into()));
    h.run();
    h.get_by_label("Найдено позиций · 1 из 9");
    key(h, Key::Enter);
    assert_eq!(h.state().selection, [fire]);
    if out.is_none() {
        h.set_size(vec2(800., 800.));
        h.run();
    }
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowLeft);
    h.run();
    let field = h.get_by_role_and_label(Role::TextInput, search);
    assert!(field.is_focused());
    assert_eq!(field.value().as_deref(), Some("5504"));
    h.get_by_label("▶ 9");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("returned.png")).unwrap();
    }
    key(h, Key::Escape);
    assert!(
        h.get_by_role_and_label(Role::TextInput, search).is_focused(),
        "focused={:?}, typed={:?}, taken={}",
        h.ctx.memory(|m| m.focused()),
        h.state().typed,
        h.state().keys_taken(&h.ctx)
    );
    assert_eq!(h.state().selection, [fire]);
    assert!(h.query_by_label("Сбросить поиск").is_none());
    let bottom = h.get_by_label("▶ 9").rect();
    assert!(bottom.top() > h.get_by_label(search).rect().bottom() && bottom.bottom() < 500., "{bottom:?}");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("full.png")).unwrap();
    }
    key(h, Key::ArrowUp);
    h.get_by_label("▶ 8");
    h.event(Event::Text("000-нет".into()));
    h.run();
    h.get_by_label("Найдено позиций · 0 из 9");
    key(h, Key::Enter);
    assert_eq!(h.state().selection, [fire]);
    key(h, Key::Escape);
    h.event(Event::Text("328-t-p-r".into()));
    h.run();
    h.get_by_label("Найдено позиций · 4 из 9");
    key(h, Key::Enter);
    assert!(h.state().specification.is_some());
    key(h, Key::ArrowDown);
    let matches: Vec<_> = rows.iter().filter(|item| item["name"] == SOT_CABLE).collect();
    h.get_by_label(&format!("▶ {}", matches[1]["position"]));
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("matches.png")).unwrap();
    }
    key(h, Key::Enter);
    assert_eq!(h.state().selection, [matches[1]["elements"][0].as_u64().unwrap()]);
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowLeft);
    h.run();
    key(h, Key::Escape);
    key(h, Key::Escape);
    assert!(!h.get_by_role_and_label(Role::TextInput, search).is_focused());
    assert_eq!(h.state().selection, [matches[1]["elements"][0].as_u64().unwrap()]);
    assert_eq!(h.state_mut().session.revision(), revision);
    assert_eq!(h.state_mut().session.execute("electrical_specification", &json!({})).unwrap(), before);
}
#[test]
fn focus_ios5_dark_keys_spec() {
    let mut h = app("");
    h.set_size(vec2(903., 900.));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_spec_keys(&mut h, None);
}
#[test]
#[ignore]
fn focus_ios5_dark_keys_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_spec_keys(&mut stage4::focus_render_plan(""), Some(&out));
}

fn check_long_work(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    load_cables(h, out);
    let s = &mut h.state_mut().session;
    let tray = s.execute("cable_carrier", &json!({"points":[[3000,-2400],[3000,44000]],"offset":1800,"type":"Tray 100 x 50"})).unwrap();
    let id = &tray["ids"][0];
    s.execute("wire", &json!({"in_carrier":id,"system":"sot","type":SOT_CABLE})).unwrap();
    for y in (0..42000).step_by(3000) {
        let wall = s.execute("wall", &json!({"points":[[0,y],[6000,y]],"height":3000})).unwrap();
        s.execute("passage", &json!({"host":wall["ids"][0],"route":id,"insert":"Гильза D110","seal":"Состав","width":500,"height":400}))
            .unwrap();
    }
    let report = s.execute("electrical_specification", &json!({})).unwrap();
    let revision = s.revision();
    let rows = report["work"].as_array().unwrap();
    assert_eq!(rows.len(), 28);
    let row = rows.last().unwrap();
    let pos = row["position"].as_u64().unwrap() as usize;
    let opening = report["items"][pos - 1]["elements"][0].as_u64().unwrap();
    let mark = row["mark"].as_str().unwrap();
    let work = row["work"].as_str().unwrap();
    h.run();
    press(h, "Листы");
    press(h, "Спецификация и ВОР");
    press(h, "ВОР");
    let header = "Наименование работ";
    let top = h.get_by_label(header).rect();
    let last = format!("№{pos} · План");
    h.get_by_label(&last).scroll_to_me();
    h.run();
    assert_eq!(h.get_by_label(header).rect(), top);
    let bottom = h.get_by_label(&last).rect();
    assert!(bottom.top() > top.bottom() && bottom.bottom() < 500., "{bottom:?}");
    press(h, &last);
    assert_eq!(h.state().selection, [opening]);
    h.get_by_label(&format!("{mark} · {work}"));
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowLeft);
    h.run();
    let summary = format!("№{pos} · {mark} · {work}");
    h.get_by_label(&summary);
    let selected_label = format!("▶ {pos} · План");
    let selected = h.get_by_label(&selected_label);
    assert!(selected.is_focused());
    assert!(selected.rect().top() > top.bottom() && selected.rect().bottom() < 500.);
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("bottom.png")).unwrap();
    }
    h.get_by_label(&format!("№{} · План", rows[0]["position"])).scroll_to_me();
    h.run();
    assert_eq!(h.get_by_label(header).rect(), top);
    assert!(h.get_by_label(&summary).rect().bottom() < top.top());
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("top.png")).unwrap();
    }
    assert!(h.get_by_label(&selected_label).rect().top() > 500.);
    press(h, "К строке");
    let selected = h.get_by_label(&selected_label);
    assert!(selected.is_focused());
    assert!(selected.rect().top() > top.bottom() && selected.rect().bottom() < 500.);
    assert_eq!(h.state().selection, [opening]);
    assert_eq!(h.state_mut().session.revision(), revision);
    assert_eq!(h.state_mut().session.execute("electrical_specification", &json!({})).unwrap(), report);
}
#[test]
fn focus_ios5_dark_work_long() {
    let mut h = app("");
    h.set_size(vec2(903., 900.));
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_long_work(&mut h, None);
}
#[test]
#[ignore]
fn focus_ios5_dark_work_long_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_long_work(&mut stage4::focus_render_plan(""), Some(&out));
}

fn check_work_read(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    load_cables(h, out);
    let s = &mut h.state_mut().session;
    let setup = s
        .script(
            r#"@wall = wall {"points":[[0,0],[6000,0]],"height":3000}
@tray = cable_carrier {"points":[[3000,-2400],[3000,2400]],"offset":1800,"type":"Tray 100 x 50"}"#,
        )
        .unwrap();
    let tray = &setup[1]["ids"][0];
    s.execute("wire", &json!({"in_carrier":tray,"system":"sps","type":SPS_CABLE})).unwrap();
    let article = "TEST-PR-170X150-EI60-2026";
    let insert = "Гильза прямоугольная для прохода кабельного лотка";
    let seal = "Состав для заделки кабельной проходки";
    s.execute("passage_catalogue",&json!({"products":[{"article":article,"insert":insert,"seal":seal,"source":"Учебная карта 01","host":"wall","shape":"rect","width":170,"height":150,"clear_width":150,"clear_height":100,"max_fill":40,"ei":60,"systems":["СПС"],"min_depth":100,"max_depth":300}]})).unwrap();
    let passage =
        s.execute("passage", &json!({"action":"request","auto":true,"rating":"EI 60","host":setup[0]["ids"][0],"route":tray})).unwrap();
    s.execute("passage", &json!({"action":"approve","mark":passage["mark"],"reference":"АР-17"})).unwrap();
    let report = s.execute("electrical_specification", &json!({})).unwrap();
    let revision = s.revision();
    let row = &report["work"][0];
    assert_eq!(row["article"], article);
    let pos = row["position"].as_u64().unwrap() as usize;
    let opening = report["items"][pos - 1]["elements"][0].as_u64().unwrap();
    h.set_size(vec2(903., 900.));
    h.run();
    h.ctx.style_mut_of(egui::Theme::Dark, |s| {
        for font in s.text_styles.values_mut() {
            font.size *= 1.5;
        }
    });
    h.run();
    press(h, "Листы");
    press(h, "Спецификация и ВОР");
    press(h, "ВОР");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("large.png")).unwrap();
    }
    let button = format!("№{pos} · План");
    for text in [&button, insert, article, "Согласовано"] {
        let rect = h.query_all_by_label(text).next().unwrap().rect();
        assert!(rect.left() > 0. && rect.right() < 903. && rect.bottom() < 500., "{text} {rect:?}");
    }
    let status = h.query_all_by_label("Согласовано").next().unwrap().rect();
    let code = h.query_all_by_label(article).next().unwrap().rect();
    let material = h.get_by_label(insert).rect();
    assert!(status.height() < 32. && code.height() < 32., "{status:?} {code:?}");
    assert!(material.bottom() <= code.top() && material.right() < status.left());
    press(h, &button);
    assert_eq!(h.state().selection, [opening]);
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowLeft);
    h.run();
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("large-return.png")).unwrap();
    }
    assert!(h.get_by_label(&format!("▶ {pos} · План")).is_focused());
    h.set_size(vec2(680., 800.));
    h.run();
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("narrow.png")).unwrap();
    }
    let next = report["work"][1]["position"].as_u64().unwrap();
    let other = format!("№{next} · План");
    let other_rect = h.get_by_label(&other).rect();
    let status = h.query_all_by_label("Согласовано").next().unwrap().rect();
    let code = h.query_all_by_label(article).next().unwrap().rect();
    let material = h.get_by_label(insert).rect();
    let report_layer = h.ctx.layer_id_at(h.get_by_label("ВОР").rect().center()).unwrap();
    for rect in [status, code, material, other_rect, h.get_by_label("К строке").rect()] {
        assert_eq!(h.ctx.layer_id_at(rect.right_center() - vec2(1., 0.)), Some(report_layer), "{rect:?}");
    }
    assert!(status.right() < 680. && status.height() < 32., "{status:?}");
    assert!(material.right() < status.left() && material.bottom() <= code.top());
    assert!(code.right() < status.left() && code.bottom() <= other_rect.top());
    assert!(other_rect.left() > 0. && other_rect.bottom() < 470., "{other_rect:?}");
    press(h, &other);
    assert_eq!(h.state().selection, [opening]);
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowLeft);
    h.run();
    assert!(h.get_by_label(&format!("▶ {next} · План")).is_focused());
    h.get_by_label(&format!("№{next} · ПР-01 · Заделка проходки"));
    assert_eq!(h.state_mut().session.revision(), revision);
    assert_eq!(h.state_mut().session.execute("electrical_specification", &json!({})).unwrap(), report);
}
#[test]
fn focus_ios5_dark_work_read() {
    let mut h = app("");
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_work_read(&mut h, None);
}
#[test]
#[ignore]
fn focus_ios5_dark_work_read_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_work_read(&mut stage4::focus_render_plan(""), Some(&out));
}

fn check_spec_read(h: &mut Harness<BimApp>, out: Option<&std::path::Path>) {
    load_cables(h, out);
    let s = &mut h.state_mut().session;
    for (i, name) in [SOT_CABLE, SECOND_CABLE, SOT_CABLE].into_iter().enumerate() {
        let y = 300 * i;
        s.execute("wire", &json!({"points":[[0,y],[6000,y]],"system":"sot","type":name})).unwrap();
    }
    let report = s.execute("electrical_specification", &json!({})).unwrap();
    let revision = s.revision();
    let item = report["items"].as_array().unwrap().iter().find(|i| i["name"] == SOT_CABLE).unwrap();
    let pos = item["position"].as_u64().unwrap() as usize;
    let row = &report["rows"][pos - 1];
    let name = row[1].as_str().unwrap();
    let article = "LC1-C5E04-328-T-P-R";
    assert_eq!(row[3], article);
    h.set_size(vec2(903., 900.));
    h.run();
    h.ctx.style_mut_of(egui::Theme::Dark, |s| {
        for font in s.text_styles.values_mut() {
            font.size *= 1.5;
        }
    });
    h.run();
    press(h, "Листы");
    press(h, "Спецификация и ВОР");
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    h.run();
    h.event(Event::Text("328-t-p-r".into()));
    h.run();
    h.get_by_label("Найдено позиций · 1 из 2");
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("large.png")).unwrap();
    }
    h.set_size(vec2(680., 800.));
    h.run();
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("narrow.png")).unwrap();
    }
    key(h, Key::Enter);
    let mut ids = h.state().selection.clone();
    ids.sort_unstable();
    let mut expected: Vec<_> = item["elements"].as_array().unwrap().iter().map(|id| id.as_u64().unwrap()).collect();
    expected.sort_unstable();
    assert_eq!(ids, expected);
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowLeft);
    h.run();
    if let Some(dir) = out {
        h.render().unwrap().save(dir.join("returned-spec.png")).unwrap();
    }
    let input = h.get_by_role_and_label(Role::TextInput, "Поиск в СО");
    assert_eq!(input.value().as_deref(), Some("328-t-p-r"));
    assert!(input.is_focused());
    let layer = h.ctx.layer_id_at(input.rect().center()).unwrap();
    assert!(h.get_by_label(article).rect().height() < 32.);
    assert!(h.get_by_label(name).rect().height() < 80.);
    for label in ["На плане · 2", name, article, "12 м", "ITK", "Марка и изготовитель"] {
        let rect = h.query_all_by_label(label).next().unwrap_or_else(|| panic!("{label}")).rect();
        assert!(rect.left() > 0. && rect.right() < 680. && rect.top() > input.rect().bottom() && rect.bottom() < 472., "{label} {rect:?}");
        assert_eq!(h.ctx.layer_id_at(rect.right_center() - vec2(1., 0.)), Some(layer), "{label}");
    }
    h.get_by_label(&format!("▶ {pos}"));
    key(h, Key::Escape);
    h.get_by_label("LC1-C5E04-128-T-P-R");
    assert_eq!(h.state_mut().session.revision(), revision);
    assert_eq!(h.state_mut().session.execute("electrical_specification", &json!({})).unwrap(), report);
}
#[test]
fn focus_ios5_dark_spec_read() {
    let mut h = app("");
    h.state_mut().use_desktop_settings(None);
    h.state_mut().lang = crate::lang::Lang::Russian;
    check_spec_read(&mut h, None);
}
#[test]
#[ignore]
fn focus_ios5_dark_spec_read_visual() {
    let out = std::path::PathBuf::from(std::env::var_os("BIMCRAFT_TEST_OUTPUT").unwrap());
    check_spec_read(&mut stage4::focus_render_plan(""), Some(&out));
}
