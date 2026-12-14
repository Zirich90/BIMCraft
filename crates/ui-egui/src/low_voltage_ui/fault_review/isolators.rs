//! Run the same installation commands on a detached project before committing a single undo step.
use super::*;
use crate::low_voltage_ui::{impact, metres};
use bimcraft_core::{engine::Session, family::Category, model::ElectricalLine};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Panel {
    pub open: bool,
    pub built_in: BTreeSet<Id>,
    product: Option<(String, String)>,
    verified: bool,
    preview: Option<Preview>,
    message: String,
}

struct Preview {
    commands: Vec<(&'static str, Value)>,
    points: Vec<(Id, [f64; 3])>,
    rows: Vec<String>,
    missing: bool,
}

fn summary(report: &Value) -> [usize; 3] {
    let mut result = [0; 3];
    for case in report["faults"].as_array().into_iter().flatten() {
        result[0] += usize::from(case["status"] == "fail");
        result[1] += usize::from(case["status"] == "insufficient_data");
        result[2] = result[2].max(loss(case));
    }
    result
}

fn loss(case: &Value) -> usize {
    (case["automatic_lost"].as_u64().unwrap_or_default() + case["manual_lost"].as_u64().unwrap_or_default()) as usize
}

fn short_loss(report: &Value, wire: Id) -> Option<usize> {
    report["faults"].as_array()?.iter().find(|c| c["kind"] == "short" && c["wire"] == wire).map(loss)
}

fn explain(error: &str) -> &str {
    let raw = error.strip_prefix("fire_isolator: ").unwrap_or(error);
    match raw {
        "unpin the line and cable before installing an isolator" => t(msg!("Unpin the line and cable first.")),
        "expected SPS equipment with two transit ALS ports" | "missing isolator passport" => {
            t(msg!("Choose SPS equipment with two ALS transit ports in its passport."))
        }
        "specify device currents on one transit port only" => t(msg!("Enter device currents on only one transit port.")),
        "isolator exceeds source current limit" => t(msg!("The source current limit would be exceeded.")),
        "a standalone isolator already terminates this segment" => t(msg!("An isolator is already connected here.")),
        "the main wire must belong only to the selected line" => t(msg!("The cable must belong to this line only.")),
        "select an unmounted main wire without a carrier or legacy device links" => {
            t(msg!("Use a free cable without a carrier, mount or legacy links."))
        }
        "place the isolator between the two cable connection landings"
        | "the cable connections must have resolved landings"
        | "the cable has no physical axis" => t(msg!("No free span between the two connections.")),
        _ => raw,
    }
}

impl Panel {
    pub fn reset(&mut self) {
        self.preview = None;
        self.verified = false;
        self.message.clear();
    }

    pub fn points(&self) -> impl Iterator<Item = &(Id, [f64; 3])> {
        self.preview.iter().flat_map(|v| &v.points)
    }
}

impl Window {
    pub(super) fn params(&self) -> Value {
        json!({"id":self.line,"source_isolates_ports":self.independent,"isolators":self.panel.built_in})
    }

    pub(super) fn refresh(&mut self, app: &mut BimApp) {
        self.model = Arc::downgrade(&app.session.model);
        self.report = app.session.execute("fire_line_faults", &self.params()).unwrap_or_else(|e| json!({"reason":e}));
        self.update_inks(&app.session.model);
        self.panel.reset();
    }

    fn trial(&self, app: &mut BimApp, auto: bool) -> Result<Preview, String> {
        let mut params = self.params();
        let mut wires = Vec::new();
        let mut rows = vec![];
        if auto {
            params["propose"] = json!(true);
            params["max_isolators"] = json!(4);
            let report = app.session.execute("fire_line_faults", &params)?;
            let limited = !report["pair_search"].is_null() || !report["set_search"].is_null();
            let warning = t(msg!("Search limited to single positions above 24 candidates and pairs above 16."));
            if let Some(places) = report["placements"].as_array() {
                wires.extend(places.iter().filter_map(|p| p["wire"].as_u64()));
            } else if let Some(wire) = report["placement"]["wire"].as_u64() {
                wires.push(wire);
            } else {
                return Err(match report["placement_status"].as_str() {
                    Some("already_passes") => t(msg!("All communication faults already pass.")),
                    Some("too_many_cables") => t(msg!("Search supports up to 128 segments.")),
                    _ if limited => warning,
                    _ => t(msg!("No improvement found on eligible segments.")),
                }
                .into());
            }
            rows.push(t(msg!("Best set by failures, unknown cases, peak and total detector loss.")).into());
            if limited {
                rows.push(warning.into());
            }
        } else if let Some(id) = self.wire {
            wires.push(id);
            rows.push(t(msg!("Manual position. Check both sides of the split.")).into());
        }
        let Some((family, ty)) = &self.panel.product else {
            let ids = wires.iter().map(|id| format!("#{id}")).collect::<Vec<_>>().join(", ");
            return Err(format!("{ids} · {}", t(msg!("Choose SPS equipment with two ALS transit ports in its passport."))));
        };
        app.made_in();
        let mut trial = Session::new();
        trial.model = app.session.model.clone();
        trial.phase = app.session.phase.clone();
        trial.option = app.session.option.clone();
        let mut commands = vec![];
        let mut points = vec![];
        let mut splits = vec![];
        for wire in wires {
            let request = json!({"id":self.line,"wire":wire,"family":family,"type":ty,"apply":true});
            let result = trial.execute("fire_isolator", &request)?;
            let at: [f64; 3] = serde_json::from_value(result["at"].clone()).map_err(|e| e.to_string())?;
            points.push((wire, at));
            splits.push(result["segments"][1].as_u64().ok_or_else(|| t(msg!("A cable segment is missing.")))?);
            commands.push(("fire_isolator", request));
        }
        let after = trial.execute("fire_line_faults", &self.params())?;
        if !after["reason"].is_null() {
            return Err(reason(&after["reason"]).into());
        }
        let before = summary(&self.report);
        let next = summary(&after);
        for (i, label) in [msg!("Failed cases"), msg!("Unverified cases"), msg!("Peak detector loss")].into_iter().enumerate() {
            rows.push(format!("{} · {} → {}", t(label), before[i], next[i]));
        }
        for (&(wire, at), other) in points.iter().zip(splits) {
            let lost = |r, id| short_loss(r, id).map_or_else(|| "—".into(), |n| n.to_string());
            rows.push(format!(
                "#{wire} · {} · {} → {} / {}",
                t(msg!("Detectors lost on short")),
                lost(&self.report, wire),
                lost(&after, wire),
                lost(&after, other)
            ));
            rows.push(format!("X {} · Y {} · Z {}", metres(at[0]), metres(at[1]), metres(at[2])));
        }
        let load = trial.execute("fire_line_load", &json!({"id":self.line}))?;
        let missing = load["limit_ma"].is_null() || load["fire"]["total_ma"].is_null() || load["standby"]["total_ma"].is_null();
        Ok(Preview { commands, points, rows, missing })
    }

    pub(super) fn isolators(&mut self, app: &mut BimApp, ui: &mut egui::Ui, m: &Model, line: &ElectricalLine) {
        let mut incident = BTreeMap::<_, usize>::new();
        for &g in &line.segments {
            if let Some(Element::Wire(w)) = m.elements.get(g) {
                for end in &w.connections {
                    *incident.entry(end.device).or_default() += 1;
                }
            }
        }
        let mut changed = false;
        ui.menu_button(format!("{} · {}", t(msg!("Built-in isolators for this check")), self.panel.built_in.len()), |ui| {
            ui.set_max_width(310.);
            ui.label(t(msg!("Confirm bidirectional protection only on devices with two cable connections.")));
            egui::ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                for g in line.members().skip(1) {
                    if let Some((id, Element::Component(c))) = m.elements.id(g).zip(m.elements.get(g)) {
                        let mut checked = self.panel.built_in.contains(&id);
                        if ui
                            .add_enabled(
                                incident.get(&g) == Some(&2),
                                egui::Checkbox::new(&mut checked, format!("#{id} · {} · {}", t(&c.family), c.type_name)),
                            )
                            .changed()
                        {
                            if checked {
                                self.panel.built_in.insert(id);
                            } else {
                                self.panel.built_in.remove(&id);
                            }
                            changed = true;
                        }
                    }
                }
            });
        });
        if changed {
            self.refresh(app);
        }
        if !line.isolators.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(t(msg!("Installed")));
                for id in line.isolators.iter().filter_map(|g| m.elements.id(*g)) {
                    let pin = if m.is_pinned(id) { t(msg!("Pinned")) } else { "" };
                    if ui.small_button(format!("#{id} {pin}")).clicked() {
                        app.selection = vec![id];
                    }
                }
            });
        }
        let types = m
            .families
            .iter()
            .filter(|(_, f)| f.category == Category::Equipment)
            .flat_map(|(name, f)| f.device_passports.keys().map(move |ty| (name.clone(), ty.clone())));
        if self.panel.product.is_none() {
            self.panel.product = types.clone().next();
        }
        if let Some((family, ty)) = &self.panel.product {
            let selected = format!("{family} · {ty}");
            let old = self.panel.product.clone();
            ComboBox::from_id_salt("isolator-type").selected_text(selected).show_ui(ui, |ui| {
                for (name, ty) in types {
                    let label = format!("{name} · {ty}");
                    ui.selectable_value(&mut self.panel.product, Some((name, ty)), label);
                }
            });
            if old != self.panel.product {
                self.panel.reset();
            }
        } else {
            ui.label(t(msg!("Choose SPS equipment with two ALS transit ports in its passport.")));
        }
        if let Some((family, ty)) = &self.panel.product
            && let Some(p) = m.families.get(family).and_then(|f| f.device_passports.get(ty))
        {
            let value = |n: Option<f64>| n.map_or_else(|| "—".to_owned(), |x| x.to_string());
            let info = ui.label(format!(
                "{} · {} · {} / {}",
                p.article,
                t(msg!("Load (mA)")),
                value(p.ports.iter().find_map(|p| p.standby_ma)),
                value(p.ports.iter().find_map(|p| p.fire_ma))
            ));
            info.on_hover_ui(|ui| {
                ui.label(format!("{} · {}", p.manufacturer, p.designation));
                ui.label(format!("{} / {}", t(msg!("Standby")), t(msg!("Fire"))));
                ui.label(format!("{} · {}", t(msg!("Voltage (V)")), value(p.voltage_v)));
                for port in &p.ports {
                    ui.label(format!("{} · {} · {}", port.name, t(msg!("Limit (mA)")), value(port.limit_ma)));
                }
            });
        }
        if self.case().is_none() {
            return;
        }
        let auto = ui.button(t(msg!("Find up to four isolators"))).clicked();
        let manual = ui.button(t(msg!("Preview selected segment"))).clicked();
        if auto || manual {
            self.panel.reset();
            match self.trial(app, auto) {
                Ok(preview) => self.panel.preview = Some(preview),
                Err(e) => self.panel.message = explain(&e).to_owned(),
            }
        }
        if !self.panel.message.is_empty() {
            ui.label(&self.panel.message);
        }
        if let Some(preview) = &self.panel.preview {
            impact::heading(ui);
            for row in &preview.rows {
                ui.label(row);
            }
            if preview.missing {
                ui.colored_label(ui.visuals().warn_fg_color, t(msg!("Current or source limit missing. Check ratings separately.")));
            }
            ui.checkbox(&mut self.panel.verified, t(msg!("Verified bidirectional, address-free type and ratings")));
            if ui.add_enabled(self.panel.verified, egui::Button::new(t(msg!("Install isolators")))).clicked() {
                match app.exec_batch(t(msg!("Install isolators")), &preview.commands) {
                    Ok(_) => {
                        self.wire = preview.points.first().map(|p| p.0);
                        self.short = true;
                        self.refresh(app);
                        self.panel.message = t(msg!("Installed. Faults recalculated for both segments.")).into();
                    }
                    Err(e) => self.panel.message = explain(&e).to_owned(),
                }
            }
        }
    }
}
