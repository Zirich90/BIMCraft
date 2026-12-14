//! Measure CPU UI frames after the initial view is ready; excludes GPU presentation.
use std::time::Instant;

use bimcraft_core::engine::Session;
use bimcraft_ui_egui::{BimApp, Sheet};
use egui_kittest::Harness;
use serde_json::json;

fn run() -> Result<(), String> {
    let mut s = Session::new();
    let mut args = std::env::args().skip(1);
    let project = args.next();
    if let Some(path) = &project {
        s.execute("open", &json!({"path":path,"read_only":true}))?;
    } else {
        s.execute("highrise", &json!({}))?;
    }
    let mut app = BimApp::new(s);
    if let Some(settings) = args.next() {
        app.use_settings(settings.into());
    }
    let mut h = Harness::builder().with_size([1280.0, 800.0]).with_max_steps(32).build_ui_state(|ui, app: &mut BimApp| app.show(ui), app);
    h.run();
    let mut report = json!({"fixture":project.as_deref().unwrap_or("synthetic-highrise"), "resolution":[1280,800], "ms":{}});
    for (name, sheet) in [("plan", h.state().sheet), ("3d", Sheet::View3D)] {
        h.state_mut().sheet = sheet;
        h.run();
        for motion in ["idle", "hover", "drag"] {
            let drag = motion == "drag";
            let modifiers = if name == "3d" && drag { egui::Modifiers::SHIFT } else { egui::Modifiers::NONE };
            let origin = egui::pos2(600.0, 400.0);
            if drag {
                h.hover_at(origin);
                h.event(egui::Event::ModifiersChanged(modifiers));
                h.event(egui::Event::PointerButton { pos: origin, button: egui::PointerButton::Middle, pressed: true, modifiers });
                h.step();
            }
            let mut frames = Vec::new();
            for i in 0..51 {
                if motion != "idle" {
                    h.hover_at(egui::pos2(600.0 + i as f32 * 3.0, 400.0));
                }
                h.ctx.request_repaint();
                let start = Instant::now();
                h.step();
                if i > 0 {
                    frames.push(start.elapsed().as_secs_f64() * 1000.0);
                }
            }
            if drag {
                h.event(egui::Event::PointerButton {
                    pos: egui::pos2(750.0, 400.0),
                    button: egui::PointerButton::Middle,
                    pressed: false,
                    modifiers,
                });
                h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
                h.step();
            }
            frames.sort_by(f64::total_cmp);
            report["ms"][format!("{name}_{}_median", motion)] = json!(frames[frames.len() / 2]);
            report["ms"][format!("{name}_{}_p95", motion)] = json!(frames[(frames.len() * 95).div_ceil(100) - 1]);
            report["ms"][format!("{name}_{}_max", motion)] = json!(frames[frames.len() - 1]);
        }
    }
    println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}
