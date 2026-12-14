//! Focus window chrome. Reserve the canvas before placing tools, so a click on a panel cannot place an object.
use super::{BimApp, DEVICES, Icon, Tool, layout::Navigator, t};
use crate::engineer::PanelFocus;
use crate::{Pending, Sheet, browser::Tab, icons, settings, style, titlebar};
use bimcraft_core::model::Element;
use bimcraft_i18n::msg;
use egui::{Align2, Area, Frame, Id, Margin, Panel, Rect, Response, ScrollArea, Sense, Stroke, Ui, WidgetInfo, WidgetType, pos2, vec2};
use serde_json::json;

#[derive(Clone, Copy)]
struct DeviceView {
    plan: Sheet,
    device: bimcraft_core::model::Guid,
    pending: bool,
}

fn panel() -> Frame {
    let p = style::pal();
    Frame::new().inner_margin(5).fill(p.panel).stroke(Stroke::new(1.0, p.border)).corner_radius(2)
}

// A pointer, an active tool and keyboard focus are independent states.
fn tool_background(ui: &Ui, rect: Rect, r: &Response, active: bool) {
    let p = style::pal();
    if active || r.hovered() {
        ui.painter().rect_filled(rect, 3., if active { p.select_fill } else { p.hover_fill });
    }
    if active {
        let stripe = Rect::from_min_size(rect.min + vec2(1., 4.), vec2(3., rect.height() - 8.));
        ui.painter().rect_filled(stripe, 1., p.accent_ink);
    }
    if r.has_focus() {
        ui.painter().rect_stroke(rect, 3., Stroke::new(2., p.accent_ink), egui::StrokeKind::Inside);
    }
}

pub(super) fn button(ui: &mut Ui, icon: Icon, name: &str, active: bool) -> Response {
    let r = icon_target(ui, icon, name, active, vec2(31., 30.));
    button_hint(ui, r, name)
}

fn button_hint(ui: &Ui, r: Response, name: &str) -> Response {
    if r.has_focus() {
        let mut tip = egui::Tooltip::for_widget(&r);
        if name == "Edit Boundary" && style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
            let mut row = r.rect;
            row.min.x = ui.max_rect().left();
            tip.popup = tip
                .popup
                .anchor(row)
                .align(egui::RectAlign::LEFT)
                .align_alternatives(&[egui::RectAlign::LEFT_START, egui::RectAlign::LEFT_END]);
        }
        tip.show(|ui| ui.label(t(name)));
        r
    } else {
        r.on_hover_text(t(name))
    }
}

fn palette_button(ui: &mut Ui, icon: Icon, name: &str, active: bool) -> Response {
    palette_hint(ui, icon, name, active, || t(name).to_string())
}

fn palette_hint(ui: &mut Ui, icon: Icon, name: &str, active: bool, hint: impl FnOnce() -> String) -> Response {
    let r = icon_target(ui, icon, name, active, vec2(ui.spacing().interact_size.x, 28.));
    if name == "Select" && r.enabled() && ui.ctx().data_mut(|d| d.remove_temp::<bool>(Id::new("focus-enter-tools")).is_some()) {
        r.request_focus();
        r.scroll_to_me(None);
    }
    let mut tip = if r.has_focus() { egui::Tooltip::for_widget(&r) } else { egui::Tooltip::for_enabled(&r) };
    // Keep the next row visible while moving through the palette.
    let mut row = r.rect;
    row.min.x = ui.clip_rect().left();
    if r.has_focus() && style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
        row.min.x = row.min.x.max(ui.max_rect().left());
    }
    tip.popup = tip.popup.anchor(row).align(egui::RectAlign::LEFT);
    if r.has_focus() && style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
        tip.popup = tip.popup.align_alternatives(&[egui::RectAlign::LEFT_START, egui::RectAlign::LEFT_END]);
    }
    tip.show(|ui| ui.label(hint()));
    r
}

fn palette_slot(ui: &mut Ui, enabled: bool, icon: Icon, name: &str, active: bool, reason: &str) -> bool {
    ui.add_enabled_ui(enabled, |ui| palette_button(ui, icon, name, active))
        .inner
        .on_disabled_hover_text(format!("{} · {}", t(name), t(reason)))
        .clicked()
}

fn icon_target(ui: &mut Ui, icon: Icon, name: &str, active: bool, size: egui::Vec2) -> Response {
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), active, t(name)));
    let p = style::pal();
    tool_background(ui, rect, &r, active);
    let ink = if active { p.accent_ink } else { p.icon };
    let ink = if ui.is_enabled() { ink } else { ink.gamma_multiply(0.45) };
    icons::paint(ui.painter(), icon, Rect::from_center_size(rect.center(), vec2(21.0, 21.0)), ink);
    r
}

pub(super) fn command_slot(ui: &mut Ui, enabled: bool, icon: Icon, name: &str, active: bool, reason: &str) -> bool {
    ui.add_enabled_ui(enabled, |ui| button(ui, icon, name, active))
        .inner
        .on_disabled_hover_text(format!("{} · {}", t(name), t(reason)))
        .clicked()
}

impl BimApp {
    pub(crate) fn enter_length_parameter(r: &Response) {
        Self::enter_parameters(r);
        if r.has_focus() && style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
            r.ctx.data_mut(|d| d.insert_temp(Id::new("focus-length-editor"), r.id));
        }
    }

    pub(super) fn track_route_field(field: &Response, key: &'static str) {
        if field.has_focus() && style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
            field.ctx.data_mut(|d| d.insert_temp(Id::new(key), field.id));
        }
    }

    // Keyboard activation may open the destination later in this frame or in the next.
    pub(crate) fn pass_panel_focus(source: &Response, panel: PanelFocus) {
        if !style::dark_focus() || crate::lang::get() != crate::lang::Lang::Russian {
            return;
        }
        source.ctx.data_mut(|d| d.remove::<Option<Id>>(Id::new(("panel-origin", panel))));
        if source.has_focus() {
            let frame = source.ctx.cumulative_frame_nr();
            source.ctx.data_mut(|d| d.insert_temp(Id::new(("enter-panel", panel)), Some((source.id, frame))));
        }
    }

    pub(crate) fn panel_target(r: &Response, panel: PanelFocus) {
        if !style::dark_focus() || crate::lang::get() != crate::lang::Lang::Russian {
            return;
        }
        let frame = r.ctx.cumulative_frame_nr();
        if let Some((origin, at)) = r.ctx.data_mut(|d| d.remove_temp::<Option<(Id, u64)>>(Id::new(("enter-panel", panel))).flatten())
            && frame <= at + 1
        {
            r.request_focus();
            r.ctx.data_mut(|d| d.insert_temp(Id::new(("panel-origin", panel)), Some(origin)));
        }
        if r.has_focus() && panel != PanelFocus::Sheets {
            r.ctx.data_mut(|d| d.insert_temp(Id::new("panel-command"), (panel, r.id, frame)));
        }
    }

    fn panel_command(ctx: &egui::Context) -> Option<(PanelFocus, Id)> {
        let (panel, id, at) = ctx.data(|d| d.get_temp::<(PanelFocus, Id, u64)>(Id::new("panel-command")))?;
        (ctx.cumulative_frame_nr() <= at + 1).then_some((panel, id))
    }

    pub(crate) fn leave_panel(&mut self, ctx: &egui::Context) -> bool {
        if !ctx.input(|i| i.key_pressed(egui::Key::Escape)) || !style::dark_focus() || crate::lang::get() != crate::lang::Lang::Russian {
            return false;
        }
        let Some((panel, id)) = Self::panel_command(ctx) else { return false };
        if !ctx.memory(|m| m.had_focus_last_frame(id)) || !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            return false;
        }
        match panel {
            PanelFocus::Line => self.dismiss_calculation(),
            PanelFocus::Nodes => self.electrical_nodes = None,
            PanelFocus::Spec => self.specification = None,
            _ => return false,
        }
        if matches!(panel, PanelFocus::Nodes | PanelFocus::Spec)
            && let Some(origin) = ctx.data_mut(|d| d.remove_temp::<Option<Id>>(Id::new(("panel-origin", panel))).flatten())
        {
            ctx.memory_mut(|m| m.request_focus(origin));
        }
        true
    }

    fn door_hand_hint(&self) -> bool {
        if self.tool != Tool::Door || self.plan_level().is_none() || crate::lang::get() != crate::lang::Lang::Russian {
            return false;
        }
        let (family, ty) = self.opening_pick("door");
        ty.as_deref().is_some_and(|t| self.session.model.single_swing_door(family.as_deref(), t))
    }

    pub(super) fn enter_parameters(r: &Response) {
        if r.enabled() && r.ctx.data_mut(|d| d.remove_temp::<bool>(Id::new("focus-enter-parameters"))).is_some() {
            r.request_focus();
            r.scroll_to_me(None);
        }
    }

    pub(crate) fn view_display_name(&self, sheet: Sheet) -> String {
        let name = self.view_name(sheet);
        if sheet == Sheet::Schedule("room")
            && name == "Room Schedule"
            && style::dark_focus()
            && crate::lang::get() == crate::lang::Lang::Russian
        {
            return "Ведомость помещений".into();
        }
        if self.interface == settings::Interface::Engineer && matches!(sheet, Sheet::Plan(_) | Sheet::Ceiling(_)) {
            return crate::lang::level_label(&name).into_owned();
        }
        name
    }

    fn can_switch_tools(&self, ctx: &egui::Context) -> bool {
        self.note_edit.is_none()
            && self.typed_length.is_empty()
            && self.drawing.other.is_empty()
            && !ctx.text_edit_focused()
            && !super::precision::active(ctx)
            && !self.keys_taken(ctx)
    }

    fn room_label_target(&self) -> bool {
        self.tool == Tool::Modify
            && self.sketch.is_none()
            && (self.selection.is_empty()
                || matches!(self.selection.as_slice(), [id] if matches!(self.session.model.elements.get(*id), Some(Element::Room(_)))))
    }

    fn parameters_key(&self, ctx: &egui::Context) -> bool {
        if !style::dark_focus() || crate::lang::get() != crate::lang::Lang::Russian {
            return false;
        }
        if self.plan_key().is_none() {
            return self.sheet == Sheet::View3D
                && self.tool == Tool::Modify
                && self.sketch.is_none()
                && self.ortho.is_none()
                && matches!(self.selection.as_slice(),[id] if matches!(self.session.model.elements.get(*id),Some(Element::CableCarrier(_))));
        }
        if self.sketch.is_some() {
            return self.focus_floor_draft() && self.tool == Tool::Modify;
        }
        if let Tool::Wall(points) = &self.tool {
            return points.is_empty() && self.plan_level().is_some();
        }
        if self.tool == Tool::Component {
            return self.placing_annotation().is_none() && self.placing().is_some();
        }
        if self.tool != Tool::Modify || self.canvas.moving_room_caption().is_some() {
            return false;
        }
        if self.ortho.is_some() {
            return true;
        }
        let m = &self.session.model;
        if let [id] = self.selection.as_slice() {
            match m.elements.get(*id) {
                Some(e @ (Element::CableCarrier(_) | Element::Wire(_))) => {
                    return m.run_of(*id).is_some_and(|r| r.feeder.is_none()) && m.run_geom(e).is_some();
                }
                Some(Element::Wall(_)) => return !m.is_pinned(*id),
                Some(Element::Beam(_) | Element::Room(_)) => return true,
                Some(Element::Grid(_)) => return matches!(self.sheet, Sheet::Plan(_) | Sheet::Ceiling(_)),
                Some(Element::Floor(_)) => return !self.follows_a_room(&self.selection),
                _ => {}
            }
        }
        let key = Id::new(("focus-parameters-available", self.plan_level(), &self.selection));
        let source = std::sync::Arc::downgrade(m);
        if let Some((cached, available)) = ctx.data(|d| d.get_temp::<(std::sync::Weak<bimcraft_core::model::Model>, bool)>(key))
            && source.ptr_eq(&cached)
        {
            return available;
        }
        let available = if self.selection.is_empty() {
            self.plan_level().is_some_and(|id| {
                let level = m.guid(id);
                m.elements.values().any(|e| matches!(e, Element::Room(r) if r.level == level))
            })
        } else if self.selection.len() > 1 && self.ortho_target().is_some() {
            true
        } else {
            self.selection.iter().all(|id| super::placement::mounting_base(m, *id).is_some())
                || (self.selection.len() == 1 && self.alarm_with_ports(self.selection[0]))
        };
        ctx.data_mut(|d| d.insert_temp(key, (source, available)));
        available
    }

    fn switch_tools(&mut self, ctx: &egui::Context) {
        let params = Id::new("focus-enter-parameters");
        ctx.data_mut(|d| d.remove::<bool>(params));
        if ctx.input(|i| i.key_pressed(egui::Key::F7))
            && style::dark_focus()
            && crate::lang::get() == crate::lang::Lang::Russian
            && self.can_switch_tools(ctx)
            && !ctx.egui_wants_keyboard_input()
            && !egui::Popup::is_any_open(ctx)
            && let Some((_, _, view)) = self.device_jump(ctx)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F7))
        {
            self.jump_to_device(ctx, view);
            return;
        }
        if !ctx.input(|i| i.key_pressed(egui::Key::F6)) || !self.can_switch_tools(ctx) {
            return;
        }
        if self.schedule_navigation(ctx).is_some() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::F6)) {
            ctx.data_mut(|d| d.insert_temp(Id::new(("focus-enter-schedule", self.sheet)), true));
            return;
        }
        let to_params = self.parameters_key(ctx) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::F6));
        if !to_params && !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F6)) {
            return;
        }
        if to_params && self.room_label_target() {
            self.focus_room_labels = true;
        }
        if !to_params && let Some(id) = ctx.memory(|m| m.focused()) {
            if self.focus_room_labels && self.room_label_target() && style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian
            {
                self.focus_room_labels = false;
            }
            ctx.memory_mut(|m| m.surrender_focus(id));
            return;
        }
        if self.focus_layout.navigator == Some(Navigator::Tools) {
            self.focus_layout.navigator = None;
        }
        if ctx.content_rect().width() < 930. && self.docking.shown(crate::dock::Palette::Assistant) {
            self.toggle_assistant();
        }
        let floating = ctx.content_rect().width() < 840.;
        ctx.data_mut(|d| {
            if floating {
                d.insert_temp(Id::new("focus-overlay"), (false, false));
            }
            d.insert_temp(if to_params { params } else { Id::new("focus-enter-tools") }, true);
        });
    }

    pub(crate) fn focus_tabs(&mut self, ui: &mut Ui) {
        self.switch_tools(ui.ctx());
        let p = style::pal();
        Panel::top("focus-tabs").exact_size(44.).frame(Frame::new().fill(p.bar)).show(ui, |ui| {
            let bar = ui.max_rect();
            if self.own_bar() {
                titlebar::drag_area(ui, bar);
                ui.set_max_width((bar.width() - 3. * titlebar::BUTTON_WIDTH).max(1.));
            }
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 0.;
                let room = ui.available_width();
                if room >= 480. {
                    let (rect, _) = ui.allocate_exact_size(vec2(34., 30.), Sense::hover());
                    icons::paint(ui.painter(), Icon::ProjectCube, Rect::from_center_size(rect.center(), vec2(22., 22.)), p.accent_ink);
                    if room >= 840. {
                        ui.strong("BIMCraft");
                        ui.add_space(8.);
                    }
                    let project = if self.session.model.name == "Project" { t("Project") } else { &self.session.model.name };
                    let name = format!("{}{}", project, if self.dirty() { "*" } else { "" });
                    ui.add_sized([room.min(1440.) * 0.13, 30.], egui::Label::new(egui::RichText::new(name).strong()).truncate());
                    ui.separator();
                }
                let search = if room >= 720. { 148. } else { 31. };
                let width = (ui.available_width() - search - 42.).max(64.);
                ScrollArea::horizontal()
                    .id_salt("focus-views")
                    .max_width(width)
                    .auto_shrink([false, true])
                    .animated(false)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.set_max_height(30.);
                        self.view_tabs(ui);
                        let key = ui.id().with("visible-view");
                        let now = (self.front, width);
                        if ui.data(|d| d.get_temp::<(Sheet, f32)>(key)) != Some(now) {
                            if let Some((_, rect)) = self.tab_rects.iter().find(|(view, _)| *view == self.front) {
                                ui.scroll_to_rect(*rect, None);
                            }
                            ui.data_mut(|d| d.insert_temp(key, now));
                        }
                    });
                ui.add_space(3.);
                self.focus_view_list(ui);
                ui.add_space(6.);
                let find = if room >= 720. { crate::find::focus_button(ui, search) } else { button(ui, Icon::Search, "Find", false) };
                if find.clicked() {
                    self.find = Some(String::new());
                }
            });
            if self.own_bar() {
                titlebar::caption_buttons_on(ui, bar, p.text);
            }
        });
        let room = ui.available_width();
        let wrap = room < 824.;
        let height = if wrap { 76. } else { 44. };
        Panel::top("focus-commands").exact_size(height).frame(Frame::new().fill(p.panel)).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(if !wrap && room < 862. { 1. } else { 2. }, 2.);
            let row = |ui: &mut Ui| {
                ui.add_space(6.);
                for (tab, name, icon) in [
                    (Navigator::Browser, "Navigator", Icon::ProjectInfo),
                    (Navigator::Systems, msg!("Systems"), Icon::SystemTree),
                    (Navigator::Sheets, "Sheets", Icon::Sheet),
                    (Navigator::Tools, "All Tools", Icon::Interface),
                    (Navigator::Scripts, msg!("Automation"), Icon::RunScript),
                ] {
                    let active = self.focus_layout.navigator == Some(tab);
                    let response = if room < 1170. {
                        button(ui, icon, name, active)
                    } else {
                        ui.add(egui::Button::selectable(active, t(name)).min_size(vec2(0., 30.)))
                    };
                    if tab == Navigator::Browser
                        && style::dark_focus()
                        && crate::lang::get() == crate::lang::Lang::Russian
                        && ui.input(|i| i.key_pressed(egui::Key::F10))
                        && self.can_switch_tools(ui.ctx())
                        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F10))
                    {
                        response.request_focus();
                    }
                    if response.clicked() {
                        if !active && tab == Navigator::Sheets {
                            Self::pass_panel_focus(&response, PanelFocus::Sheets);
                        }
                        self.focus_layout.navigator = (!active).then_some(tab);
                        if !active && matches!(tab, Navigator::Browser | Navigator::Sheets) {
                            self.browser_tab = if tab == Navigator::Sheets { Tab::Sheets } else { self.focus_layout.browser_tab };
                            if tab == Navigator::Sheets {
                                self.close_network_review();
                            }
                        }
                    }
                }
                ui.separator();
                self.focus_commands(ui);
            };
            if wrap {
                ui.horizontal_wrapped(row);
            } else {
                ui.horizontal_centered(row);
            }
        });
        if self.focus_layout.navigator == Some(Navigator::Scripts) {
            let fraction = if style::dark_focus()
                && crate::lang::get() == crate::lang::Lang::Russian
                && egui::TextStyle::Button.resolve(ui.style()).size > 14.
            {
                0.40
            } else {
                0.32
            };
            let max_height = (ui.available_height() * fraction).max(36.);
            let id = Id::new("focus-automation-height");
            let height = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(max_height).min(max_height);
            let frame = panel();
            let margin = frame.total_margin().sum().y;
            Panel::top("focus-automation").exact_size(height).frame(frame).show(ui, |ui| {
                let rows = ScrollArea::vertical().id_salt("automation-rows").show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| self.focus_scripts(ui));
                });
                let measured = (rows.content_size.y + margin).ceil().clamp(36., max_height);
                if (height - measured).abs() > 0.5 {
                    ui.data_mut(|d| d.insert_temp(id, measured));
                    ui.ctx().request_repaint();
                }
            });
        }
    }

    fn focus_view_list(&mut self, ui: &mut Ui) {
        let menu = button(ui, Icon::Expand, "Views", false);
        let key = menu.id.with("view-filter");
        if menu.clicked() {
            ui.data_mut(|d| d.remove::<String>(key));
        }
        egui::Popup::menu(&menu).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(304.);
            let saved = ui.data(|d| d.get_temp::<String>(key));
            let first = saved.is_none();
            let mut query = saved.unwrap_or_default();
            let label = ui.label(t(msg!("Search open views")));
            let edit = ui.add(egui::TextEdit::singleline(&mut query).desired_width(f32::INFINITY)).labelled_by(label.id);
            if first {
                edit.request_focus();
            }
            let accept = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let filter = query.trim().to_lowercase();
            ui.data_mut(|d| d.insert_temp(key, query));
            ScrollArea::vertical().max_height(300.).show(ui, |ui| {
                let mut found = false;
                for view in self.views.clone() {
                    let title = self.view_title(view);
                    if !title.to_lowercase().contains(&filter) {
                        continue;
                    }
                    if ui.selectable_label(view == self.front, title).clicked() || (accept && !found) {
                        self.open_sheet(view);
                        ui.close();
                        return;
                    }
                    found = true;
                }
                if !found {
                    ui.weak(t(msg!("No matching views")));
                }
            });
        });
    }

    pub(crate) fn focus_dock(&mut self, ui: &mut Ui) {
        self.options_rect = Rect::NOTHING;
        let screen = ui.ctx().content_rect().width();
        if screen < 840. || (screen < 930. && self.docking.shown(crate::dock::Palette::Assistant)) {
            return;
        }
        let width = self.focus_layout.column_width(screen);
        Panel::right("focus-inspector").exact_size(width).resizable(false).frame(Frame::new().fill(style::pal().panel)).show(ui, |ui| {
            let rect = ui.max_rect();
            let mut side = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(6., 8.))));
            side.set_clip_rect(rect);
            self.focus_column(&mut side);
            ui.allocate_rect(rect, Sense::hover());
        });
    }

    pub(crate) fn focus_palettes(&mut self, ui: &mut Ui) {
        self.frame_device_once(ui.ctx());
        self.handle_menu(ui.ctx());
        self.exact_overlay(ui.ctx());
        let ctx = ui.ctx();
        let view = self.view_rect;
        let top = view.top() + 6.;
        let right = view.right() - 7.;
        if let Some(tab) = self.focus_layout.navigator.filter(|tab| !matches!(tab, Navigator::Scripts | Navigator::Tools)) {
            let systems = tab == Navigator::Systems;
            let width = self.focus_layout.navigator_width(view.width());
            let nav = Id::new("focus-navigator");
            let y = top;
            Area::new(nav).fixed_pos(pos2(view.left() + 6., y)).default_size(vec2(290., 480.)).show(ctx, |ui| {
                panel().show(ui, |ui| {
                    ui.set_width(width);
                    ui.set_max_height((view.bottom() - y - 48.).max(120.));
                    ui.horizontal(|ui| {
                        ui.strong(if systems { t(msg!("Engineering systems")) } else { t("Project Browser") });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("×").on_hover_text(t("Close")).clicked() {
                                self.focus_layout.navigator = None;
                            }
                        });
                    });
                    if systems {
                        self.system_directory(ui);
                    } else {
                        self.browser_palette(ui);
                    }
                });
            });
        }
        if ctx.content_rect().width() < 930.0 && self.docking.shown(crate::dock::Palette::Assistant) {
            let width = (view.width() * 0.38).clamp(230.0, 320.0).min(view.width());
            let y = top;
            Area::new(Id::new("focus-chat")).fixed_pos(pos2(right - width, y)).show(ctx, |ui| {
                panel().show(ui, |ui| {
                    ui.set_width((width - 10.0).max(1.0));
                    ui.set_height((view.bottom() - y - 18.0).max(80.0));
                    ui.horizontal(|ui| {
                        ui.strong(t("Assistant"));
                        if ui.small_button(t("Tools")).clicked() {
                            self.toggle_assistant();
                        }
                        if ui.small_button(t("Parameters")).clicked() {
                            self.focus_layout.pinned_parameters = true;
                            self.toggle_assistant();
                        }
                    });
                    self.assistant_palette(ui);
                });
            });
            return;
        }
        if ctx.content_rect().width() < 840. {
            self.floating_tools(ui, view, pos2(right, top));
        }
        self.focus_feedback(ctx, view);
    }

    // Fit the floating editor between the floor grips, including the open-end rings.
    fn floor_panel_space(&self, view: Rect, mut anchor: egui::Pos2, width: f32) -> (egui::Pos2, f32) {
        const CLEARANCE: f32 = 14.;
        const FRAME: f32 = 12.;
        let mut edges = vec![anchor.y - CLEARANCE, view.bottom() - 8. + CLEARANCE];
        for line in self.sketch.iter().flat_map(|sketch| &sketch.lines) {
            for handle in line.curve.handles() {
                let p = self.screen(handle);
                if p.x >= anchor.x - width - CLEARANCE && view.contains(p) {
                    edges.push(p.y);
                }
            }
        }
        edges.sort_unstable_by(f32::total_cmp);
        let mut height = view.height() - 26.;
        if let Some(gap) = edges.windows(2).max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0]))) {
            let available = gap[1] - gap[0] - 2. * CLEARANCE - FRAME;
            if available >= 208. {
                anchor.y = gap[0] + CLEARANCE;
                height = available;
            }
        }
        (anchor, height)
    }

    pub(super) fn focus_inspector_inset(&self, ctx: &egui::Context) -> f32 {
        let screen = ctx.content_rect().width();
        if screen < 840. && style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
            self.focus_layout.column_width(screen) + 7.
        } else {
            0.
        }
    }

    pub(crate) fn plan_reading_area(&self, ctx: &egui::Context) -> Rect {
        let mut area = self.view_rect;
        let id = Id::new("focus-overlay").with(false);
        if style::dark_focus()
            && crate::lang::get() == crate::lang::Lang::Russian
            && ctx.content_rect().width() < 840.
            && let Some(panel) = ctx.memory(|m| m.area_rect(id))
            && ctx.layer_id_at(panel.center()).is_some_and(|layer| layer.id == id)
        {
            area.max.x = panel.left();
        }
        area
    }

    fn floating_tools(&mut self, ui: &Ui, view: Rect, anchor: egui::Pos2) {
        let ctx = ui.ctx();
        let key = Id::new("focus-overlay");
        let previous = ctx.data(|d| d.get_temp::<(bool, bool)>(key));
        let (mut folded, editing) = previous.unwrap_or_default();
        let canvas_press = ctx
            .input(|i| i.pointer.primary_pressed().then(|| i.pointer.interact_pos()).flatten())
            .is_some_and(|p| view.contains(p) && ctx.layer_id_at(p) == Some(ui.layer_id()));
        let unfinished = match self.tool {
            Tool::Component => self.component_offset.is_empty(),
            Tool::Wall(_) => self.options_error().is_some(),
            _ => false,
        };
        let russian_focus = style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian;
        let keep_draft = russian_focus && self.focus_floor_draft() && self.tool == Tool::Modify;
        if canvas_press && !editing && !unfinished && !keep_draft && !egui::Popup::is_any_open(ctx) {
            folded = self.tool != Tool::Modify || self.selection.is_empty();
        }
        if russian_focus {
            // Selection settles after the canvas press. Open once for a new object,
            // so an explicit collapse on the same object still sticks.
            let object = match self.selection.as_slice() {
                [id] if self.tool == Tool::Modify
                    && matches!(
                        self.session.model.elements.get(*id),
                        Some(
                            Element::Component(_)
                                | Element::Wall(_)
                                | Element::Beam(_)
                                | Element::Floor(_)
                                | Element::Grid(_)
                                | Element::CableCarrier(_)
                                | Element::Wire(_)
                        )
                    ) =>
                {
                    Some(self.session.model.guid(*id))
                }
                _ => None,
            };
            let last = key.with("object");
            let previous = ctx.data_mut(|d| {
                let old = d.get_temp::<Option<bimcraft_core::model::Guid>>(last).flatten();
                d.insert_temp(last, object);
                old
            });
            if object.is_some() && object != previous {
                folded = false;
            }
        }
        if self.focus_layout.navigator == Some(Navigator::Tools) || self.focus_room_labels {
            folded = false;
        }
        let width = self.focus_layout.column_width(ctx.content_rect().width()).min(view.width() - 12.).max(1.);
        let (anchor, height) =
            if keep_draft && !folded { self.floor_panel_space(view, anchor, width) } else { (anchor, view.height() - 26.) };
        let mut toggle = false;
        Area::new(key.with(folded)).pivot(Align2::RIGHT_TOP).fixed_pos(anchor).show(ctx, |ui| {
            panel().show(ui, |ui| {
                if !folded {
                    ui.set_width((width - 12.).max(1.));
                    ui.set_max_height(height.max(100.));
                }
                ui.horizontal(|ui| {
                    if folded {
                        toggle = ui.button(t(msg!("Tools"))).clicked();
                        toggle |= button(ui, Icon::Expand, msg!("Expand tools panel"), false).clicked();
                    } else {
                        ui.strong(if keep_draft { "Контур плиты" } else { t(msg!("Tools")) });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            toggle = button(ui, Icon::Minimize, msg!("Collapse tools panel"), false).clicked();
                        });
                    }
                });
                if !folded {
                    self.focus_column(ui);
                }
            });
        });
        if folded && let Some(pos) = ctx.pointer_hover_pos().filter(|p| view.contains(*p) && ctx.layer_id_at(*p) == Some(ui.layer_id())) {
            self.compact_reading(ui, view, pos);
        }
        if toggle {
            if self.focus_layout.navigator == Some(Navigator::Tools) {
                self.focus_layout.navigator = None;
            }
            self.focus_room_labels = false;
            folded = !folded;
            ctx.request_repaint();
        }
        let editing = ctx.egui_wants_keyboard_input();
        ctx.data_mut(|d| d.insert_temp(key, (folded, editing)));
    }

    fn compact_reading(&self, ui: &Ui, view: Rect, pos: egui::Pos2) {
        if self.plan_level().is_none() {
            return;
        }
        let m = &self.session.model;
        let value = match self.tool {
            Tool::Component => {
                let Some((family, ty)) = self.placing() else { return };
                let Some(f) = m.families.get(&family) else { return };
                let base = self.placement_base(f, &ty);
                m.units.parse(&self.component_offset).map(|offset| format!("H {}", super::display_length(m, base + offset)))
            }
            Tool::Wall(_) if self.has_drawing_offset() && self.options_error().is_none() => {
                Some(format!("{} {}", t("Offset:"), super::display_length(m, self.draw_options().offset)))
            }
            // The active segment already shows both heights at its snapped end.
            Tool::Run("wire" | "cablecarrier", Some(_)) if style::dark_focus() && self.canvas.found.get().is_some() => None,
            Tool::Run("wire" | "cablecarrier", _) => m.units.parse(&self.beam_offset).map(|value| {
                if style::dark_focus() {
                    format!("{} · {}", t("Height above level"), super::display_length(m, value))
                } else {
                    format!("Z {}", super::display_length(m, value))
                }
            }),
            _ => None,
        };
        if let Some(value) = value {
            if style::dark_focus() {
                let anchor = self.canvas.found.get().map_or(pos, |snap| self.canvas.screen(snap.at));
                crate::canvas::cursor_tag(&ui.painter_at(view), anchor, crate::canvas::Reading::Parameter, value);
                return;
            }
            let (x, align) = if view.right() - pos.x < 165. { (-14., Align2::RIGHT_TOP) } else { (14., Align2::LEFT_TOP) };
            let y = if view.bottom() - pos.y < 54. { -36. } else { 26. };
            crate::canvas::tag(&ui.painter_at(view), pos + vec2(x, y), align, value);
        }
    }

    fn device_jump(&self, ctx: &egui::Context) -> Option<(Icon, &'static str, DeviceView)> {
        let [id] = self.selection.as_slice() else { return None };
        let m = &self.session.model;
        if self.tool != Tool::Modify
            || self.sketch.is_some()
            || self.note_edit.is_some()
            || !matches!(m.elements.get(*id), Some(Element::Component(_)))
        {
            return None;
        }
        let device = m.guid(*id);
        if self.plan_key().is_some() {
            return Some((Icon::View3D, msg!("Show in 3D"), DeviceView { plan: self.sheet, device, pending: true }));
        }
        if self.sheet == Sheet::View3D
            && let Some(view) = ctx.data(|d| d.get_temp::<DeviceView>(Id::new("focus-device-view")))
            && view.device == device
            && self.views.contains(&view.plan)
        {
            return Some((Icon::Plan, msg!("Return to plan"), view));
        }
        None
    }

    fn jump_to_device(&mut self, ctx: &egui::Context, view: DeviceView) {
        if self.sheet == Sheet::View3D {
            self.open_sheet(view.plan);
        } else {
            ctx.data_mut(|d| d.insert_temp(Id::new("focus-device-view"), view));
            self.toggle_design_view();
        }
    }

    fn frame_device_once(&mut self, ctx: &egui::Context) {
        let key = Id::new("focus-device-view");
        let Some(mut view) = ctx.data(|d| d.get_temp::<DeviceView>(key)) else { return };
        if self.sheet != Sheet::View3D
            || !self.views.contains(&view.plan)
            || !matches!(self.selection.as_slice(), [id] if self.session.model.elements.id(view.device) == Some(*id))
        {
            ctx.data_mut(|d| d.remove::<DeviceView>(key));
            return;
        }
        // The scene and its fitted camera may arrive several frames after switching tabs.
        if view.pending && self.orbit.camera.is_some() {
            let model = self.view_model();
            if self.orbit.scene.as_ref().is_some_and(|(m, _)| std::sync::Arc::ptr_eq(m, &model)) {
                self.frame_current_beside(self.focus_inspector_inset(ctx));
                view.pending = false;
                ctx.data_mut(|d| d.insert_temp(key, view));
                ctx.request_repaint();
            }
        }
    }

    fn focus_column(&mut self, ui: &mut Ui) {
        let large_text =
            style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian && egui::TextStyle::Body.resolve(ui.style()).size > 14.;
        let narrow_device = large_text
            && !self.selection.is_empty()
            && self
                .selection
                .iter()
                .all(|id| matches!(self.session.model.elements.get(*id), Some(bimcraft_core::model::Element::Component(_))));

        let narrow_wall = large_text
            && (matches!(self.tool, Tool::Wall(_))
                || matches!(self.selection.as_slice(), [id] if matches!(self.session.model.elements.get(*id), Some(bimcraft_core::model::Element::Wall(_)))));
        let narrow_route = large_text
            && (matches!(self.tool, Tool::Run("wire" | "cablecarrier", _))
                || self
                    .selection
                    .first()
                    .is_some_and(|id| matches!(self.session.model.elements.get(*id), Some(Element::Wire(_) | Element::CableCarrier(_)))));
        let narrow_grid = large_text && self.selected_grids();
        let narrow_labels = large_text && self.focus_room_labels;
        let narrow_structure = large_text
            && matches!(self.selection.as_slice(), [id] if matches!(self.session.model.elements.get(*id), Some(Element::Beam(_) | Element::Floor(_))));
        let all_tools = self.focus_layout.navigator == Some(Navigator::Tools);
        let tools_limit = (ui.available_height() * 0.52).clamp(62., 360.);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(2., 3.);
            if all_tools {
                ui.strong(t(msg!("Tools")));
                ui.set_height(tools_limit);
                crate::ribbon::with_all_tools(|| self.tool_column(ui));
            } else {
                ui.spacing_mut().item_spacing = vec2(6., 2.);
                let width = ((ui.available_width() - 40.) / 5.).floor().clamp(28., 60.);
                ui.spacing_mut().interact_size.x = width;
                let inset = ((ui.available_width() - (5. * width + 24.)) / 2.).max(0.);
                let height = ui.available_height();
                let large_fields = narrow_route
                    || narrow_labels
                    || narrow_grid
                    || narrow_device
                    || narrow_wall
                    || narrow_structure
                    || (large_text && (matches!(self.sheet, Sheet::Paper(_)) || self.tool == Tool::Component));
                let compact = height < 350.
                    || (height < 474. && self.focus_parameters_visible() && !self.focus_device_choices)
                    || (large_fields && height < 680.);
                let limit = if narrow_route
                    || (large_text && matches!(self.sheet, Sheet::Paper(_)) && self.tool == Tool::Modify)
                    || narrow_structure
                    || (narrow_device && self.selection.len() > 1)
                    || (narrow_wall && matches!(self.tool, Tool::Wall(_)))
                {
                    102.
                } else {
                    138.
                };
                let mut grid = |ui: &mut Ui| {
                    ui.horizontal_top(|ui| {
                        ui.add_space(inset);
                        ui.vertical(|ui| self.focus_grid(ui, compact));
                    });
                };
                if compact {
                    ScrollArea::vertical().id_salt("compact-tools").max_height((height - 104.).clamp(64., limit)).show(ui, grid);
                } else {
                    grid(ui);
                }
            }
        });
        ui.separator();
        self.options_rect = ui.available_rect_before_wrap();
        if self.tool == Tool::Modify && self.specification_return.is_some() && matches!(self.sheet, Sheet::Plan(_)) {
            self.specification_return_button(ui);
        }
        if self.tool == Tool::Modify && self.print_return.is_some() {
            self.print_return_button(ui);
        }
        if matches!(self.sheet, Sheet::Paper(_)) && self.tool == Tool::Modify {
            if self.sheet_review(ui) {
                return;
            }
        } else if self.tool == Tool::Modify {
            self.mark_review(ui);
        }
        if matches!(self.sheet, Sheet::Paper(_))
            && self.tool == Tool::Modify
            && style::dark_focus()
            && crate::lang::get() == crate::lang::Lang::Russian
            && self.placing_paper_detail(ui)
        {
            return;
        }
        if !self.focus_parameters_visible() {
            if let Sheet::Paper(id) = self.sheet
                && style::dark_focus()
                && crate::lang::get() == crate::lang::Lang::Russian
            {
                self.paper_fields(ui, id);
                return;
            }
            ui.strong(t("View"));
            ui.add(egui::Label::new(self.view_title(self.sheet)).truncate());
            if let Some(view) = self.graphic_view()
                && self.sheet != Sheet::View3D
            {
                ui.horizontal_wrapped(|ui| self.scale_and_detail(ui, &view));
            }
            return;
        }
        let controls = !self.selection.is_empty()
            && self.note_edit.is_none()
            && self.sketch.is_none()
            && !self.focus_zone_draft()
            && matches!(self.tool, Tool::Modify | Tool::Move(_) | Tool::Copy(_) | Tool::Rotate { .. });
        let compact_wall =
            matches!(self.tool, Tool::Wall(_)) && self.selection.is_empty() && (narrow_wall || self.options_rect.height() < 310.);
        let floating_floor = self.focus_floor_draft()
            && self.tool == Tool::Modify
            && style::dark_focus()
            && crate::lang::get() == crate::lang::Lang::Russian
            && ui.ctx().content_rect().width() < 840.;
        if !compact_wall && !floating_floor {
            self.focus_parameter_header(ui, controls);
        }
        // Keep the inner face of the wall strip clickable even when the inspector scrolls.
        if matches!(self.tool, Tool::Wall(_)) {
            ui.spacing_mut().scroll.floating = false;
        }
        let width = ui.available_width();
        let fixed_width = narrow_route
            || narrow_labels
            || narrow_grid
            || narrow_structure
            || narrow_device
            || (narrow_wall && !matches!(self.tool, Tool::Wall(_)));
        ScrollArea::new([fixed_width, true])
            .id_salt(("focus-fields", self.focus_zone_draft(), self.ortho.is_some(), floating_floor, narrow_labels))
            .max_height(ui.available_height().max(48.))
            .show(ui, |ui| {
                if fixed_width {
                    ui.set_width(width);
                }
                if self.focus_room_labels {
                    self.room_label_settings(ui);
                    ui.separator();
                }
                if self.focus_zone_draft() {
                    self.focus_zone_parameters(ui);
                    return;
                }
                if self.focus_floor_draft() {
                    ui.horizontal(|ui| {
                        let apply = ui.button(t("Apply"));
                        Self::enter_parameters(&apply);
                        if apply.clicked() {
                            if style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
                                apply.surrender_focus();
                            }
                            self.finish_sketch();
                        }
                        if ui.button(t("Cancel")).clicked() {
                            self.cancel_sketch();
                        }
                    });
                    if self.tool == Tool::Modify {
                        if !floating_floor || !self.inline_floor_error() {
                            ui.label(t(msg!("Drag a vertex or select an edge.")));
                        }
                        if self.inline_floor_error() {
                            let margin = Frame::popup(ui.style()).total_margin().sum().x;
                            self.warning_card(ui, (ui.available_width() - margin).max(1.));
                        }
                        return;
                    }
                }
                let bypass = narrow_route && self.ortho.as_ref().is_some_and(|edit| edit.bypass);
                if controls {
                    self.schedule_members(ui);
                    if !bypass {
                        self.selection_constraints(ui, narrow_grid);
                    }
                }
                if self.tool != Tool::Modify || self.note_edit.is_some() {
                    let target = self
                        .target()
                        .or_else(|| (self.tool == Tool::SketchPick && self.sketch.is_some()).then_some(crate::draw::Target::Sketch));
                    let placing_wall = target == Some(crate::draw::Target::Wall)
                        && self.plan_level().is_some()
                        && self.sketch.is_none()
                        && self.note_edit.is_none();
                    if let Some(target) = target {
                        self.focus_draw_methods(ui, target, placing_wall);
                    }
                    if matches!(self.tool, Tool::Run("wire", _)) {
                        ui.checkbox(&mut self.auto_ports, t(msg!("Automatic routing")));
                    }
                    if self.tool == Tool::Component
                        && self.placing_annotation().is_none()
                        && self.sketch.is_none()
                        && self.note_edit.is_none()
                    {
                        self.device_options(ui);
                    } else if placing_wall {
                        // Shape parameters stay next to their methods at every panel height.
                        Self::wall_grid(ui, "focus-wall-shape").show(ui, |ui| self.shape_options(ui));
                        if self.selection.is_empty() {
                            if compact_wall {
                                self.focus_wall_fields(ui);
                                self.focus_wall_card(ui);
                            } else {
                                self.focus_wall_card(ui);
                                self.focus_wall_fields(ui);
                            }
                            self.exact_button(ui);
                            return;
                        }
                        self.focus_wall_fields(ui);
                    } else if !self.spatial_controls(ui) {
                        self.options(ui);
                    }
                    self.exact_button(ui);
                    ui.separator();
                }
                self.focus_parameters(ui);
                if controls && bypass {
                    self.selection_constraints(ui, narrow_grid);
                }
            });
    }

    fn focus_parameter_header(&mut self, ui: &mut Ui, controls: bool) {
        ui.horizontal(|ui| {
            if !controls {
                ui.strong(if self.focus_floor_draft() { t("Edit Boundary") } else { t(msg!("Parameters")) });
                if matches!(self.tool, Tool::Wall(_)) {
                    ui.label(t("Place Wall"));
                }
            }
            let title = if let [id] = self.selection.as_slice() {
                self.session.model.elements.get(*id).map(|e| match e {
                    bimcraft_core::model::Element::Text(_) if self.focus_sheet_note(*id) => "Надпись".to_owned(),
                    Element::Floor(_) if style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian && ui.available_width() < 260. => "Плита".to_owned(),
                    bimcraft_core::model::Element::Grid(g) => format!("{} {}", t("Grid"), g.name),
                    bimcraft_core::model::Element::Component(c) => {
                        let name = super::symbols::starter(&self.session.model, &c.family).map_or(c.family.as_str(), |d| t(d.family));
                        ["Mark", "Марка"]
                            .iter()
                            .find_map(|field| c.params.get(*field)?.as_str().map(str::trim).filter(|mark| !mark.is_empty()))
                            .or_else(|| {
                                if !style::dark_focus() || crate::lang::get() != crate::lang::Lang::Russian {
                                    return None;
                                }
                                let model = &self.session.model;
                                let guid = model.guid(*id);
                                model.passages.iter().find(|p| p.opening == Some(guid)).map(|p| p.mark.as_str())
                            })
                            .unwrap_or(name)
                            .to_owned()
                    }
                    _ => crate::lang::category(e.category(), false).to_string(),
                })
            } else {
                (!self.selection.is_empty()).then(|| format!("{} · {}", t(msg!("Selection")), self.selection.len()))
            };
            if controls {
                let title = title.unwrap_or_else(|| t("Parameters").to_owned());
                let jump = self.device_jump(ui.ctx());
                let floor = self.tool == Tool::Modify
                    && self.plan_key().is_some()
                    && matches!(self.selection.as_slice(), [id] if matches!(self.session.model.elements.get(*id), Some(bimcraft_core::model::Element::Floor(_))));
                let count = if jump.is_some() || floor { 4. } else { 3. };
                let width = (ui.available_width() - count * (31. + ui.spacing().item_spacing.x)).max(1.);
                ui.allocate_ui_with_layout(vec2(width, 30.), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.set_min_width(width);
                    ui.add(egui::Label::new(egui::RichText::new(&title).size(16.).strong()).truncate()).on_hover_text(title);
                });
                if floor {
                    let reason = msg!("Its outline is its room's: disconnect it in Properties to sketch it");
                    let edit = ui
                        .add_enabled_ui(!self.follows_a_room(&self.selection), |ui| {
                            icon_target(ui, Icon::Line, "Edit Boundary", false, vec2(31., 30.))
                        })
                        .inner;
                    let edit = button_hint(ui, edit, "Edit Boundary").on_disabled_hover_text(format!("{} · {}", t("Edit Boundary"), t(reason)));
                    Self::enter_parameters(&edit);
                    if edit.clicked() {
                        if style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
                            edit.surrender_focus();
                        }
                        self.edit_boundary();
                    }
                }
                if let Some((icon, label, view)) = jump
                    && button(ui, icon, label, false).clicked()
                {
                    self.jump_to_device(ui.ctx(), view);
                }
                for (icon, label) in [(Icon::Move, "Move"), (Icon::Copy, "Copy"), (Icon::Rotate, "Rotate")] {
                    if button(ui, icon, label, false).clicked() {
                        self.execute_shortcut_action(label);
                    }
                }
            } else if let Some(title) = title {
                ui.add(egui::Label::new(&title).truncate()).on_hover_text(title);
            }
        });
    }

    fn focus_parameters_visible(&self) -> bool {
        self.focus_layout.pinned_parameters
            || self.focus_room_labels
            || self.sketch.is_some()
            || !self.selection.is_empty()
            || self.tool != Tool::Modify
            || self.note_edit.is_some()
    }

    fn focus_step(&self) -> &str {
        if style::dark_focus() && self.plan_key().is_some() && self.sketch.is_none() && self.port_pick.is_none() && self.note_edit.is_none()
        {
            match self.tool {
                Tool::Modify if self.dimension_refs_edit.is_none() && !self.picking_pattern_lines() => {
                    return t(msg!("Click to select. Tab cycles targets. Ctrl adds, Shift removes. Drag to box-select or move."));
                }
                Tool::Grid(None) => return t(msg!("Pick the start of the grid axis.")),
                Tool::Grid(Some(_)) => return t(msg!("Pick the end of the grid axis.")),
                Tool::Run("beam", None) if !self.run_vertical => return t(msg!("Pick the start of the beam.")),
                Tool::Run("beam", Some(_)) if !self.run_vertical => return t(msg!("Pick the end of the beam. Esc ends the chain.")),
                Tool::Column | Tool::Stand("structuralcolumn") => return t(msg!("Pick the insertion point of the column.")),
                _ => {}
            }
        }
        match (&self.tool, self.run_vertical) {
            (Tool::Run("wire", None), false) => t(msg!("Pick a device port or the start of the route")),
            (Tool::Run("wire", Some(_)), false) if self.auto_ports && self.wire_start_connection.is_some() => {
                t(msg!("Pick the destination device port"))
            }
            (Tool::Run("wire", Some(_)), false) => t(msg!("Pick the next route point or a destination port")),
            (Tool::Run("cablecarrier", None), false) => t(msg!("Pick the start of the cable carrier")),
            (Tool::Run("cablecarrier", Some(_)), false) => t(msg!("Pick the end of the cable carrier segment")),
            (Tool::Component, _) if self.sketch.is_none() => t(self.prompt()),
            (Tool::Wall(_) | Tool::Door | Tool::Window | Tool::Room, _) if self.plan_key().is_some() => t(self.prompt()),
            (Tool::Modify, _) if self.plan_key().is_some() && self.sketch.is_none() && self.port_pick.is_none() => t(self.prompt()),
            _ => "",
        }
    }

    pub(crate) fn focus_status_bar(&self, ui: &mut Ui) {
        let p = style::pal();
        let frame = Frame::new().fill(p.panel).inner_margin(Margin::symmetric(12, 0));
        Panel::bottom("focus-status").exact_size(40.).frame(frame).show(ui, |ui| {
            let exact = self.exact_available() && super::precision::active(ui.ctx());
            let typing = !self.typed_length.is_empty() || !self.drawing.other.is_empty();
            let dark = style::dark_focus();
            let keyboard = ui.ctx().egui_wants_keyboard_input();
            let switch = self.can_switch_tools(ui.ctx());
            let editing = |name| {
                dark && self.tool == Tool::Modify
                    && ui.ctx().text_edit_focused()
                    && crate::lang::get() == crate::lang::Lang::Russian
                    && ui.memory(|m| m.focused()).is_some_and(|id| ui.data(|d| d.get_temp::<Id>(Id::new(name))) == Some(id))
            };
            let schedule = self.schedule_navigation(ui.ctx()).filter(|_| switch);
            let jump = dark
                && crate::lang::get() == crate::lang::Lang::Russian
                && !keyboard
                && switch
                && !egui::Popup::is_any_open(ui.ctx())
                && self.canvas.pick_position().is_none()
                && self.device_jump(ui.ctx()).is_some();
            let extension = if dark && keyboard && switch && crate::lang::get() == crate::lang::Lang::Russian {
                ui.data(|d| d.get_temp::<(Id, String)>(Id::new("focus-extension-hint"))).filter(|(id, _)| ui.memory(|m| m.has_focus(*id)))
            } else {
                None
            };
            let wall_methods = matches!(self.tool, Tool::Wall(_));
            let parameter_keys = (!keyboard || wall_methods) && switch && self.parameters_key(ui.ctx());
            let compact_keys = parameter_keys && ui.available_width() < 820. && egui::TextStyle::Body.resolve(ui.style()).size > 14.;
            let candidate;
            let step = if dark && self.low_voltage_appearance.is_some() && crate::lang::get() == crate::lang::Lang::Russian {
                if egui::Popup::is_any_open(ui.ctx()) {
                    "Esc — закрыть палитру или список"
                } else {
                    "Tab — выбор · Enter — открыть · Esc — закрыть"
                }
            } else if exact {
                t("Precise input")
            } else if typing && !self.typed_length.is_empty() {
                &self.typed_length
            } else if dark
                && crate::lang::get() == crate::lang::Lang::Russian
                && let Some(id) = self.canvas.moving_room_caption()
                && let Some(Element::Room(room)) = self.session.model.elements.get(id)
            {
                candidate = format!("Перенос подписи · Помещение {}", room.number);
                &candidate
            } else if let Some((_, ref hint)) = extension {
                hint
            } else if dark
                && self.ortho.is_some()
                && ui.ctx().text_edit_focused()
                && crate::lang::get() == crate::lang::Lang::Russian
                && let Some((id, axis)) = ui.data(|d| d.get_temp::<(Id, &'static str)>(Id::new("focus-shift-axis")))
                && ui.memory(|m| m.has_focus(id))
            {
                candidate = format!("Сдвиг по {axis}, мм · Tab — дальше");
                &candidate
            } else if editing("focus-clearance") && self.ortho.is_some() {
                "Зазор, мм · Tab — дальше"
            } else if editing("focus-pitch") {
                "Шаг опор, мм · Только этот участок"
            } else if editing("focus-reach") {
                "Вылет опоры, мм · Только этот участок"
            } else if dark && self.ortho.as_ref().is_some_and(|e| e.bypass) && crate::lang::get() == crate::lang::Lang::Russian {
                "Обход · Esc — отменить"
            } else if editing("focus-angle-editor") {
                "Шаг угла · от 1° до 180°"
            } else if editing("focus-length-editor") {
                "Enter — применить · Esc — отменить"
            } else if matches!(schedule, Some((Some(_), 1))) && keyboard {
                "Enter — показать на плане"
            } else if let Some((Some(row), count)) = schedule
                && keyboard
            {
                candidate = format!("Строка {row}/{count} · ↑ ↓ · Enter — на плане");
                &candidate
            } else if schedule.is_some() && !keyboard {
                "Shift+F6 · К строкам ведомости"
            } else if jump && self.sheet == Sheet::View3D {
                "F7 · Вернуться на план"
            } else if dark
                && keyboard
                && switch
                && let Some((panel, id)) = Self::panel_command(ui.ctx())
                && ui.memory(|m| m.has_focus(id))
            {
                match panel {
                    PanelFocus::Line => "Enter — к объекту · Esc — закрыть расчёт",
                    PanelFocus::Nodes => "Enter — открыть узел · Esc — закрыть",
                    _ => "Tab — вкладки · Enter — выбрать · Esc — закрыть",
                }
            } else if compact_keys && keyboard && wall_methods {
                "Tab · Enter — выбрать"
            } else if dark && keyboard && switch {
                if crate::lang::get() == crate::lang::Lang::Russian
                    && ui.available_width() < 820.
                    && egui::TextStyle::Body.resolve(ui.style()).size > 14.
                {
                    "Tab или стрелки · Enter — выбрать"
                } else {
                    t(msg!("Use Tab or arrows to move between controls. Enter activates the selection."))
                }
            } else if self.tool == Tool::Modify
                && self.plan_key().is_some()
                && self.sketch.is_none()
                && self.port_pick.is_none()
                && self.note_edit.is_none()
                && !ui.ctx().egui_wants_keyboard_input()
                && let Some((id, index, count)) = self.canvas.pick_position()
                && let Some(element) = self.session.model.elements.get(id)
            {
                let category = crate::lang::category(element.category(), false);
                candidate = match element {
                    bimcraft_core::model::Element::Room(room) => {
                        format!("Tab  {index}/{count} · {category} {} · №{id} · {}", room.number, room.name)
                    }
                    _ => format!("Tab  {index}/{count} · {category} №{id}"),
                };
                &candidate
            } else if dark
                && !keyboard
                && !self.run_vertical
                && crate::lang::get() == crate::lang::Lang::Russian
                && matches!(self.tool, Tool::Run("wire", _))
                && ui.available_width() < 820.
                && egui::TextStyle::Body.resolve(ui.style()).size > 14.
            {
                if matches!(self.tool, Tool::Run(_, None)) {
                    "Укажите клемму или начало трассы"
                } else if self.auto_ports && self.wire_start_connection.is_some() {
                    "Укажите конечную клемму"
                } else {
                    "Укажите точку или клемму"
                }
            } else if dark && !keyboard && self.door_hand_hint() && ui.available_width() >= 510. {
                "Укажите место двери на стене. Пробел — сторона петель."
            } else if compact_keys
                && self.tool == Tool::Component
                && self.prompt() == "Click where the component goes; Space turns it a quarter turn."
            {
                "Укажите место · Пробел — 90°"
            } else if dark && self.ortho.as_ref().is_some_and(|e| !e.bypass) && crate::lang::get() == crate::lang::Lang::Russian {
                if ui.ctx().text_edit_focused() {
                    "Сдвиг в мм · Tab — дальше"
                } else {
                    "Сдвиг · Esc — отменить"
                }
            } else if parameter_keys && self.focus_floor_draft() {
                "Контур плиты"
            } else if compact_keys && self.tool == Tool::Modify {
                "Tab — перебор"
            } else if dark
                && !keyboard
                && self.tool == Tool::Modify
                && self.plan_key().is_some()
                && self.sketch.is_none()
                && self.selection.len() > 1
                && switch
                && crate::lang::get() == crate::lang::Lang::Russian
                && ui.available_width() < 820.
                && egui::TextStyle::Body.resolve(ui.style()).size > 14.
            {
                "Ctrl — добавить · Shift — исключить"
            } else {
                self.focus_step()
            };
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.available_width() >= 820. || step.is_empty() {
                    let mut name = self.view_display_name(self.sheet);
                    if let Some(key) = self.plan_key() {
                        let model = &self.session.model;
                        let scale = model.units.scale(bimcraft_core::graphics::scale_of(model, key));
                        name = format!("{name}  ·  {scale}");
                    }
                    let width = ui.available_width() * 0.26;
                    ui.add_sized([width, 32.], egui::Label::new(egui::RichText::new(name).color(p.muted)).truncate());
                }
                if (keyboard
                    || self.tool == Tool::Modify && self.canvas.pick_position().is_none() && self.canvas.moving_room_caption().is_none())
                    && ui.available_width() >= 510.
                    && switch
                {
                    ui.label(format!("F6 · {}", if keyboard { t("View") } else { t("Tools") }));
                }
                if jump && self.sheet != Sheet::View3D && ui.available_width() >= 430. {
                    ui.add_space(12.);
                    ui.label("F7 · 3D");
                    ui.add_space(12.);
                }
                let parameter_width = if jump && compact_keys { 360. } else { 405. };
                if parameter_keys && self.canvas.pick_position().is_none() && ui.available_width() >= parameter_width {
                    ui.label(if self.room_label_target() { "Shift+F6 · Подписи" } else { "Shift+F6 · Параметры" });
                }
                if exact || typing {
                    ui.label(format!("Enter · {}    Esc · {}", t("Apply"), t("Cancel")));
                } else if matches!(self.tool, Tool::Run("wire" | "cablecarrier", _) | Tool::Component)
                    && !step.is_empty()
                    && !ui.ctx().egui_wants_keyboard_input()
                {
                    ui.label(format!("Esc · {}", t("Cancel")));
                    if self.exact_available() {
                        ui.label(format!("Tab · {}", t("Precise input")));
                    }
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let color = if self.tool == Tool::Modify { p.muted } else { p.accent_ink };
                    if dark && !step.is_empty() {
                        // Wrap within the fixed bar. A large font must never push the plan upwards.
                        let font = egui::TextStyle::Body.resolve(ui.style());
                        let mut job = egui::text::LayoutJob::simple(step.to_owned(), font, color, ui.available_width());
                        job.wrap.max_rows = if 2. * ui.text_style_height(&egui::TextStyle::Body) <= ui.available_height() { 2 } else { 1 };
                        ui.add(egui::Label::new(job).wrap());
                    } else {
                        ui.add(egui::Label::new(egui::RichText::new(step).color(color)).truncate());
                    }
                });
            });
        });
    }

    fn focus_feedback(&self, ctx: &egui::Context, view: Rect) {
        let port = self
            .wire_start_connection
            .and_then(|(owner, _)| self.wire_ports.get(&owner))
            .and_then(|id| self.session.model.elements.get(*id));
        let port = match port {
            Some(super::Element::ElectricalTerminal(port)) if matches!(self.tool, Tool::Run("wire", Some(_))) => Some(port),
            _ => None,
        };
        let tip = if self.plan_key().is_none() && self.sheet != Sheet::View3D { self.focus_step() } else { "" };
        if port.is_none() && tip.is_empty() {
            return;
        }
        Area::new(Id::new("focus-feedback")).pivot(Align2::LEFT_BOTTOM).fixed_pos(view.left_bottom() + vec2(6.0, -5.0)).show(ctx, |ui| {
            panel().show(ui, |ui| {
                ui.set_max_width((view.width() - if ctx.content_rect().width() < 840. { 300. } else { 16. }).clamp(120., 680.));
                if let Some(port) = port {
                    ui.strong(format!("{} · {}", super::pick::system_label(&port.system), port.name));
                }
                if !tip.is_empty() {
                    ui.label(format!("{tip} · Esc"));
                }
            });
        });
    }

    fn focus_commands(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if button(ui, Icon::Undo, "Undo", false).clicked() {
            if self.focus_zone_draft() || self.focus_floor_draft() {
                self.unsketch();
            } else {
                self.run("undo", json!({}));
            }
        }
        if ui
            .add_enabled_ui(!self.focus_zone_draft() && !self.focus_floor_draft(), |ui| button(ui, Icon::Redo, "Redo", false))
            .inner
            .clicked()
        {
            self.run("redo", json!({}));
        }
        ui.separator();
        egui::Popup::menu(&button(ui, Icon::NewFile, "File", false)).show(|ui| self.file_menu(ui, &ctx));
        if button(ui, Icon::Open, "Open", false).clicked() {
            self.guard(Pending::Open, &ctx);
        }
        if button(ui, Icon::Save, "Save", false).clicked() {
            self.save(&ctx, None);
        }
        if button(ui, Icon::ExportFile, "Export", false).clicked() {
            self.open_export(None);
        }
        if button(ui, Icon::Schedule, "Print Sets", false).clicked() {
            self.open_print_sets(None);
        }
        ui.separator();
        if button(
            ui,
            if self.sheet == Sheet::View3D { Icon::Plan } else { Icon::View3D },
            if self.sheet == Sheet::View3D { "Switch to 2D" } else { "Switch to 3D" },
            false,
        )
        .clicked()
        {
            self.toggle_design_view();
        }
        if button(ui, Icon::Tag, msg!("Room labels"), self.focus_room_labels).clicked() {
            self.focus_room_labels = !self.focus_room_labels;
            if self.focus_room_labels && ctx.content_rect().width() < 930. && self.docking.shown(crate::dock::Palette::Assistant) {
                self.toggle_assistant();
            }
        }
        let active = self.temporary().is_some_and(|t| t.fade_architecture);
        if command_slot(ui, self.sheet == Sheet::View3D, Icon::Reveal, msg!("Fade architecture"), active, msg!("Available in 3D only")) {
            self.temporary.entry(self.sheet).or_default().fade_architecture = !active;
        }
        if command_slot(
            ui,
            self.temporary().is_some(),
            Icon::TempHide,
            msg!("Restore view"),
            self.temporary().is_some(),
            msg!("No temporary changes in this view"),
        ) {
            self.temp_reset();
        }
        self.recall_selection(ui);
        if button(ui, Icon::Fit, "Zoom to Fit", false).clicked() {
            self.fit();
        }
        ui.separator();
        let shown = self.focus_layout.pinned_parameters;
        if button(ui, Icon::Properties, "Properties", shown).clicked() {
            self.focus_layout.pinned_parameters = !shown;
        }
        if button(ui, Icon::Cabling, msg!("SKS Cable Journal"), false).clicked() {
            self.open_sks_reports(None);
        }
        if button(ui, Icon::TagAll, msg!("Equipment Marking"), false).clicked() {
            self.open_equipment_marking();
        }
        if button(ui, Icon::Code, "Plugins", false).clicked() {
            self.plugins_dialog = true;
        }
        if button(ui, Icon::Ai, "Assistant", self.docking.shown(crate::dock::Palette::Assistant)).clicked() {
            self.toggle_assistant();
        }
        if button(ui, Icon::Settings, "Settings", false).clicked() {
            self.settings_page = Some(settings::Page::Interface);
        }
    }

    fn room_label_settings(&mut self, ui: &mut Ui) {
        use bimcraft_core::low_voltage::systems::RoomLabel;
        let labels = self.session.model.low_voltage_graphics.room_labels;
        ui.strong(t(msg!("Room labels")));
        for (key, view, active) in
            [("plan", msg!("Floor plan"), labels.plan), ("model_3d", "3D", labels.model_3d), ("sheet", msg!("Drawing sheet"), labels.sheet)]
        {
            let mut return_to_view = false;
            let section = ui.collapsing(t(view), |ui| {
                for (mode, title) in [
                    (RoomLabel::Number, msg!("Number only")),
                    (RoomLabel::NumberArea, msg!("Number and area")),
                    (RoomLabel::NumberName, msg!("Number and name")),
                    (RoomLabel::Full, msg!("Name, number and area")),
                    (RoomLabel::Hidden, msg!("Hide room label")),
                ] {
                    let choice = ui.selectable_label(mode == active, t(title));
                    if choice.clicked() {
                        return_to_view = choice.has_focus() && style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian;
                        self.run("low_voltage_graphics", json!({"room_labels":{(key):mode}}));
                        ui.close();
                    }
                }
            });
            if return_to_view {
                section.header_response.request_focus();
            }
            if key == "plan" && self.room_label_target() {
                Self::enter_parameters(&section.header_response);
            }
        }
    }

    fn focus_scripts(&mut self, ui: &mut Ui) {
        if ui.button(t("Run Script")).clicked() {
            self.open_run_script();
        }
        if ui.button(t("Plugins")).clicked() {
            self.plugins_dialog = true;
        }
        if self.session.has_detector_planner() {
            if ui.button(t("Lay Detectors")).clicked() {
                self.open_detector_dialog(false);
            }
            if ui.button(t("Adapt Devices")).clicked() {
                self.open_detector_dialog(true);
            }
        }
        if ui.button(t("Route Line")).clicked() {
            self.open_line_route(None);
        }
        if ui.button(t("Carrier Layout")).clicked() {
            self.open_carrier_layout();
        }
        let mut launch = None;
        for tab in &self.plugin_tabs {
            for panel in &tab.panels {
                for cmd in &panel.commands {
                    if ui.button(&cmd.label).on_hover_text(&panel.name).clicked() {
                        launch = Some((cmd.id.clone(), cmd.label.clone()));
                    }
                }
            }
        }
        if let Some((id, label)) = launch {
            self.focus_layout.navigator = None;
            self.run_plugin_function(&id, label, ui.ctx());
        }
    }

    fn selection_constraints(&mut self, ui: &mut Ui, narrow_grid: bool) {
        if matches!(self.sheet, Sheet::Plan(_) | Sheet::Ceiling(_)) {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().button_padding.x = 3.;
                ui.spacing_mut().item_spacing.x = 3.;
                if narrow_grid {
                    ui.spacing_mut().interact_size.y = ui.text_style_height(&egui::TextStyle::Body) + 8.;
                }
                if ui.toggle_value(&mut self.constrain, t(msg!("Ortho"))).on_hover_text(t(msg!("Move along X or Y (Shift)"))).changed() {
                    self.angled_move = false;
                }
                if ui.toggle_value(&mut self.angled_move, t(msg!("Move at angle"))).changed() {
                    self.constrain = false;
                }

                if narrow_grid {
                    ui.end_row();
                    ui.weak(t("Angle steps"));
                }
                let axis =
                    matches!(self.selection.as_slice(), [id] if matches!(self.session.model.elements.get(*id), Some(Element::Grid(_))));
                // DragValue selects its text only if focus is already set when it renders.
                let entering =
                    axis && ui.is_enabled() && ui.data_mut(|d| d.remove_temp::<bool>(Id::new("focus-enter-parameters"))).is_some();
                if entering {
                    let id = ui.next_auto_id();
                    ui.memory_mut(|m| m.request_focus(id));
                }
                let step = ui
                    .add(egui::DragValue::new(&mut self.move_angle_deg).speed(1.).range(1.0..=180.0).suffix("°"))
                    .on_hover_text(t("Angle steps"));
                if entering {
                    step.scroll_to_me(None);
                }
                if axis && step.has_focus() && style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
                    ui.data_mut(|d| d.insert_temp(Id::new("focus-angle-editor"), step.id));
                }
                if step.changed() {
                    self.angled_move = true;
                    self.constrain = false;
                }
            });
        }
        ui.separator();
    }

    fn wall_grid(ui: &Ui, id: &str) -> egui::Grid {
        egui::Grid::new(id)
            .num_columns(2)
            .min_col_width((ui.available_width() - 138.).clamp(70., 118.))
            .max_col_width(130.)
            .min_row_height(28.)
            .spacing(vec2(8., 4.))
    }

    fn focus_wall_fields(&mut self, ui: &mut Ui) {
        let Some(level) = self.plan_level() else { return };
        self.wall_location_options(ui);
        let m = self.session.model.clone();
        if style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian && egui::TextStyle::Body.resolve(ui.style()).size > 14. {
            if crate::height_selector(ui, &m, level, &mut self.wall_top, "wall-top").is_some() {
                let label = ui.label(t("Unconnected Height"));
                ui.add(egui::TextEdit::singleline(&mut self.wall_height).desired_width(ui.available_width()).hint_text(m.units.name()))
                    .labelled_by(label.id);
            }
            return;
        }
        ui.scope(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            Self::wall_grid(ui, "focus-wall-fields").show(ui, |ui| {
                let free = crate::height_selector(ui, &m, level, &mut self.wall_top, "wall-top").is_some();
                ui.end_row();
                if free {
                    let label = ui.label(t("Unconnected Height"));
                    ui.add(egui::TextEdit::singleline(&mut self.wall_height).desired_width(130.).hint_text(m.units.name()))
                        .labelled_by(label.id);
                    ui.end_row();
                }
            });
        });
    }

    fn focus_draw_methods(&mut self, ui: &mut Ui, target: crate::draw::Target, placing_wall: bool) {
        use crate::draw::{Target, icon, shapes_for};
        if !matches!(self.tool, Tool::Wall(_)) {
            ui.strong(t(msg!("Draw")));
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6., 2.);
            ui.spacing_mut().interact_size.x = ((ui.available_width() - 24.) / 5.).floor().clamp(28., 60.);
            for s in shapes_for(target) {
                let active = self.shape() == s && self.tool != Tool::SketchPick;
                let method = palette_button(ui, icon(s), s.label(), active);
                if placing_wall && active {
                    Self::enter_parameters(&method);
                }
                if method.clicked() {
                    self.set_shape(target, s);
                    if placing_wall && method.has_focus() && self.parameters_key(ui.ctx()) {
                        method.surrender_focus();
                    }
                }
            }
            if placing_wall && self.shape().chains() {
                ui.checkbox(&mut self.chain, t("Chain"));
            }
            if target == Target::Sketch && palette_button(ui, Icon::Wall, "Pick Walls", self.tool == Tool::SketchPick).clicked() {
                self.tool = Tool::SketchPick;
            }
        });
    }

    fn focus_grid(&mut self, ui: &mut Ui, compact: bool) {
        if self.focus_zone_draft() || self.focus_floor_draft() {
            ui.horizontal(|ui| {
                if palette_button(ui, Icon::Modify, msg!("Select"), self.tool == Tool::Modify).clicked() {
                    self.set_tool(Tool::Modify);
                }
                for (icon, label, shape) in [
                    (Icon::Line, msg!("Line"), crate::draw::Shape::Line),
                    (Icon::Rectangle, msg!("Rectangle"), crate::draw::Shape::Rectangle),
                ] {
                    let active = matches!(self.tool, Tool::SketchLine(_)) && self.shape() == shape;
                    if palette_button(ui, icon, label, active).clicked() {
                        self.set_shape(crate::draw::Target::Sketch, shape);
                    }
                }
            });
            return;
        }
        // Keep direct access to each reference tool, even on narrow plans.
        let wire = if crate::lang::get() == crate::lang::Lang::Russian { "Трасса" } else { "Wire" };
        self.tool_row(
            ui,
            &[
                (Icon::Modify, "Select", Tool::Modify),
                (Icon::Grid, "Grid", Tool::Grid(None)),
                (Icon::Level, "Level", Tool::Level),
                (Icon::Section, "Section", Tool::Section(None)),
                (Icon::Elevation, "Elevation", Tool::Elevation),
            ],
        );
        ui.separator();
        self.tool_row(
            ui,
            &[
                (Icon::Wall, "Wall", Tool::Wall(vec![])),
                (Icon::Column, "Column", Tool::Column),
                (Icon::Beam, "Beam", Tool::Run("beam", None)),
                (Icon::Floor, "Floor", Tool::Floor),
                (Icon::Ceiling, "Ceiling", Tool::Ceiling),
            ],
        );
        self.tool_row(
            ui,
            &[
                (Icon::Roof, "Roof", Tool::Roof),
                (Icon::Stair, "Stair", Tool::Stair(vec![])),
                (Icon::Window, "Window", Tool::Window),
                (Icon::Door, "Door", Tool::Door),
                (Icon::Room, "Room", Tool::Room),
            ],
        );
        ui.separator();
        let device = if self.tool == Tool::Component {
            self.placing().and_then(|(family, _)| super::symbols::starter(&self.session.model, &family))
        } else {
            None
        };
        self.tool_row(
            ui,
            &[
                (device.map_or(Icon::Component, |d| d.icon), "Device", Tool::Component),
                (Icon::Wire, wire, Tool::Run("wire", None)),
                (Icon::CableTray, "Cable Carrier", Tool::Run("cablecarrier", None)),
                (Icon::Conduit, "Conduit", Tool::Run("conduit", None)),
                (Icon::Pipe, "Pipe", Tool::Run("pipe", None)),
            ],
        );
        if compact {
            self.quick_tools(ui);
            return;
        }
        let limit = if self.sheet == Sheet::View3D { 128. } else { 98. };
        ScrollArea::vertical()
            .id_salt(("focus-quick-tools", self.focus_device_choices, self.sheet == Sheet::View3D))
            .max_height((ui.available_height() * 0.35).clamp(38., limit))
            .auto_shrink([false, false])
            .show(ui, |ui| self.quick_tools(ui));
    }

    fn quick_tools(&mut self, ui: &mut Ui) {
        if self.focus_device_choices {
            self.device_choices(ui);
            return;
        }
        self.focus_fire_tools(ui);
        self.focus_system_tools(ui);
        ui.separator();
        self.tool_row(
            ui,
            &[
                (Icon::Measure, "Measure", Tool::Measure(None)),
                (Icon::Dimension, "Aligned Dimension", Tool::Dimension(crate::DimMode::Aligned, vec![])),
                (Icon::Tag, "Tag by Category", Tool::Tag),
                (Icon::Text, "Text", Tool::Text),
                (Icon::Line, "Detail Line", Tool::DetailLine(vec![])),
            ],
        );
        self.focus_zone_reviews(ui);
    }

    fn device_choices(&mut self, ui: &mut Ui) {
        for (i, &row) in DEVICES.iter().enumerate() {
            ui.horizontal(|ui| {
                for d in row {
                    let choice = palette_button(ui, d.icon, d.family, false);
                    if i == 0
                        && d.family == "Camera"
                        && ui.data_mut(|data| data.remove_temp::<bool>(Id::new("focus-first-device"))).is_some()
                    {
                        choice.request_focus();
                        choice.scroll_to_me(None);
                    }
                    if choice.clicked() {
                        self.pick_engineer_device(d);
                        if choice.has_focus() && self.parameters_key(ui.ctx()) {
                            choice.surrender_focus();
                        }
                    }
                }
                if i + 1 == DEVICES.len() && palette_button(ui, Icon::Open, msg!("Project families"), false).clicked() {
                    self.open_device_library();
                    self.focus_device_choices = false;
                }
            });
        }
    }

    fn tool_row(&mut self, ui: &mut Ui, row: &[(Icon, &str, Tool)]) {
        ui.horizontal(|ui| {
            for (icon, label, tool) in row {
                let active = match (&self.tool, tool) {
                    (Tool::Run(a, _), Tool::Run(b, _)) => a == b,
                    (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
                };
                let button = palette_hint(ui, *icon, label, active, || {
                    let action = match tool {
                        Tool::Modify => "Modify",
                        Tool::Run("wire", _) => "Wire",
                        // This opens the device picker, whereas Component starts placement.
                        Tool::Component => return t(label).to_string(),
                        _ => label,
                    };
                    match self.shortcut_for_action(action, &crate::shortcuts()) {
                        Some(keys) => format!("{} · Ctrl+{keys}", t(label)),
                        None => t(label).to_string(),
                    }
                });
                if button.clicked() {
                    if *tool == Tool::Component {
                        self.focus_device_choices = !self.focus_device_choices;
                        if self.focus_device_choices
                            && button.has_focus()
                            && style::dark_focus()
                            && crate::lang::get() == crate::lang::Lang::Russian
                        {
                            ui.data_mut(|data| data.insert_temp(Id::new("focus-first-device"), true));
                        }
                    } else {
                        self.set_tool(tool.clone());
                        if *tool == Tool::Door
                            && button.has_focus()
                            && style::dark_focus()
                            && crate::lang::get() == crate::lang::Lang::Russian
                        {
                            button.surrender_focus();
                        }
                    }
                }
            }
        });
    }

    fn focus_system_tools(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if palette_button(ui, Icon::Cabling, "Carrier Layout", false).clicked() {
                self.focus_layout();
            }
            if palette_button(ui, Icon::Schedule, msg!("Cable network"), self.cable_network.is_some()).clicked() {
                self.cable_network.get_or_insert_with(Default::default);
            }
            if palette_button(ui, Icon::ObjectStyles, "Low Voltage Appearance", false).clicked() {
                self.open_low_voltage_appearance();
            }
            if palette_button(ui, Icon::Visibility, msg!("Systems plan"), self.graphics_shown().engineering).clicked()
                && let Some(key) = self.plan_key()
            {
                self.run("modify", json!({"id":key,"graphics":{"engineering":!self.graphics_shown().engineering}}));
            }
            if palette_button(ui, Icon::Split, "Split", self.tool == Tool::Split).clicked() {
                self.set_tool(Tool::Split);
            }
        });
        if self.sheet != Sheet::View3D {
            return;
        }
        ui.horizontal(|ui| {
            let graphics = self.graphics_shown();
            let mut grid = graphics.background_grid;
            let axes = !graphics.hides("grid");
            if palette_button(ui, Icon::BackgroundGrid, "Background Grids", grid.visible).clicked() {
                let view = self.active_3d().map_or_else(|| json!("{3D}"), |id| json!(id));
                grid.visible = !grid.visible;
                self.run("graphics", json!({"view":view,"background_grid":grid}));
            }
            if palette_button(ui, Icon::Grid, "Grids", axes).clicked() {
                let view = self.active_3d().map_or_else(|| json!("{3D}"), |id| json!(id));
                let action = if axes { "hide" } else { "show" };
                self.run("graphics", json!({"view":view,(action):["grid"]}));
            }
        });
    }

    fn focus_fire_tools(&mut self, ui: &mut Ui) {
        use crate::sketch::zone::kind_label;
        use bimcraft_core::model::FireZoneKind::{Detection, Notification};
        let ready = self.sketch.is_none();
        let finish = msg!("Finish or cancel the sketch first.");
        let reason = if ready { msg!("Open a floor plan.") } else { finish };
        ui.horizontal(|ui| {
            for (kind, icon) in [(Detection, Icon::DetectionZone), (Notification, Icon::NotificationZone)] {
                if palette_slot(ui, ready && self.plan_level().is_some(), icon, kind_label(kind), false, reason) {
                    self.start_focus_zone(kind, None);
                }
            }
            if palette_slot(
                ui,
                matches!(self.sheet, Sheet::Plan(_) | Sheet::View3D),
                Icon::LineFault,
                msg!("Line faults"),
                self.fault_review.is_some(),
                msg!("Available on a plan or in 3D"),
            ) {
                self.open_fault_review();
            }
            if palette_slot(ui, ready, Icon::NotificationMatrix, msg!("Notification matrix"), self.notification_matrix, finish) {
                self.notification_matrix = true;
            }
            if palette_button(ui, Icon::SoundCoverage, msg!("Sound coverage"), self.acoustics.open).clicked() {
                self.acoustics.open = true;
            }
        })
        .response
        .on_hover_text(t(msg!("Fire safety systems")));
    }

    fn focus_zone_reviews(&mut self, ui: &mut Ui) {
        use crate::sketch::zone::kind_label;
        use bimcraft_core::model::FireZoneKind::{Detection, Notification};
        let model = self.session.model.clone();
        if let Some(level) = self.plan_level().filter(|_| self.sketch.is_none()) {
            let level = model.guid(level);
            let zones: Vec<_> = model
                .rare("fire_zone")
                .into_iter()
                .filter_map(|id| match model.elements.get(id) {
                    Some(bimcraft_core::model::Element::FireZone(z)) if z.level == level => Some((id, z)),
                    _ => None,
                })
                .collect();
            if !zones.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for (kind, icon) in [(Detection, Icon::ZoneCoverage), (Notification, Icon::ZoneComposition)] {
                        if let Some(&(id, _)) = zones.iter().find(|(_, z)| z.kind == kind)
                            && palette_button(ui, icon, crate::low_voltage_ui::zone_review::title(kind), false).clicked()
                        {
                            self.open_zone_review(id);
                        }
                    }
                });
                ui.collapsing(t(msg!("Zones on this level")), |ui| {
                    for (id, zone) in zones {
                        if ui.selectable_label(false, format!("{} · {} ({id})", kind_label(zone.kind), zone.name)).clicked() {
                            self.start_focus_zone(zone.kind, Some(id));
                            ui.close();
                        }
                    }
                });
            }
        }
    }
}
