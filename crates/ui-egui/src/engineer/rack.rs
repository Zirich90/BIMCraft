//! Physical cabinet elevation. The selection refers to a project instance, never a copy.
mod front;
mod loads;
mod poe;
mod power;
use super::{BimApp, Element, Guid, placement, t};
use bimcraft_core::{
    family::Category,
    low_voltage::{
        rack::{self, Grid, Kind, Layout},
        sks,
    },
    model::{Component, Id},
};
use bimcraft_i18n::msg;
use egui::{Button, DragValue, Ui, vec2};
use serde_json::json;

#[derive(Clone)]
struct Draft {
    reveal: bool,
    tab: u8,
    ratings: loads::Edits,
    ac: Option<Guid>,
    jack: Option<(Guid, usize)>,
    blocked_jack: Option<sks::Endpoint>,
    hide: bool,
    product: Option<super::library::CabinetType>,
    query: String,
    grid: Grid,
    device: Option<Guid>,
    row: u16,
    slot: u16,
    span: u16,
}
fn title(id: Id, c: &Component) -> String {
    let mark = c.params.get("Mark").and_then(|v| v.as_str()).unwrap_or("");
    format!("{} {} · {}  №{}", mark, t(&c.family), placement::type_label(&c.type_name), id).trim().to_owned()
}
impl BimApp {
    fn cord_panel(&mut self, ui: &mut Ui, id: Id) {
        let m = &self.session.model;
        let Some(Element::Component(c)) = m.elements.get(id) else { return };
        if m.families.get(&c.family).is_none_or(|f| f.category != Category::PatchPanel) {
            return;
        }
        let mut lengths = std::collections::BTreeMap::new();
        let mut pending = 0;
        for cord in sks::cords(m, &sks::links(m)).iter().filter(|v| v.panel == id) {
            *lengths.entry(cord.length_mm).or_insert(0usize) += 1;
            pending += usize::from(!cord.connected);
        }
        ui.strong(format!("{} · {}     {} · {}", t(msg!("Patch cords")), lengths.values().sum::<usize>(), t(msg!("To connect")), pending));
        for (mm, n) in lengths {
            ui.label(format!("{n} × {} {}", f64::from(mm) / 1000., t("m")));
        }
        let key = egui::Id::new(("patch-length", m.uid, m.guid(id)));
        let saved = c.patch_cord_mm.unwrap_or(1000);
        let mut length = ui.data(|d| d.get_temp::<u32>(key)).unwrap_or(saved);
        ui.horizontal_wrapped(|ui| {
            ui.label(t(msg!("Panel default, mm")));
            ui.add(DragValue::new(&mut length).range(1..=100000).speed(50.));
            if ui.add_enabled(length != saved, Button::new(t(msg!("Apply")))).clicked() {
                self.run("patch_cord_length", json!({"panel":id,"length_mm":length}));
                ui.data_mut(|d| d.remove::<u32>(key));
            } else if length != saved {
                ui.data_mut(|d| d.insert_temp(key, length));
            } else {
                ui.data_mut(|d| d.remove::<u32>(key));
            }
        });
    }
    pub(super) fn cabinet_panel(&mut self, ui: &mut Ui, owner: Guid) {
        let m = self.session.model.clone();
        let Some(id) = m.elements.id(owner) else { return };
        let Some(Element::Component(c)) = m.elements.get(owner) else { return };
        self.cord_panel(ui, id);
        if sks::device(&m, id).is_some() {
            if ui.button(t(msg!("Connect Ports"))).clicked() {
                self.open_sks(false);
            }
            if matches!(self.sheet, crate::Sheet::Plan(_) | crate::Sheet::Ceiling(_))
                && ui.button(t(msg!("Trace Structured Cabling"))).clicked()
            {
                self.trace_selected_sks();
            }
        }
        if let Some(Layout::Member { cabinet, row, slot, .. }) = c.rack {
            if let Some(host) = m.elements.id(cabinet)
                && ui.button(format!("{} №{host} · {row}/{slot}", t(msg!("Cabinet layout")))).clicked()
            {
                self.selection = vec![host];
                ui.data_mut(|d| d.insert_temp(egui::Id::new(("cabinet", m.uid, cabinet)), true));
            }
            return;
        }
        let Some(grid) = rack::grid(&m, c) else { return };
        let key = egui::Id::new(("cabinet", m.uid, owner));
        let mut open = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
        let placed: Vec<_> = rack::members(&m, owner).collect();
        let used: u16 = placed.iter().map(|x| x.4).sum();
        let capacity = grid.rows * grid.slots;
        let unit = if grid.kind == Kind::Rack { "U" } else { "M" };
        if ui.button(format!("{}   {used}/{capacity} {unit}", t(msg!("Cabinet layout")))).clicked() {
            open = true
        }
        if !open {
            return;
        }
        let draft_key = key.with("draft");
        let mut state = ui.data(|d| d.get_temp::<Draft>(draft_key)).unwrap_or(Draft {
            reveal: false,
            tab: 0,
            ratings: loads::Edits::default(),
            ac: None,
            jack: None,
            blocked_jack: None,
            hide: false,
            product: None,
            query: String::new(),
            grid,
            device: None,
            row: 1,
            slot: 1,
            span: 1,
        });
        if let Some((device, port)) = ui.data_mut(|d| d.remove_temp::<(Guid, usize)>(egui::Id::new(("sks-trace-reveal", m.uid, owner))))
            && let Some(&(_, _, row, slot, span)) = placed.iter().find(|v| m.guid(v.0) == device)
        {
            state.tab = 0;
            state.device = Some(device);
            state.product = None;
            state.jack = Some((device, port));
            state.blocked_jack = None;
            state.reveal = true;
            (state.row, state.slot, state.span) = (row, slot, span);
        }
        let selected = |g: Guid| {
            m.elements.id(g).and_then(|i| match m.elements.get(i) {
                Some(Element::Component(v)) => Some((i, v)),
                _ => None,
            })
        };
        let mut apply = None;
        let mut inspect = None;
        let ru = crate::lang::get() == crate::lang::Lang::Russian;
        egui::Window::new(format!("{}  ·  {} №{id}", t(msg!("Cabinet layout")), t(&c.family)))
            .id(key.with("window"))
            .open(&mut open)
            .default_height(680.)
            .resizable(false)
            .collapsible(false)
            .show(ui.ctx(), |ui| {
                let wide = grid.kind == Kind::Rack && state.tab == 0 && ui.ctx().content_rect().width() >= 1210.;
                ui.set_width(if wide {
                    1180.
                } else if grid.kind == Kind::Rack {
                    820.
                } else {
                    510.
                });
                ui.horizontal(|ui| {
                    ui.strong(if grid.kind == Kind::Rack { "19″" } else { "DIN" });
                    if grid.kind == Kind::Din {
                        ui.label(t(msg!("Rails")));
                        ui.add(DragValue::new(&mut state.grid.rows).range(1..=12));
                    }
                    ui.add(DragValue::new(&mut state.grid.slots).range(1..=60).suffix(format!(" {unit}")));
                    if ui.add_enabled(state.grid != grid, Button::new(t(msg!("Apply")))).clicked() {
                        apply = Some(json!({"cabinet":id,"grid":state.grid}));
                    }
                    ui.separator();
                    ui.label(format!("{}  {} / {capacity} {unit}", t(msg!("Available")), capacity - used));
                    if grid.kind == Kind::Rack
                        && let Some(cmd) = self
                            .plugin_tabs
                            .iter()
                            .flat_map(|tab| &tab.panels)
                            .flat_map(|panel| &panel.commands)
                            .find(|cmd| cmd.id == "plugin:smp-rack:patch")
                            .cloned()
                        && ui.button(&cmd.label).clicked()
                    {
                        self.run_plugin_function(&cmd.id, cmd.label, ui.ctx());
                    }
                });
                ui.separator();
                if grid.kind == Kind::Rack {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut state.tab, 0, if ru { "Фасад и СКС" } else { "Front and data" });
                        ui.selectable_value(&mut state.tab, 1, if ru { "Питание A/B" } else { "Power A/B" });
                        ui.selectable_value(&mut state.tab, 2, if ru { "Нагрузки и автономность" } else { "Loads and runtime" });
                        if ui.button(t(msg!("Rack Patching Table"))).clicked() {
                            self.open_sks_reports(Some(id));
                        }
                    });
                    if state.tab == 2 {
                        self.rack_loads_ui(ui, owner, &mut state.ratings, ru);
                        return;
                    }
                    state.ratings = loads::Edits::default();
                    if state.tab == 1 {
                        self.rack_power_ui(ui, owner, &mut state, ru);
                        return;
                    }
                }
                let mut pick = None;
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("rack-catalogue")
                        .width(340.)
                        .selected_text(
                            state
                                .product
                                .as_ref()
                                .map_or(if ru { "+ Из каталога" } else { "+ From catalogue" }, |p| p.label.as_str()),
                        )
                        .show_ui(ui, |ui| {
                            if let Some(item) = super::library::cabinet_types(ui, &m, grid, &mut state.query) {
                                state.span = item.span;
                                if (placed.iter().any(|p| p.2 == state.row && p.3 < state.slot + state.span && p.3 + p.4 > state.slot)
                                    || state.slot + state.span > grid.slots + 1)
                                    && let Some((row, slot)) =
                                        (1..=grid.rows).flat_map(|r| (1..=grid.slots).map(move |s| (r, s))).find(|&(r, s)| {
                                            s + item.span <= grid.slots + 1
                                                && !placed.iter().any(|p| p.2 == r && p.3 < s + item.span && p.3 + p.4 > s)
                                        })
                                {
                                    state.row = row;
                                    state.slot = slot;
                                }
                                state.device = None;
                                state.product = Some(item);
                            }
                        });
                    self.rack_sheet_menu(ui, id);
                });
                egui::ComboBox::from_id_salt("rack-device")
                    .width(495.)
                    .selected_text(
                        state
                            .device
                            .and_then(selected)
                            .map_or_else(|| t(msg!("Choose a device on this level")).to_owned(), |(i, v)| title(i, v)),
                    )
                    .show_ui(ui, |ui| {
                        let mut any = false;
                        for (&i, e) in m.elements.iter() {
                            let Element::Component(v) = e else { continue };
                            if i == id
                                || v.level != c.level
                                || !rack::eligible(&m, v)
                                || matches!(v.rack,Some(Layout::Member{cabinet,..}) if cabinet!=owner)
                            {
                                continue;
                            }
                            any = true;
                            if ui.selectable_label(state.device == Some(m.guid(i)), title(i, v)).clicked() {
                                pick = Some(i);
                            }
                        }
                        if !any {
                            ui.weak(t(msg!("Place equipment on this level first.")));
                        }
                    });
                ui.horizontal(|ui| {
                    ui.label(t(msg!("Position")));
                    if grid.kind == Kind::Din {
                        ui.add(DragValue::new(&mut state.row).range(1..=grid.rows).prefix("R "));
                    }
                    ui.add(DragValue::new(&mut state.slot).range(1..=grid.slots).prefix(unit));
                    ui.label(t(msg!("Size")));
                    ui.add(DragValue::new(&mut state.span).range(1..=grid.slots).suffix(format!(" {unit}")));
                });
                let chosen = state.device.and_then(selected);
                let mounted = chosen.is_some_and(|(_, v)| v.rack.is_some());
                let end = state.slot.saturating_add(state.span);
                let fits = end <= grid.slots + 1
                    && !placed
                        .iter()
                        .any(|&(i, _, r, s, n)| Some(m.guid(i)) != state.device && r == state.row && s < end && s + n > state.slot);
                let small = state.product.as_ref().is_some_and(|item| item.span > state.span)
                    || chosen.is_some_and(|(_, v)| rack::minimum(&m, v, grid.kind).is_none_or(|n| n > state.span));
                ui.horizontal(|ui| {
                    if let Some(item) = &state.product {
                        if ui.add_enabled(fits && !small, Button::new(if ru { "Установить в шкаф" } else { "Insert in cabinet" })).clicked()
                        {
                            let mut params = json!({"cabinet":id,"family":item.family,"slot":state.slot,"row":state.row,"span":state.span});
                            if let Some(ty) = &item.ty {
                                params["type"] = json!(ty);
                            }
                            apply = Some(params);
                        }
                        if ui.button(t(msg!("Cancel"))).clicked() {
                            state.product = None;
                            state.span = 1;
                        }
                    } else if let Some((i, _)) = chosen {
                        if ui
                            .add_enabled(fits && !small, Button::new(t(if mounted { msg!("Move device") } else { msg!("Place device") })))
                            .clicked()
                        {
                            apply = Some(json!({"cabinet":id,"device":i,"slot":state.slot,"row":state.row,"span":state.span}));
                        }
                        if mounted && ui.button(t(msg!("Remove from cabinet"))).clicked() {
                            apply = Some(json!({"cabinet":id,"device":i,"remove":true}));
                        }
                        if ui.button(t(msg!("Select in model"))).clicked() {
                            inspect = Some(i)
                        }
                    } else {
                        ui.weak(t(msg!("Click equipment to edit it or a free slot to choose a position.")));
                    }
                });
                if (chosen.is_some() || state.product.is_some()) && (!fits || small) {
                    ui.colored_label(ui.visuals().warn_fg_color, t(msg!("Position occupied or too small")));
                }
                ui.separator();
                if grid.kind == Kind::Rack {
                    let schedule = |ui: &mut Ui, current: Option<Guid>| {
                        let mut selected = None;
                        ui.strong(if ru { "Компоновка по юнитам" } else { "Unit layout" });
                        egui::ScrollArea::vertical().id_salt("unit-layout").max_height(410.).show(ui, |ui| {
                            egui::Grid::new("unit-rows").striped(true).spacing(vec2(7., 5.)).show(ui, |ui| {
                                for h in if ru { ["Юниты", "Марка", "Прибор"] } else { ["Units", "Mark", "Device"] } {
                                    ui.weak(h);
                                }
                                ui.end_row();
                                for row in rack::sheet::rows(&m, owner, grid.slots) {
                                    if let Some(id) = row.device {
                                        if ui
                                            .add(egui::Label::new(egui::RichText::new(row.units).monospace()).sense(egui::Sense::click()))
                                            .clicked()
                                        {
                                            selected = Some(id);
                                        }
                                        if ui
                                            .add_sized(
                                                vec2(88., 20.),
                                                egui::Button::selectable(current == Some(m.guid(id)), row.mark.as_str()).truncate(),
                                            )
                                            .on_hover_text(&row.mark)
                                            .clicked()
                                        {
                                            selected = Some(id);
                                        }
                                        ui.allocate_ui(vec2(180., 18.), |ui| {
                                            if ui
                                                .add(egui::Label::new(&row.title).truncate().sense(egui::Sense::click()))
                                                .on_hover_text(&row.title)
                                                .clicked()
                                            {
                                                selected = Some(id);
                                            }
                                        });
                                    } else {
                                        ui.monospace(row.units);
                                        ui.label("");
                                        ui.weak(row.title);
                                    }
                                    ui.end_row();
                                }
                            });
                        });
                        selected
                    };
                    if wide {
                        ui.horizontal_top(|ui| {
                            ui.allocate_ui_with_layout(vec2(820., 430.), egui::Layout::top_down(egui::Align::Min), |ui| {
                                pick = self.show_front(ui, &mut state, grid.slots, &placed).or(pick);
                            });
                            ui.separator();
                            ui.vertical(|ui| {
                                if let Some(id) = schedule(ui, state.device) {
                                    state.reveal = true;
                                    pick = Some(id);
                                }
                            });
                        });
                    } else {
                        pick = self.show_front(ui, &mut state, grid.slots, &placed).or(pick);
                        ui.collapsing(if ru { "Компоновка по юнитам" } else { "Unit layout" }, |ui| {
                            if let Some(id) = schedule(ui, state.device) {
                                state.reveal = true;
                                pick = Some(id);
                            }
                        });
                    }
                } else {
                    egui::ScrollArea::both().max_height(410.).show(ui, |ui| {
                        for row in 1..=grid.rows {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.;
                                ui.monospace(format!("R{row:02}"));
                                for slot in 1..=grid.slots {
                                    let item = placed.iter().find(|&&(_, _, r, s, n)| r == row && slot >= s && slot < s + n);
                                    let label = slot.to_string();
                                    let highlight = (state.device.is_some() || state.product.is_some())
                                        && state.row == row
                                        && slot >= state.slot
                                        && slot < end;
                                    let mut button = Button::new(label).selected(highlight);
                                    if item.is_some() && !highlight {
                                        button = button.fill(egui::Color32::from_rgb(40, 82, 95));
                                    }
                                    let response = ui.add_sized(vec2((440. / f32::from(grid.slots)).max(24.), 40.), button);
                                    if response.clicked() {
                                        if let Some(&(i, _, _, _, _)) = item {
                                            pick = Some(i)
                                        } else {
                                            state.row = row;
                                            state.slot = slot;
                                        }
                                    }
                                    if let Some(&(i, v, _, _, _)) = item {
                                        response.on_hover_text(title(i, v));
                                    }
                                }
                            });
                        }
                    });

                    for &(i, v, row, slot, span) in &placed {
                        if ui
                            .selectable_label(
                                Some(m.guid(i)) == state.device,
                                format!("R{row}  M{slot}–{}     {}", slot + span - 1, title(i, v)),
                            )
                            .clicked()
                        {
                            pick = Some(i);
                        }
                    }
                }
                if let Some(i) = pick
                    && let Some(Element::Component(v)) = m.elements.get(i)
                {
                    state.product = None;
                    state.device = Some(m.guid(i));
                    if let Some(Layout::Member { row, slot, span, .. }) = v.rack {
                        state.row = row;
                        state.slot = slot;
                        state.span = span;
                    } else {
                        state.span = rack::minimum(&m, v, grid.kind).unwrap_or(1).max(1);
                    }
                }
                if let Some((i, v)) = chosen {
                    if rack::front::panel(&m, i).is_some()
                        && ui.button(if ru { "Лицевая панель типа…" } else { "Type faceplate…" }).clicked()
                    {
                        self.edit_passport(v.family.clone(), v.type_name.clone(), Some(m.guid(i)));
                    }
                    if bimcraft_core::low_voltage::marking::eligible(&m, i) && ui.button(t(msg!("Equipment Marking"))).clicked() {
                        self.open_equipment_marking_for(&[i]);
                    }
                    self.cord_panel(ui, i);
                }
                if self.status.error {
                    let message = match self.status.text.as_str() {
                        "Device exceeds available space" => msg!("Device exceeds available space"),
                        "Grid exceeds cabinet dimensions" => msg!("Grid exceeds cabinet dimensions"),
                        "Position is occupied" => msg!("Position is occupied"),
                        _ => &self.status.text,
                    };
                    ui.colored_label(ui.visuals().error_fg_color, t(message));
                }
            });
        if let Some(params) = apply
            && self.run(if params.get("family").is_some() { "rack_insert" } else { "rack_layout" }, params).is_some()
        {
            state.product = None;
            state.device = None;
            self.status = super::Status::default();
        }
        if self.selection.is_empty() {
            open = false;
        }
        if let Some(i) = inspect {
            self.selection = vec![i];
            open = false;
        }
        ui.data_mut(|d| {
            d.insert_temp(key, open);
            if open {
                d.insert_temp(draft_key, state);
            } else {
                d.remove::<Draft>(draft_key);
            }
        });
    }
}

impl BimApp {
    pub(super) fn live_rack_loads(&mut self, ui: &mut Ui, host: Guid) {
        let key = ui.make_persistent_id(("live-loads", self.session.model.uid, host));
        let mut edits = ui.data_mut(|d| d.remove_temp::<loads::Edits>(key)).unwrap_or_default();
        self.rack_loads_ui(ui, host, &mut edits, crate::lang::get() == crate::lang::Lang::Russian);
        ui.data_mut(|d| d.insert_temp(key, edits));
    }
}
