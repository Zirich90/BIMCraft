//! The model stores an offset. Focus edits the mounting reference above the current level.
use super::{BimApp, Tool, passport::system_label, symbols, t};
use bimcraft_core::model::Id;
use bimcraft_i18n::msg;
use egui::Ui;

// Only localize display labels. The project and catalogue retain the original type names.
pub(super) fn type_label(name: &str) -> &str {
    match name {
        "Low 300" => t(msg!("Low 300")),
        "Medium 1100" => t(msg!("Medium 1100")),
        "High 2100" => t(msg!("High 2100")),
        "8 ports" => t(msg!("8 ports")),
        "24 ports" => t(msg!("24 ports")),
        "48 ports" => t(msg!("48 ports")),
        "12 circuits" => t(msg!("12 circuits")),
        "24 circuits" => t(msg!("24 circuits")),
        "36 circuits" => t(msg!("36 circuits")),
        _ => t(name),
    }
}

// Preserve the units parser and the canonical offset used by the placement command.
pub(crate) fn display_height(m: &super::Model, value: f64) -> String {
    localized_length(m.units, value)
}

pub(crate) fn localized_length(units: bimcraft_core::units::Units, value: f64) -> String {
    if crate::lang::get() == crate::lang::Lang::Russian && !units.imperial() {
        let unit = match units.name() {
            "mm" => "мм",
            "cm" => "см",
            _ => "м",
        };
        format!("{} {unit}", units.length(value).replace('.', ","))
    } else {
        units.with_unit(value)
    }
}

pub(crate) fn parse_length(m: &super::Model, text: &str) -> Option<f64> {
    if !text.contains([',', 'м', 'с']) {
        return m.units.parse(text);
    }
    let normalized = text.trim().replace(',', ".").replace('м', "m").replace('с', "c");
    m.units.parse(&normalized)
}

pub(super) fn mounting_base(m: &super::Model, id: Id) -> Option<f64> {
    let super::Element::Component(c) = m.elements.get(id)? else { return None };
    if !c.is_placed() || c.mount.is_some() || c.host.is_some() || m.placed_by_points(c) {
        return None;
    }
    let values = m.families.get(&c.family)?.values(&c.type_name, &c.params).ok()?;
    let &bimcraft_core::family::Val::Number(base) = values.get(m.language.word("Mounting Height"))? else { return None };
    Some(base)
}

struct HeightItem {
    id: Id,
    base: f64,
    offset: f64,
}

pub(super) struct HeightGroup {
    beams: bool,
    editable: Vec<HeightItem>,
    // Per level, group devices by base and height, beams by start and end Z. Includes pinned items.
    counts: std::collections::BTreeMap<(super::Guid, u64, u64), usize>,
    low: f64,
    high: f64,
}

impl HeightGroup {
    fn collect(m: &super::Model, ids: &[Id]) -> Option<Self> {
        let beams = matches!(m.elements.get(*ids.first()?), Some(super::Element::Beam(_)));
        let mut group = Self { beams, editable: Vec::new(), counts: Default::default(), low: f64::INFINITY, high: f64::NEG_INFINITY };
        for &id in ids {
            let (level, base, offset, end) = match m.elements.get(id)? {
                super::Element::Component(c) if !beams => (c.level, mounting_base(m, id)?, c.offset, c.offset),
                super::Element::Beam(b) if beams => (b.level, m.elevation(b.level), b.offset, b.end_offset.unwrap_or(b.offset)),
                _ => return None,
            };
            m.level(level)?;
            let first = if beams { base + offset } else { base };
            *group.counts.entry((level, first.to_bits(), (base + end).to_bits())).or_default() += 1;
            if !m.is_pinned(id) {
                group.low = group.low.min(base + offset.min(end));
                group.high = group.high.max(base + offset.max(end));
                group.editable.push(HeightItem { id, base, offset });
            }
        }
        Some(group)
    }
}

impl BimApp {
    // Evaluate family formulas once per selection and revision, never on each pointer move.
    pub(super) fn height_group(&mut self, ui: &Ui, key: egui::Id) -> Option<std::sync::Arc<HeightGroup>> {
        if self.selection.len() < 2 {
            return None;
        }
        let cache = key.with(("height-group", self.session.revision()));
        ui.data_mut(|d| {
            d.get_temp_mut_or_insert_with(cache, || HeightGroup::collect(&self.session.model, &self.selection).map(std::sync::Arc::new))
                .clone()
        })
    }

    pub(super) fn group_height_panel(&mut self, ui: &mut Ui, group: &HeightGroup, key: egui::Id) {
        let revision = self.session.revision();
        let m = &self.session.model;
        let pinned = self.selection.len() - group.editable.len();
        let compact = !group.beams
            && crate::style::dark_focus()
            && crate::lang::get() == crate::lang::Lang::Russian
            && egui::TextStyle::Body.resolve(ui.style()).size > 14.
            && self.options_rect.height() < 500.;
        let shared_base = group
            .counts
            .first_key_value()
            .filter(|((level, base, _), _)| compact && group.counts.keys().all(|(l, b, _)| l == level && b == base))
            .map(|((_, base, _), _)| f64::from_bits(*base));
        let status = crate::lang::tf(msg!("Editable {} · Pinned {}"), &[&group.editable.len().to_string(), &pinned.to_string()]);
        let caption = if compact {
            let mut devices = self.selection.iter().filter_map(|id| match m.elements.get(*id)? {
                super::Element::Component(c) => Some(c),
                _ => None,
            });
            if let Some(first) = devices.next() {
                let same_type = devices.all(|c| c.family == first.family && c.type_name == first.type_name);
                let name = if same_type {
                    let family = symbols::starter(m, &first.family).map_or(first.family.as_str(), |d| t(d.family));
                    format!("{family} · {}", type_label(&first.type_name))
                } else {
                    "Разные типы".to_owned()
                };
                ui.add(egui::Label::new(name).truncate());
                if group.counts.keys().all(|(level, _, _)| *level == first.level)
                    && let Some(level) = m.level(first.level)
                {
                    ui.add(egui::Label::new(crate::lang::level_label(&level.name)).truncate());
                }
            }
            ui.strong(format!("Правка {} · Закреплено {pinned}", group.editable.len())).on_hover_text(status)
        } else {
            ui.strong(status)
        };
        if pinned > 0 {
            caption.on_hover_ui(|ui| {
                let mut list =
                    self.selection.iter().filter(|&&id| m.is_pinned(id)).take(20).map(|id| format!("№{id}")).collect::<Vec<_>>().join(", ");
                if pinned > 20 {
                    list.push_str(" …");
                }
                ui.label(list);
            });
        }
        if group.counts.len() > 1 {
            ui.push_id(key, |ui| {
                let mixed = ui.collapsing(t(msg!("Mixed values")), |ui| {
                    let pair = if group.beams { ("Start", "End") } else { ("Mounting Height", "Height above level") };
                    if let Some(base) = shared_base {
                        ui.weak(format!("База · {}", display_height(m, base))).on_hover_text(t(pair.0));
                        ui.weak(t(pair.1));
                    } else {
                        ui.weak(format!("{} → {}", t(pair.0), t(pair.1)));
                    }
                    egui::ScrollArea::vertical().max_height(100.).show(ui, |ui| {
                        for (&(level, base, height), count) in &group.counts {
                            if shared_base.is_some() {
                                ui.label(format!("{} × {count}", display_height(m, f64::from_bits(height))));
                            } else if let Some(level) = m.level(level) {
                                ui.label(format!(
                                    "{} · {} → {} × {count}",
                                    crate::lang::level_label(&level.name),
                                    display_height(m, f64::from_bits(base)),
                                    display_height(m, f64::from_bits(height))
                                ));
                            }
                        }
                    });
                });
                Self::enter_parameters(&mixed.header_response);
            });
        }
        if group.beams
            && group.counts.len() == 1
            && let Some(&(_, a, b)) = group.counts.keys().next()
        {
            ui.weak(format!("{} → {}", t("Start"), t("End")));
            ui.label(format!("{} → {}", display_height(m, f64::from_bits(a)), display_height(m, f64::from_bits(b))));
        }
        if group.editable.is_empty() {
            if !group.beams
                && let Some(&(_, _, height)) = group.counts.keys().next().filter(|_| group.counts.len() == 1)
            {
                ui.weak(format!("{} · {}", t("Height above level"), display_height(m, f64::from_bits(height))));
            }
            return;
        }
        let range = |lo: f64, hi: f64| {
            if lo == hi { display_height(m, lo) } else { format!("{} … {}", display_height(m, lo), display_height(m, hi)) }
        };
        if !group.beams || group.counts.len() > 1 {
            let label = if group.beams { msg!("Beam end elevations") } else { "Height above level" };
            if compact {
                ui.weak(range(group.low, group.high)).on_hover_text(t(label));
            } else {
                ui.weak(format!("{}\n{}", t(label), range(group.low, group.high)));
            }
        }
        let key = key.with(("group-input", revision, m.units.name()));
        let (mut set, mut text) = ui.data(|d| d.get_temp::<(bool, String)>(key)).unwrap_or_default();
        let previous = set;
        if group.beams {
            ui.label(t("Shift selection vertically"));
        } else if compact {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut set, false, "Сдвиг ΔZ").on_hover_text(t("Shift selection vertically"));
                ui.selectable_value(&mut set, true, "Высота H").on_hover_text(t("Height above level"));
            });
        } else {
            ui.radio_value(&mut set, false, t("Shift selection vertically"));
            ui.radio_value(&mut set, true, t("Height above level"));
        }
        // A delta must never silently become an absolute height.
        if set != previous {
            text.clear();
        }
        let field = ui
            .horizontal(|ui| {
                let label = ui.label(if set { "H" } else { "ΔZ" });
                ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .id(key.with(set))
                        .desired_width(110.)
                        .hint_text(display_height(m, 0.))
                        .event_filter(egui::EventFilter {
                            escape: true,
                            horizontal_arrows: true,
                            vertical_arrows: true,
                            ..Default::default()
                        }),
                )
                .labelled_by(label.id)
            })
            .inner;
        Self::enter_length_parameter(&field);
        let escape = field.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let mut clear = escape;
        if escape {
            field.surrender_focus();
        } else if let Some(v) = parse_length(m, &text) {
            let (lo, hi) = if set { (v, v) } else { (group.low + v, group.high + v) };
            ui.horizontal(|ui| {
                ui.label("→");
                ui.strong(range(lo, hi));
            });
            let target = |item: &HeightItem| if set { v - item.base } else { item.offset + v };
            let changed = group.editable.iter().filter(|item| (target(item) - item.offset).abs() > 1e-8);
            let count = changed.clone().count();
            let buttons = ui.horizontal(|ui| {
                let apply = ui.add_enabled(count > 0, egui::Button::new(crate::lang::tf("Edit {}", &[&count.to_string()]))).clicked();
                clear = ui.button(t("Cancel")).clicked();
                apply
            });
            if compact && field.changed() {
                ui.scroll_to_rect(field.rect.union(buttons.response.rect), None);
            }
            let apply = buttons.inner;
            if count > 0 && (apply || field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                let commands = if group.beams {
                    let ids = changed.map(|item| item.id).collect::<Vec<_>>();
                    vec![("move", serde_json::json!({"ids":ids, "by":[0,0], "dz":v}))]
                } else {
                    changed.map(|item| ("modify", serde_json::json!({"id":item.id,"offset":target(item)}))).collect::<Vec<_>>()
                };
                match self.exec_batch(t("Apply height"), &commands) {
                    Ok(_) => {
                        self.status = super::Status::default();
                        clear = true;
                    }
                    Err(text) => self.status = super::Status { text, error: true },
                }
            }
        } else if !text.trim().is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, t("Invalid height"));
        }
        if clear {
            text.clear();
            ui.ctx().request_repaint();
        }
        ui.data_mut(|d| d.insert_temp(key, (set, text)));
        ui.separator();
    }
}

fn stack_field(ui: &Ui, caption: &str) -> bool {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let width = ui.painter().layout_no_wrap(caption.into(), font, ui.visuals().text_color()).size().x;
    width + ui.spacing().item_spacing.x + 100. > ui.available_width()
}

impl BimApp {
    // Only a level-based instance with a known family reference can be edited as a height.
    // Hosted and adaptive objects retain their existing placement controls.
    pub(super) fn selected_device_placement(&mut self, ui: &mut Ui, id: bimcraft_core::model::Id) -> bool {
        let m = self.session.model.clone();
        let Some(super::Element::Component(c)) = m.elements.get(id) else { return false };
        let Some(base) = mounting_base(&m, id) else { return false };
        let Some(level) = m.level(c.level) else { return false };
        let key = ui.id().with(("focus-placement", m.uid, m.guid(id), self.session.revision(), m.units.name()));
        let mut angle = c.angle.to_string();
        if crate::lang::get() == crate::lang::Lang::Russian {
            angle = angle.replace('.', ",");
        }
        let initial = [display_height(&m, base + c.offset), angle];
        let mut draft = ui.data(|d| d.get_temp::<[String; 2]>(key)).unwrap_or_else(|| initial.clone());
        let pinned = m.is_pinned(id);
        ui.horizontal_wrapped(|ui| {
            ui.strong(t("Type:"));
            let passport = ui.add(egui::Button::new(t(msg!("Type passport"))).min_size(egui::vec2(0., 28.)));
            if ui.data(|d| d.get_temp::<bool>(egui::Id::new("focus-enter-parameters")).is_some()) && !self.alarm_with_ports(id) {
                Self::enter_parameters(&passport);
            }
            if passport.clicked() {
                if passport.has_focus() && crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
                    ui.data_mut(|d| d.insert_temp(egui::Id::new("focus-passport-tabs"), true));
                }
                self.edit_passport(c.family.clone(), c.type_name.clone(), Some(m.guid(id)));
            }
        });
        ui.add_enabled_ui(draft == initial, |ui| self.focus_device_type(ui, id)).response.on_disabled_hover_text(format!(
            "Enter · {}    Esc · {}",
            t("Apply"),
            t("Cancel")
        ));
        ui.weak(format!("{} · Z {}", crate::lang::level_label(&level.name), display_height(&m, level.elevation)));
        let height_label = t(msg!("Height above level"));
        let angle_label = t("Rotation (°)");
        let stacked = stack_field(ui, height_label) || stack_field(ui, angle_label);
        let field_width = if stacked { ui.available_width() } else { 104. };
        let inline_z = stacked && crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian;
        let parse_height = |value: &str| {
            // Never round-trip the untouched coordinate through its formatted display value.
            if value == initial[0] { Some(base + c.offset) } else { parse_length(&m, value) }
        };
        let show_z = |ui: &mut Ui, height: Option<f64>| {
            if let Some(z) = height {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("Z  {}", display_height(&m, level.elevation + z)));
                    let delta = z - (base + c.offset);
                    if delta != 0. {
                        let sign = if delta > 0. { "+" } else { "" };
                        ui.colored_label(crate::style::pal().accent_ink, format!("Δ {sign}{}", display_height(&m, delta)));
                    }
                });
            } else {
                ui.colored_label(ui.visuals().warn_fg_color, t(msg!("Invalid height")));
            }
        };
        let fields = egui::Grid::new(("focus-placement-fields", stacked))
            .num_columns(if stacked { 1 } else { 2 })
            .min_row_height(24.)
            .show(ui, |ui| {
                let mut field = |index: usize, label: &str| {
                    let label = ui.label(label);
                    if stacked {
                        ui.end_row();
                    }
                    let edit = egui::TextEdit::singleline(&mut draft[index]).id(key.with(index)).desired_width(field_width).event_filter(
                        egui::EventFilter { escape: true, horizontal_arrows: true, vertical_arrows: true, ..Default::default() },
                    );
                    let response = ui.add_enabled(!pinned, edit).labelled_by(label.id).on_disabled_hover_text(t("Pinned"));
                    ui.end_row();
                    if inline_z && index == 0 {
                        show_z(ui, parse_height(&draft[0]));
                        ui.end_row();
                    }
                    response
                };
                [field(0, height_label), field(1, angle_label)]
            })
            .inner;
        let cancel = fields.iter().any(|f| f.has_focus()) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if cancel {
            for f in &fields {
                f.surrender_focus();
            }
            ui.ctx().request_repaint();
        }
        if cancel || pinned || draft == initial {
            ui.data_mut(|d| d.remove::<[String; 2]>(key));
            if !inline_z {
                ui.strong(format!("Z  {}", display_height(&m, level.elevation + base + c.offset)));
            }
            return true;
        }
        let height = parse_height(&draft[0]);
        let angle =
            draft[1].trim().strip_suffix('°').unwrap_or(&draft[1]).trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite());
        if !inline_z {
            show_z(ui, height);
        }
        if angle.is_none() {
            ui.colored_label(ui.visuals().warn_fg_color, format!("{} · {}", t("Rotation (°)"), t("Enter a valid number.")));
        }
        let values = height.zip(angle);
        let (apply, discard) = ui
            .horizontal(|ui| {
                ui.spacing_mut().interact_size.y = 28.;
                let apply = ui.add_enabled(values.is_some(), egui::Button::new(t("Apply"))).clicked();
                (apply, ui.button(t("Cancel")).clicked())
            })
            .inner;
        let enter = fields.iter().any(|f| f.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let committed = (enter || apply)
            && values.is_some_and(|(z, angle)| {
                let mut args = serde_json::json!({"id":id});
                if z != base + c.offset {
                    args["offset"] = (z - base).into();
                }
                if angle != c.angle {
                    args["angle"] = angle.into();
                }
                (z == base + c.offset && angle == c.angle) || self.run("modify", args).is_some()
            });
        if committed || discard {
            ui.data_mut(|d| d.remove::<[String; 2]>(key));
            ui.ctx().request_repaint();
        } else if fields.iter().any(|f| f.changed()) {
            ui.data_mut(|d| d.insert_temp(key, draft));
        }
        true
    }

    pub(super) fn choose_device(&mut self, family: String, ty: String) {
        let changed = self.component.as_ref().is_none_or(|(f, k)| f != &family || k != &ty);
        self.set_tool(Tool::Component);
        self.component = Some((family, ty));
        if changed {
            self.reset_device_height();
        }
    }

    fn reset_device_height(&mut self) {
        let m = &self.session.model;
        let bottom = self.placement_level().filter(|_| self.height_by_bottom).map_or(0., |id| self.placing_bottom(m, m.guid(id)));
        self.component_offset = if bottom == 0. { "0".into() } else { format!("{bottom} mm") };
    }

    pub(super) fn placement_base(&self, f: &bimcraft_core::family::Family, ty: &str) -> f64 {
        if self.height_by_bottom {
            0.
        } else {
            f.values(ty, &Default::default())
                .ok()
                .and_then(|v| match v.get(self.session.model.language.word("Mounting Height")) {
                    Some(bimcraft_core::family::Val::Number(z)) => Some(*z),
                    _ => None,
                })
                .unwrap_or_default()
        }
    }

    pub(super) fn device_options(&mut self, ui: &mut Ui) {
        let Some((family, ty)) = self.placing() else { return };
        let m = self.session.model.clone();
        let Some(f) = m.families.get(&family) else { return };
        let last = egui::Id::new(("focus-device-type", m.uid));
        let current = (&family, &ty, self.height_by_bottom);
        if ui.data(|d| d.get_temp::<(String, String, bool)>(last)).is_some_and(|(a, b, c)| (&a, &b, c) != current) {
            self.reset_device_height();
        }
        ui.data_mut(|d| d.insert_temp(last, (family.clone(), ty.clone(), self.height_by_bottom)));
        self.workplane_options(ui);
        let starter = symbols::starter(&m, &family);
        ui.strong(starter.map_or(family.as_str(), |d| t(d.family)));
        ui.horizontal(|ui| {
            let label = ui.label(t("Type:"));
            if f.types.len() > 1 {
                egui::ComboBox::from_id_salt("focus-type")
                    .width(ui.available_width() - 8.)
                    .truncate()
                    .selected_text(type_label(&ty))
                    .show_ui(ui, |ui| {
                        // Catalogue names often differ only in the last dimension.
                        ui.set_max_width((ui.ctx().content_rect().width() - 36.).clamp(120., 480.));
                        for k in f.types.keys() {
                            if ui.add(egui::Button::selectable(*k == ty, type_label(k)).wrap()).clicked() && *k != ty {
                                self.choose_device(family.clone(), k.clone());
                            }
                        }
                    })
                    .response
                    .labelled_by(label.id)
                    .on_hover_text(type_label(&ty));
            } else {
                ui.add(egui::Label::new(type_label(&ty)).truncate()).on_hover_text(type_label(&ty));
            }
        });
        if self.place_on_face && self.sheet == crate::Sheet::View3D {
            ui.weak(t(msg!("Height from picked surface")));
        } else if let Some(level) = self.placement_level() {
            if let Some(l) = m.level(level) {
                ui.weak(format!("{} · Z {}", crate::lang::level_label(&l.name), display_height(&m, l.elevation)));
            }
            let base = self.placement_base(f, &ty);
            // Keep the draft and keyboard focus when the panel floats on a narrower screen.
            let key = egui::Id::new((
                "focus-height",
                m.uid,
                &family,
                &ty,
                self.height_by_bottom,
                base.to_bits(),
                m.units.name(),
                crate::lang::get() == crate::lang::Lang::Russian,
            ));
            let prev = ui.data(|d| d.get_temp::<(String, String)>(key));
            let restore = key.with("restore-after-resize");
            // A newly floating area has an invisible sizing pass before it can accept focus.
            if ui.is_sizing_pass() && ui.memory(|memory| memory.has_focus(key)) {
                ui.data_mut(|d| d.insert_temp(restore, true));
            } else if !ui.is_sizing_pass() && ui.data_mut(|d| d.remove_temp::<bool>(restore)).is_some() {
                ui.memory_mut(|memory| memory.request_focus(key));
            }
            let editing = ui.memory(|memory| memory.has_focus(key));
            let mut text = prev
                .filter(|(offset, _)| offset == &self.component_offset && (editing || offset.is_empty()))
                .map(|(_, s)| s)
                .unwrap_or_else(|| {
                    m.units.parse(&self.component_offset).map_or_else(|| self.component_offset.clone(), |o| display_height(&m, base + o))
                });
            let caption = t(if self.height_by_bottom { msg!("Bottom Height:") } else { msg!("Height above level") });
            let stacked = stack_field(ui, caption);
            let field = |ui: &mut Ui| {
                let label = ui.label(caption);
                let field_width = if stacked { ui.available_width() } else { 104. };
                let r = ui.add(egui::TextEdit::singleline(&mut text).id(key).desired_width(field_width)).labelled_by(label.id);
                Self::enter_parameters(&r);
                if r.changed() {
                    self.component_offset = parse_length(&m, &text).map_or_else(String::new, |z| format!("{} mm", z - base));
                    ui.data_mut(|d| d.insert_temp(key, (self.component_offset.clone(), text)));
                }
            };
            if stacked {
                ui.vertical(field);
            } else {
                ui.horizontal(field);
            }
            ui.horizontal_wrapped(|ui| {
                if ui.small_button(t(msg!("Family height"))).clicked() {
                    self.reset_device_height();
                    ui.data_mut(|d| d.remove::<(String, String)>(key));
                }
                if let Some(z) = m.units.parse(&self.component_offset) {
                    ui.add(
                        egui::Label::new(egui::RichText::new(format!("Z  {}", display_height(&m, m.elevation(level) + base + z))).strong())
                            .extend(),
                    );
                } else {
                    ui.colored_label(ui.visuals().warn_fg_color, t(msg!("Invalid height")));
                }
            });
        }
        if matches!(self.sheet, crate::Sheet::Plan(_)) && !f.work_plane_based && f.adaptive.is_none() {
            ui.checkbox(&mut self.plan_wall_mount, t(msg!("Snap mounting side to wall")));
        }
        ui.horizontal(|ui| {
            let label = ui.label(t("Rotation"));
            ui.add(egui::DragValue::new(&mut self.component_angle).suffix("°").speed(1.)).labelled_by(label.id);
        });
        if starter.is_some_and(|d| d.family == "Camera") {
            ui.checkbox(&mut self.mark_camera_series, t(msg!("Mark cameras from template"))).on_hover_text(format!(
                "{} · {}",
                self.marking_templates.mark,
                t(msg!("Only new cameras in this series. Addresses stay unchanged."))
            ));
        }
        self.component_options(ui);
        let ports: Vec<_> = if let Some(p) = f.device_passports.get(&ty) {
            p.ports.iter().map(|p| (p.name.as_str(), p.system.as_str())).collect()
        } else {
            starter.into_iter().flat_map(|d| d.ports.iter().map(|&(n, s, _)| (n, s))).collect()
        };
        if !ports.is_empty() {
            ui.separator();
            for (name, system) in ports {
                ui.label(format!("{} · {}", t(name), system_label(system)));
            }
        }
    }
}

// A type pick must not move the mounting reference before the user has seen both heights.
pub(crate) struct TypeChange {
    revision: super::Guid,
    id: Id,
    family: String,
    ty: String,
    old_base: f64,
    new_base: f64,
    offset: f64,
}

impl BimApp {
    pub(crate) fn preview_device_type(&mut self, family: &str, ty: &str) -> bool {
        let &[id] = self.selection.as_slice() else { return false };
        let m = &self.session.model;
        let Some(old_base) = mounting_base(m, id) else { return false };
        let Some(super::Element::Component(c)) = m.elements.get(id) else { return false };
        let Some(values) = m.families.get(family).and_then(|f| f.values(ty, &c.params).ok()) else { return false };
        let Some(&bimcraft_core::family::Val::Number(new_base)) = values.get(m.language.word("Mounting Height")) else { return false };
        if old_base == new_base {
            return false;
        }
        let offset = c.offset;
        self.device_type_change =
            Some(TypeChange { revision: self.session.revision(), id, family: family.into(), ty: ty.into(), old_base, new_base, offset });
        true
    }

    pub(crate) fn device_type_change_window(&mut self, ctx: &egui::Context) {
        use crate::popup;
        let Some(change) = self.device_type_change.take() else { return };
        if self.selection != [change.id] || self.session.revision() != change.revision {
            return;
        }
        let m = &self.session.model;
        let height = change.old_base + change.offset;
        let mut picked = None;
        let mut cancel = false;
        let response = popup::Modal::new(egui::Id::new("focus-device-type-height"), t("Type Selector")).width(390.).show(ctx, |ui| {
            popup::body(ui, |ui| {
                ui.strong(format!("{} · {}", crate::lang::parameter_label(&change.family), type_label(&change.ty)));
                ui.label(format!(
                    "{} · {} → {}",
                    t("Mounting Height"),
                    display_height(m, change.old_base),
                    display_height(m, change.new_base)
                ));
                ui.separator();
                ui.weak(t("Height above level"));
                let mut choice = |name: &str, offset: f64| {
                    ui.horizontal(|ui| {
                        if ui.add_sized([190., 32.], egui::Button::new(t(name))).clicked() {
                            picked = Some(offset);
                        }
                        ui.strong(display_height(m, change.new_base + offset));
                    });
                };
                choice(msg!("Keep height"), height - change.new_base);
                choice(msg!("Use type height"), 0.);
                if change.offset != 0. {
                    choice(msg!("Keep offset"), change.offset);
                }
            });
            popup::footer(ui, |ui| {
                cancel = ui.button(t("Cancel")).clicked();
            });
        });
        if cancel || response.should_close() {
            return;
        }
        if let Some(offset) = picked {
            let mut args = serde_json::json!({"id":change.id,"family":change.family,"type":change.ty});
            if offset != change.offset {
                args["offset"] = offset.into();
            }
            self.run("modify", args);
        } else {
            self.device_type_change = Some(change);
        }
    }
}
