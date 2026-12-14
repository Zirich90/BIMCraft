//! Interactive rack elevation. A jack address is local to the selected cabinet.
use super::{BimApp, Component, Draft, Id, Ui, poe, rack, sks, title, vec2};
use crate::lang::t;
use bimcraft_core::low_voltage::sks_reports::port_mark;
use bimcraft_i18n::msg;
use egui::{Align2, Color32 as C, FontId, Rect, Sense, StrokeKind, pos2};
use rack::power::poe::Issue;
use serde_json::json;
use sks::{Endpoint, PortSide};
use std::collections::BTreeMap;

const BLUE: C = C::from_rgb(74, 202, 255);
const REAR: C = C::from_rgb(245, 187, 90);
const FREE: C = C::from_rgb(157, 177, 192);
const DARK: C = C::from_rgb(12, 18, 24);
const ALERT: C = C::from_rgb(255, 119, 123);
const TRACE: C = C::from_rgb(171, 255, 138);

fn socket(p: &egui::Painter, cell: Rect, port: usize, color: C, busy: bool) {
    let center = cell.center() + vec2(0., 5.);
    let width = (cell.width() - 3.).min(23.);
    let h = (cell.height() - 14.).min(18.);
    let body = Rect::from_center_size(center, vec2(width, h));
    p.text(body.center_top() - vec2(0., 1.), Align2::CENTER_BOTTOM, port.to_string(), FontId::monospace(10.5), color);
    p.rect_filled(body, 2., if busy { color } else { DARK });
    p.rect_stroke(body, 2., (1., color), StrokeKind::Inside);
    if width >= 12. && h >= 9. {
        for i in 0..8 {
            let a = body.center_top() + vec2((i as f32 - 3.5) * width / 12., 2.);
            p.line_segment([a, a + vec2(0., 3.)], (1., if busy { DARK } else { REAR }));
        }
        p.rect_filled(
            Rect::from_center_size(body.center_bottom() - vec2(0., 2.), vec2(width * 0.42, 4.)),
            0.,
            if busy { DARK } else { color },
        );
    }
}
impl BimApp {
    pub(super) fn show_front(
        &mut self,
        ui: &mut Ui,
        state: &mut Draft,
        units: u16,
        placed: &[(Id, &Component, u16, u16, u16)],
    ) -> Option<Id> {
        let ru = crate::lang::get() == crate::lang::Lang::Russian;
        let m = self.session.model.clone();
        let links = sks::links(&m);
        let power = rack::power::poe::report(&m, &links, placed.iter().map(|v| v.0));
        let mut attached = BTreeMap::new();
        for link in &links {
            let [a, b] = link.ends;
            attached.insert(a, (link.id, b));
            attached.insert(b, (link.id, a));
        }
        let mut selected = state.jack.and_then(|(guid, port)| {
            let device = m.elements.id(guid)?;
            let face = rack::front::panel(&m, device)?;
            (placed.iter().any(|v| v.0 == device) && port <= face.ports).then_some(Endpoint { device, port, side: face.side })
        });
        let mut blocked = state.blocked_jack.filter(|b| attached.contains_key(b));
        let mut reveal_jack = None;
        ui.horizontal(|ui| {
            if let Some(a) = selected {
                ui.strong(format!("№{} / {}", a.device, a.port));
                if let Some(&(id, b)) = attached.get(&a) {
                    ui.label(format!(" ↔ №{} / {}", b.device, b.port));
                    let patch =
                        a.side != b.side && matches!(b.side, PortSide::Front | PortSide::Switch) && placed.iter().any(|v| v.0 == b.device);
                    let direct = a.side == PortSide::Switch
                        && power.switches.get(&a.device).is_some_and(|s| s.ports.contains_key(&a.port))
                        && b.side == PortSide::Outlet;
                    let label = match (ru, patch) {
                        (true, true) => "Снять патч-корд",
                        (false, true) => "Unpatch",
                        (true, false) => "Отключить камеру",
                        (false, false) => "Disconnect camera",
                    };
                    if (patch || direct) && ui.button(label).clicked() {
                        self.run("delete", json!({"ids":[id]}));
                        selected = None;
                    }
                } else if let Some(b) = blocked {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("{} · {}", port_mark(&m, b), t(msg!("Occupied"))));
                } else {
                    ui.label(match (ru, a.side == PortSide::Front) {
                        (true, true) => "Выберите свободный порт коммутатора",
                        (true, false) => "Выберите порт патч-панели",
                        (false, true) => "Select a free switch port",
                        _ => "Select a free patch-panel port",
                    });
                }
                if ui.button(t(msg!("Trace Structured Cabling"))).clicked() {
                    self.open_sks_trace(a);
                    reveal_jack = Some(a);
                }
                if ui.button(if ru { "Отмена" } else { "Cancel" }).clicked() {
                    selected = None;
                }
            } else {
                ui.colored_label(FREE, if ru { "Свободен" } else { "Free" });
                ui.colored_label(REAR, if ru { "Линия сзади" } else { "Rear wired" });
                ui.colored_label(BLUE, if ru { "Подключён" } else { "Connected" });
                if !power.switches.is_empty() {
                    ui.colored_label(ALERT, if ru { "Перегрузка / PoE выкл." } else { "Overload / PoE off" });
                }
                ui.label(if ru { "Соедините два порта щелчками" } else { "Click two ports to patch" });
            }
            ui.checkbox(&mut state.hide, if ru { "Скрыть шнуры" } else { "Hide cords" });
        });
        if let Some(a) = selected
            && let Some(switch) = power.switches.get(&a.device)
        {
            ui.label(poe::switch_label(switch, ru));
            if let Some(port) = switch.ports.get(&a.port) {
                ui.label(format!("RJ45 {:02} · {}", a.port, poe::port_label(port, ru)));
            }
        }
        let mut traced_ports = Vec::new();
        let mut traced_cords = Vec::new();
        if let Some(trace) = self.sks_trace_path() {
            traced_ports.push(trace.start);
            traced_ports.extend(trace.steps.iter().flat_map(sks::TraceStep::ends));
            traced_cords.extend(links.iter().filter(|l| trace.has_line(l.id)).map(|l| l.id));
        }
        if traced_ports.iter().any(|end| placed.iter().any(|v| v.0 == end.device)) {
            ui.colored_label(TRACE, t(msg!("Traced ports and cords")));
        }
        let mut pick = None;
        // Even dense custom layouts need separate, readable hit targets.
        let faces = placed.iter().filter_map(|v| rack::front::panel(&m, v.0).map(|f| (v.0, f))).collect::<BTreeMap<_, _>>();
        let mut unit = 74_f32;
        let mut width = ui.available_width();
        for f in faces.values() {
            unit = unit.max(32. * f.layout.rows as f32 + 4.);
            width =
                width.max(144. + 18. * f.columns() as f32 * (1. + 0.38 / f.layout.group as f32) / (f.layout.right - f.layout.left) as f32);
        }
        egui::ScrollArea::both().auto_shrink([false, true]).max_height(410.).show(ui, |ui| {
            let (rect, response) = ui.allocate_exact_size(vec2(width, unit * f32::from(units)), Sense::click());
            if std::mem::take(&mut state.reveal) {
                let high = state.slot.saturating_add(state.span).saturating_sub(1);
                let y = rect.top() + unit * f32::from(units.saturating_sub(high));
                ui.scroll_to_rect(
                    Rect::from_min_size(pos2(rect.left(), y), vec2(width, unit * f32::from(state.span))),
                    Some(egui::Align::Center),
                );
            }
            let p = ui.painter_at(rect);
            let pointer = response.hover_pos();
            let mut points = BTreeMap::new();
            let mut hovered = None;
            let mut hint = String::new();
            let mut body = None;
            let mut vacant = None;
            p.rect_filled(rect, 2., DARK);
            for slot in (1..=units).rev() {
                let top = rect.top() + unit * f32::from(units - slot);
                p.text(
                    pos2(rect.left() + 20., top + unit / 2.),
                    Align2::CENTER_CENTER,
                    format!("U{slot:02}"),
                    FontId::monospace(12.),
                    FREE,
                );
                let item = placed.iter().find(|v| slot >= v.3 && slot < v.3 + v.4);
                if item.is_some_and(|v| slot != v.3 + v.4 - 1) {
                    continue;
                }
                let span = item.map_or(1, |v| v.4);
                let r = Rect::from_min_max(pos2(rect.left() + 42., top + 1.), pos2(rect.right() - 4., top + unit * f32::from(span) - 1.));
                let over = pointer.is_some_and(|pt| r.contains(pt));
                let active = (state.product.is_some() || state.device.is_some())
                    && slot >= state.slot
                    && slot < state.slot.saturating_add(state.span);
                if over {
                    body = item.map(|v| v.0);
                    vacant = Some(slot);
                }
                let border = if active {
                    BLUE
                } else if over {
                    FREE
                } else {
                    C::from_gray(60)
                };
                p.rect_stroke(r, 3., (1., border), StrokeKind::Inside);
                let Some(&(id, c, ..)) = item else {
                    if over || active {
                        p.text(r.center(), Align2::CENTER_CENTER, "+", FontId::proportional(20.), border);
                    }
                    continue;
                };
                p.rect_filled(r.shrink(1.), 3., C::from_rgb(47, 57, 67));
                for x in [r.left() + 10., r.right() - 10.] {
                    for y in [r.top() + 12., r.bottom() - 12.] {
                        p.circle_filled(pos2(x, y), 4., DARK);
                        p.line_segment([pos2(x - 2., y), pos2(x + 2., y)], (1., FREE));
                    }
                }
                let supply = power.switches.get(&id);
                if over {
                    hint = title(id, c);
                    if let Some(switch) = supply {
                        hint.push('\n');
                        hint.push_str(&poe::switch_label(switch, ru));
                    }
                }
                if supply.is_some_and(|s| s.overload) {
                    p.rect_stroke(r.shrink(1.), 3., (2., ALERT), StrokeKind::Inside);
                }
                if rack::organizer::is_guide(&c.family) {
                    let band = r.shrink2(vec2(24., 12.));
                    p.rect_filled(band, 3., DARK);
                    for i in 0..12 {
                        let x = band.left() + band.width() * (i as f32 + 0.5) / 12.;
                        let clip = Rect::from_center_size(pos2(x, band.center().y), vec2(18., band.height() + 6.));
                        p.rect_filled(clip, 3., C::from_rgb(68, 83, 95));
                        p.rect_stroke(clip, 3., (1., FREE), StrokeKind::Inside);
                    }
                    p.text(
                        r.left_top() + vec2(24., 6.),
                        Align2::LEFT_CENTER,
                        if ru { "КАБЕЛЬНЫЙ ОРГАНИЗАТОР" } else { "CABLE ORGANIZER" },
                        FontId::monospace(10.),
                        FREE,
                    );
                    continue;
                }
                let face = faces.get(&id).copied();
                let label = if face.is_some() { format!("№{id}") } else { title(id, c) };
                let origin = pos2(r.left() + 24., r.center().y);
                p.text(origin, Align2::LEFT_CENTER, label, FontId::monospace(12.), C::WHITE);
                let Some(face) = face else { continue };
                let name = match (ru, face.side == PortSide::Front) {
                    (true, true) => "ПАНЕЛЬ",
                    (true, false) => "КОММУТАТОР",
                    (false, true) => "PATCH",
                    _ => "SWITCH",
                };
                p.text(origin - vec2(0., 17.), Align2::LEFT_CENTER, name, FontId::monospace(11.), FREE);
                if let Some(mark) = c.params.get("Mark").and_then(|v| v.as_str()) {
                    p.text(
                        origin + vec2(0., 17.),
                        Align2::LEFT_CENTER,
                        mark.chars().take(10).collect::<String>(),
                        FontId::monospace(11.),
                        FREE,
                    );
                }
                let field = Rect::from_min_max(r.min + vec2(84., 1.), r.max - vec2(14., 1.));
                let pitch = (face.layout.right - face.layout.left) as f32 * field.width() / face.columns() as f32;
                for port in 1..=face.ports {
                    let Some([x, y]) = face.jack(port) else { continue };
                    let center = field.lerp_inside(vec2(x as f32, y as f32));
                    let cell = Rect::from_center_size(
                        center,
                        vec2((pitch / (1. + 0.38 / face.layout.group as f32)).min(38.), field.height() / face.layout.rows as f32),
                    );
                    let a = Endpoint { device: id, port, side: face.side };
                    points.insert(a, center + vec2(0., 5.));
                    if reveal_jack == Some(a) {
                        ui.scroll_to_rect(cell, Some(egui::Align::Center));
                    }
                    if !ui.is_rect_visible(cell) {
                        continue;
                    }
                    let busy = attached.get(&a);
                    let port_load = supply.and_then(|s| s.ports.get(&port));
                    let rear = attached.contains_key(&Endpoint { side: PortSide::Rear, ..a });
                    let hot = pointer.is_some_and(|pt| cell.contains(pt));
                    if hot {
                        hovered = Some(a);
                        hint = format!("{}  /  RJ45  {}", title(id, c), port_mark(&m, a));
                        if let Some((_, b)) = busy {
                            hint += &format!("  ↔  {}", port_mark(&m, *b));
                        }
                        if rear {
                            hint += if ru { "  ·  линия сзади" } else { "  ·  rear wired" };
                        }
                        if let Some(p) = port_load {
                            hint.push('\n');
                            hint.push_str(&poe::port_label(p, ru));
                            if let Some(switch) = supply {
                                hint.push('\n');
                                hint.push_str(&poe::switch_label(switch, ru));
                            }
                        }
                    }
                    let color = if port_load.is_some_and(|p| {
                        matches!(p.issue, Some(Issue::PortDisabled | Issue::PortOverload)) || supply.is_some_and(|s| s.overload)
                    }) {
                        ALERT
                    } else if hot || selected == Some(a) {
                        C::WHITE
                    } else if busy.is_some() {
                        BLUE
                    } else if rear {
                        REAR
                    } else {
                        FREE
                    };
                    socket(&p, cell, port, color, busy.is_some());
                    let traced = traced_ports.contains(&a)
                        || (a.side == PortSide::Front && traced_ports.contains(&Endpoint { side: PortSide::Rear, ..a }));
                    if traced || selected == Some(a) || hot {
                        p.rect_stroke(cell.shrink(0.5), 2., if traced { (2., TRACE) } else { (1., color) }, StrokeKind::Inside);
                    }
                }
            }
            if !state.hide || !traced_cords.is_empty() {
                let traced = |id| traced_cords.contains(&id);
                let mut visible = links
                    .iter()
                    .filter(|l| {
                        (traced(l.id) || (!state.hide && l.ends[0].side != l.ends[1].side)) && l.ends.iter().all(|e| points.contains_key(e))
                    })
                    .collect::<Vec<_>>();
                let lanes = rack::organizer::lanes(&m, visible.iter().copied());
                let highlighted = |link: &sks::Link| [hovered, selected].into_iter().flatten().any(|v| link.ends.contains(&v));
                visible.sort_by_key(|l| (traced(l.id), highlighted(l)));
                for link in visible {
                    let [a, b] = link.ends;
                    let (Some(&start), Some(&end)) = (points.get(&a), points.get(&b)) else { continue };
                    let hot = highlighted(link);
                    let traced = traced(link.id);
                    let path = if let Some(&slot) = lanes.get(&link.id) {
                        let y = rect.top() + (f32::from(units) - slot + 0.5) * unit;
                        let shift = |pt: egui::Pos2, e: sks::Endpoint| {
                            let rows = faces[&e.device].layout.rows;
                            let row = faces[&e.device].jack(e.port).map_or(0.5, |p| p[1]) as f32;
                            let x = if rows > 1 && (pt.y - y) * (row - 0.5) > 0. { pt.x + 8. } else { pt.x };
                            pos2(x, pt.y + (y - pt.y).signum() * 9.)
                        };
                        let s = shift(start, a);
                        let t = shift(end, b);
                        vec![start, s, pos2(s.x, y), pos2(t.x, y), t, end]
                    } else {
                        (0..=32)
                            .map(|i| {
                                let t = i as f32 / 32.;
                                pos2(start.x + (end.x - start.x) * t * t * (3. - 2. * t), start.y + (end.y - start.y) * t)
                            })
                            .collect::<Vec<_>>()
                    };
                    p.add(egui::Shape::line(path.clone(), (4.5, DARK)));
                    p.add(egui::Shape::line(path, if traced { (3.5, TRACE) } else { (2.5, if hot { C::WHITE } else { BLUE }) }));
                }
            }
            if response.clicked() {
                blocked = None;
                if let Some(b) = hovered {
                    if let Some(a) = selected
                        && a.side != b.side
                        && !attached.contains_key(&a)
                    {
                        if attached.contains_key(&b) {
                            blocked = Some(b);
                        } else if self
                            .run(
                                "sks_connect",
                                json!({"from":{"device":a.device,"port":a.port},"to":{"device":b.device,"port":b.port},"route":true}),
                            )
                            .is_some()
                        {
                            selected = None;
                        }
                    } else {
                        selected = (selected != Some(b)).then_some(b);
                    }
                } else {
                    selected = None;
                    pick = body;
                    if body.is_none()
                        && let Some(slot) = vacant
                    {
                        state.slot = slot;
                        state.row = 1;
                    }
                }
            }
            if !hint.is_empty() {
                response.on_hover_text(hint);
            }
        });
        state.jack = selected.map(|a| (m.guid(a.device), a.port));
        state.blocked_jack = blocked.filter(|_| selected.is_some());
        pick
    }
}
