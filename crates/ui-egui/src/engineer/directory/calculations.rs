//! Keep an open calculation tied to its object even when the user moves a device or undoes an edit.
use super::{BimApp, Element, Guid, Id, Model, Ui, t};
use crate::engineer::PanelFocus;
use crate::engineer::report_display;
use bimcraft_core::low_voltage::{
    load::{self, LineReport, Topology},
    marking,
    rack::{self, Layout},
};
use bimcraft_i18n::msg;
use egui::{Context, TextEdit};

pub(crate) struct Calculations {
    pub(super) deferred_systems: bool,
    project: u64,
    revision: Guid,
    target: Guid,
    choices: Vec<Guid>,
    report: Option<LineReport>,
}

fn choices(m: &Model, preferred: &[Id]) -> Vec<Guid> {
    let mut targets = Vec::new();
    for route in marking::routes(m, preferred) {
        if let Some(id) = route.line {
            targets.push(m.guid(id));
        } else if let Some(Element::Component(c)) = m.elements.get(route.source)
            && let Some(Layout::Member { cabinet, .. }) = c.rack
            && !targets.contains(&cabinet)
        {
            targets.push(cabinet);
        }
    }
    for (_, g, e) in m.elements.with_guids() {
        if let Element::Component(c) = e
            && rack::grid(m, c).is_some_and(|grid| grid.kind == rack::Kind::Rack)
            && !targets.contains(&g)
        {
            targets.push(g);
        }
    }
    if let [id] = preferred
        && let Some(Element::Component(c)) = m.elements.get(*id)
    {
        let g = match c.rack {
            Some(Layout::Member { cabinet, .. }) => cabinet,
            _ => m.guid(*id),
        };
        if let Some(i) = targets.iter().position(|&v| v == g) {
            targets.swap(0, i);
        }
    }
    targets
}

fn title(m: &Model, g: Guid) -> String {
    let Some(id) = m.elements.id(g) else { return t(msg!("Disconnected")).into() };
    if let Some(Element::ElectricalLine(line)) = m.elements.get(g)
        && let Some(source) = m.elements.id(line.source)
    {
        format!("{} #{id}  ·  {} #{source}  {}", t(msg!("Line")), t(msg!("Source")), line.mark_prefix)
    } else {
        format!("{} #{id}", t(msg!("Rack")))
    }
}

impl BimApp {
    pub(super) fn open_calculations(&mut self, preferred: &[Id]) {
        self.choose_calculation(preferred, None);
    }

    pub(in crate::engineer) fn open_issue_calculation(&mut self, line: Id) {
        self.choose_calculation(&[line], Some(line));
    }

    fn choose_calculation(&mut self, preferred: &[Id], exact: Option<Id>) {
        let revision = self.session.revision();
        let m = &self.session.model;
        let choices = choices(m, preferred);
        let target =
            if let Some(id) = exact { choices.iter().copied().find(|&g| m.elements.id(g) == Some(id)) } else { choices.first().copied() };
        let Some(target) = target else {
            self.status = crate::Status { text: t(msg!("No electrical lines or racks.")).into(), error: true };
            return;
        };
        self.calculations = Some(Calculations {
            deferred_systems: false,
            project: m.uid,
            revision,
            target,
            choices,
            report: m.elements.id(target).and_then(|id| load::line_report(m, id)),
        });
    }

    pub(super) fn active_calculations(&mut self) -> bool {
        if self.calculations.as_ref().is_some_and(|state| state.project != self.session.model.uid) {
            self.calculations = None;
        }
        self.calculations.is_some()
    }

    pub(super) fn calculation_panel(&mut self, ui: &mut Ui) {
        let Some(mut state) = self.calculations.take() else { return };
        let revision = self.session.revision();
        let m = self.session.model.clone();
        if revision != state.revision {
            state.choices = choices(&m, &[]);
            state.revision = revision;
            state.report = m.elements.id(state.target).and_then(|id| load::line_report(&m, id));
        }
        let previous = state.target;
        egui::ComboBox::from_id_salt("target").width(ui.available_width()).selected_text(title(&m, state.target)).show_ui(ui, |ui| {
            for &g in &state.choices {
                ui.selectable_value(&mut state.target, g, title(&m, g));
            }
        });
        let target = state.target;
        if target != previous {
            state.report = m.elements.id(target).and_then(|id| load::line_report(&m, id));
        }
        if !state.choices.contains(&target) {
            ui.colored_label(ui.visuals().warn_fg_color, t(msg!("Connection lost. Select a line or undo the edit.")));
        } else if let Some(r) = &state.report {
            let mut locate = None;
            ui.push_id((m.uid, target), |ui| show_line(ui, &m, target, r, self.report_places, self.focus_document, &mut locate));
            if let Some(id) = locate {
                let ctx = ui.ctx();
                self.go_to_issue(ctx, m.guid(id), None, None);
                if crate::style::dark_focus()
                    && crate::lang::get() == crate::lang::Lang::Russian
                    && ctx.content_rect().width() < 780.
                    && ctx.content_rect().height() >= 700.
                    && let Some(level) = self.plan_level()
                    && let Some(Element::Component(device)) = m.elements.get(id)
                    && let Some(view) = self.canvas.view(level)
                {
                    // The systems browser would cover both the selected input and the report.
                    state.deferred_systems = true;
                    self.focus_layout.navigator = None;
                    let mut area = self.view_rect;
                    area.max.x -= self.focus_inspector_inset(ctx);
                    let (review, _) = self.focus_layout.review_rect(ctx.content_rect(), false);
                    area.max.y = area.bottom().min(review.top());
                    let at = m.component_room_point(device);
                    self.canvas.hold(level, bimcraft_core::geom::P2(at[0], at[1]), area.center() - self.view_rect.min, view.scale);
                }
            }
        } else if matches!(m.elements.get(target), Some(Element::Component(_))) {
            self.live_rack_loads(ui, target);
        }
        self.calculations = Some(state);
    }
}

fn number(x: Option<f64>) -> String {
    report_display::number(x, 6)
}

pub(super) fn inputs_version(ctx: &Context) -> u64 {
    ctx.data(|d| d.get_temp(egui::Id::new("calculation-inputs-version")).unwrap_or_default())
}

pub(super) fn parsed_fields<const N: usize>(ctx: &Context, key: egui::Id) -> [Option<f64>; N] {
    ctx.data(|d| d.get_temp::<[String; N]>(key)).map_or([None; N], |values| {
        values.each_ref().map(|s| s.trim().replace(',', ".").parse::<f64>().ok().filter(|v| (0.0..=1e9).contains(v)))
    })
}

fn fields<const N: usize>(ui: &mut Ui, key: egui::Id, labels: [&str; N]) -> [Option<f64>; N] {
    let mut values = ui.data(|d| d.get_temp::<[String; N]>(key)).unwrap_or_else(|| std::array::from_fn(|_| String::new()));
    let before = values.clone();
    ui.horizontal_wrapped(|ui| {
        for (value, label) in values.iter_mut().zip(labels) {
            ui.vertical(|ui| {
                ui.label(label);
                ui.add(TextEdit::singleline(value).desired_width(100.).char_limit(18).hint_text("—"));
            });
        }
    });
    if values != before {
        let version = inputs_version(ui.ctx()).wrapping_add(1);
        ui.data_mut(|d| {
            d.insert_temp(key, values);
            d.insert_temp(egui::Id::new("calculation-inputs-version"), version);
        });
    }
    parsed_fields(ui.ctx(), key)
}

fn show_line(ui: &mut Ui, m: &Model, line: Guid, r: &LineReport, places: usize, document: u64, locate: &mut Option<Id>) {
    let warn = ui.visuals().warn_fg_color;
    let error = ui.visuals().error_fg_color;
    let ma = t(msg!("mA"));
    line_totals(ui, r);
    ui.weak(t(msg!("Currents from input ports. Lengths from routed cables.")));
    ui.weak(t(msg!("Device · input · installed length · standby / fire")));
    for p in &r.points {
        let port = p.port.map_or_else(|| "—".into(), |id| format!("#{id}"));
        let text = format!(
            "#{}  ·  {}  ·  {} {}  ·  {} / {} {ma}",
            p.device,
            port,
            report_display::number(p.length_m, places),
            t(msg!("m")),
            number(p.ma[0]),
            number(p.ma[1])
        );
        ui.horizontal_wrapped(|ui| {
            let locate_button = ui.button(t(msg!("Go to object")));
            BimApp::panel_target(&locate_button, PanelFocus::Line);
            if locate_button.clicked() {
                *locate = Some(p.device);
            }
            if p.ma.contains(&None) {
                ui.colored_label(warn, format!("{text}  ·  {}", t(msg!("Missing input current"))));
            } else {
                ui.label(text);
            }
        });
    }
    ui.separator();
    ui.strong(t(msg!("Voltage drop")));
    match r.topology {
        Topology::Radial => {
            let values = fields(
                ui,
                egui::Id::new(("dc", document, line)),
                [t(msg!("Supply, V")), t(msg!("Conductor, Ω/km")), t(msg!("Minimum, V"))],
            );
            if let [Some(v), Some(ohm), Some(min)] = values
                && v > 0.
                && v <= 100000.
                && ohm > 0.
            {
                for (i, label) in [t(msg!("Standby")), t(msg!("Fire"))].into_iter().enumerate() {
                    let result = r.voltage(i, v, ohm, min).ok();
                    let last = result.as_ref().and_then(|v| v["segments"].as_array()).and_then(|a| a.last());
                    let Some(point) = last else {
                        ui.colored_label(warn, format!("{label} · —"));
                        continue;
                    };
                    let unit = t(msg!("V"));
                    let text = format!(
                        "{label}  ·  ΔU {} {unit}  ·  U {} {unit}",
                        number(point["drop_v"].as_f64()),
                        number(point["voltage_v"].as_f64())
                    );
                    if point["below_minimum"] == true {
                        ui.colored_label(error, format!("{text}  ·  {}", t(msg!("Below minimum"))));
                    } else {
                        ui.label(text);
                    }
                }
            } else {
                ui.weak(t(msg!("Enter supply voltage, conductor resistance and minimum voltage.")));
            }
        }
        Topology::Ring => {
            ui.colored_label(warn, t(msg!("Ring line. Radial voltage drop does not apply.")));
        }
        Topology::Branched => {
            ui.colored_label(warn, t(msg!("Branches or isolators require a separate voltage calculation.")));
        }
        Topology::Unverified => {
            ui.colored_label(warn, t(msg!("No verified cable route between consecutive devices.")));
        }
    }
    ui.separator();
    ui.strong(format!(
        "{} #{}  ·  {}  ·  {} / {} {ma}",
        t(msg!("Source")),
        r.source,
        t(msg!("All lines")),
        number(r.source_ma[0]),
        number(r.source_ma[1])
    ));
    ui.weak(format!(
        "{}  ·  {}",
        r.source_lines.iter().map(|id| format!("#{id}")).collect::<Vec<_>>().join(", "),
        t(msg!("Battery currents only · 24 h standby + 1 h fire"))
    ));
    let values = fields(
        ui,
        egui::Id::new(("battery", document, m.guid(r.source))),
        [t(msg!("Source draw, A")), t(msg!("End capacity, %")), t(msg!("Load factor")), t(msg!("Installed, Ah"))],
    );
    if let [Some(a), Some(end), Some(k), Some(ah)] = values
        && let Ok(b) = r.battery(a, end, k, ah)
        && let Some(required) = b["required_ah"].as_f64()
    {
        let text = format!(
            "{} {} {}  ·  {} {} {}",
            t(msg!("Required")),
            number(Some(required)),
            t(msg!("Ah")),
            t(msg!("Fire runtime")),
            number(b["fire_runtime_h"].as_f64()),
            t(msg!("h"))
        );
        if b["status"] == "insufficient_capacity" {
            ui.colored_label(error, format!("{text} · {}", t(msg!("Insufficient capacity"))));
        } else {
            ui.strong(text);
        }
    } else {
        ui.weak(t(msg!("Check both currents on every line and the battery inputs.")));
    }
    ui.weak(t(msg!("Calculation inputs stay in this session only.")));
}

pub(super) fn line_totals(ui: &mut Ui, r: &LineReport) {
    let ma = t(msg!("mA"));
    let error = ui.visuals().error_fg_color;
    let modes = [t(msg!("Standby")), t(msg!("Fire"))];
    ui.horizontal_wrapped(|ui| {
        for (label, key) in modes.into_iter().zip(["standby", "fire"]) {
            let mode = &r.modes[key];
            ui.strong(format!("{label} · {} {ma}", number(mode["total_ma"].as_f64())));
            if mode["over_limit"] == true {
                ui.colored_label(error, t(msg!("Overload")));
            }
        }
        let limit = format!("{} · {} {ma}", t(msg!("Port limit")), number(r.modes["limit_ma"].as_f64()));
        if crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian && ui.ctx().content_rect().width() < 780. {
            ui.add(egui::Label::new(limit).wrap_mode(egui::TextWrapMode::Extend));
        } else {
            ui.label(limit);
        }
    });
}
