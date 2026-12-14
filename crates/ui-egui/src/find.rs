//! Find (Ctrl+K in both profiles, and the Find button on BIMCraft's title bar): every tool and command the window runs by name
//! (`shortcuts::ACTIONS`, the ones a shortcut can be given) and every view the Project Browser opens, found by the words typed.
//! Enter takes the highlighted result (initially the first), a click the one clicked; Escape or a click elsewhere closes it. On a family tab it lists what the
//! family document does and its own views, and runs them on the document (`family_find_actions`): never the project's tools,
//! which would change the project out of sight.

use egui::{Align2, Area, Context, Frame, Id as UiId, Key, Order, RichText, Sense, TextEdit, WidgetInfo, WidgetType, vec2};

use bimcraft_core::model::Id;

use crate::icons::Icon;
use crate::lang::t;
use crate::style::pal;
use crate::{BimApp, Sheet};

/// The most rows Find lists.
const MOST: usize = 12;

/// What a row of Find does.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Found {
    /// A tool or a command, by its name in `shortcuts::ACTIONS`.
    Action(&'static str),
    View(Sheet),
    Room(Id),
    /// A 3D view: the default `{3D}` when none.
    View3D(Option<Id>),
    /// A view of the active family document: none, its {3D}.
    FamilyView(Option<bimcraft_core::family::views::Which>),
    /// A function a plugin registered, by its command id (`plugin:<plugin>:<function>`), run as its ribbon button runs it.
    Plugin(String),
}

impl Found {
    fn icon(&self) -> Icon {
        match self {
            Self::Room(_) => Icon::Room,
            Self::View3D(_) | Self::View(Sheet::View3D) => Icon::View3D,
            Self::View(Sheet::Paper(_)) => Icon::Sheet,
            Self::View(Sheet::Table(_) | Sheet::Schedule(_)) => Icon::Schedule,
            Self::View(Sheet::Section(_)) => Icon::Section,
            Self::View(Sheet::Ceiling(_)) => Icon::Ceiling,
            Self::View(_) | Self::FamilyView(_) => Icon::Plan,
            Self::Plugin(_) => Icon::Code,
            Self::Action(action) => match *action {
                "3D View" => Icon::View3D,
                "Match Properties" => Icon::Properties,
                "Create Similar" | "Duplicate View" => Icon::Copy,
                "Project Browser" => Icon::ProjectInfo,
                "Select All Instances" => Icon::SelectById,
                "Hide Element" | "Hide Category" | "Unhide Elements" | "Unhide Category" | "Show Mass" => Icon::Visibility,
                "Temporary Hide Element"
                | "Temporary Hide Category"
                | "Temporary Isolate Element"
                | "Temporary Isolate Category"
                | "Reset Temporary Hide/Isolate" => Icon::TempHide,
                "Reveal Hidden Elements" => Icon::Reveal,
                "Override Graphics by Element" => Icon::ObjectStyles,
                "Purge Unused" => Icon::Delete,
                "Link Model" => Icon::Link,
                "Design Options" => Icon::Options,
                "Wireframe" | "Hidden Line" | "Shaded" => Icon::View3D,
                "Mass Floors" => Icon::Floor,
                "Update to Face" => Icon::PickFaces,
                "Floor: Structural" | "Floor by Face" => Icon::Floor,
                "Wall by Face" => Icon::Wall,
                "Roof by Face" => Icon::Roof,
                "Roof by Extrusion" => Icon::ExtrusionRoof,
                "Shaft Opening" => Icon::Shaft,
                "Room Separator" => Icon::RoomSeparator,
                "Structural Column" => Icon::Column,
                "Isolated Footing" => Icon::Footing,
                "Wall Footing" => Icon::WallFooting,
                "Aligned Dimension" => Icon::Dimension,
                "Spot Elevation" => Icon::Spot,
                "Tag by Category" => Icon::Tag,
                "Cable Carrier" => Icon::CableTray,
                "Low Voltage Appearance" => Icon::ObjectStyles,
                "Plugins" => Icon::Code,
                "Run Script" => Icon::RunScript,
                "Keyboard Shortcuts" => Icon::Keyboard,
                "Visibility/Graphics" => Icon::Visibility,
                "Zoom to Fit" => Icon::Fit,
                "Project Units" => Icon::Units,
                "Filters" => Icon::Filter,
                "View Templates" => Icon::Template,
                "Co-Work" => Icon::Cowork,
                "Mirror Pick Axis" => Icon::MirrorPick,
                "Mirror Draw Axis" => Icon::MirrorDraw,
                "Trim/Extend to Corner" => Icon::Trim,
                "Thin Lines" => Icon::ThinLines,
                name if name.starts_with("Snap") || name == "Turn Snap Override Off" => Icon::Snaps,
                name => crate::mep::FIXTURES
                    .iter()
                    .find(|f| f.label == name)
                    .map(|f| f.icon)
                    .or_else(|| Icon::ALL.iter().copied().find(|i| i.name() == name))
                    .unwrap_or(Icon::Search),
            },
        }
    }
}

/// Whether `label` has every word of `query` in it, whatever their case. Nothing typed matches nothing.
pub(crate) fn matches(label: &str, query: &str) -> bool {
    let label = label.to_lowercase();
    let mut words = query.split_whitespace().peekable();
    words.peek().is_some() && words.all(|w| label.contains(&w.to_lowercase()))
}

pub(crate) fn action_matches(action: &str, query: &str) -> bool {
    matches(t(action), query)
        || matches(action, query)
        || (matches!(action, "Low Voltage Appearance" | "Plugins")
            && crate::lang::translated_in(crate::lang::Lang::Russian, action).is_some_and(|label| matches(label, query)))
}

/// The Find button on BIMCraft's title bar: a search icon, its name, and Ctrl K.
pub(crate) fn button(ui: &mut egui::Ui) -> egui::Response {
    search_button(ui, vec2(96., 24.), false)
}

pub(crate) fn focus_button(ui: &mut egui::Ui, width: f32) -> egui::Response {
    search_button(ui, vec2(width, 28.), true)
}

fn search_button(ui: &mut egui::Ui, size: egui::Vec2, focus: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let name = t("Find");
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    let p = ui.painter();
    let (ink, ground) = crate::style::icon_inks();
    let fill = if focus { pal().surface } else { pal().app_bar_hover.gamma_multiply(0.6) };
    p.rect_filled(rect, 6., if r.hovered() { ground } else { fill });
    if focus {
        p.rect_stroke(rect, 6., ui.visuals().widgets.inactive.bg_stroke, egui::StrokeKind::Inside);
    }
    if r.has_focus() {
        p.rect_stroke(rect, 6.0, crate::style::focus_ring(), egui::StrokeKind::Inside);
    }
    let icon = egui::Rect::from_center_size(rect.left_center() + vec2(14.0, 0.0), vec2(15.0, 15.0));
    crate::icons::paint(p, crate::icons::Icon::Search, icon, ink);
    let font = egui::FontId::proportional(12.5);
    let said = p.text(rect.left_center() + vec2(28.0, 0.0), Align2::LEFT_CENTER, name, font.clone(), ink);
    // Its shortcut where a language's word leaves it room.
    let muted = if focus { pal().muted } else { pal().app_bar_muted };
    let hint = p.layout_no_wrap("Ctrl K".to_string(), font, muted);
    if said.right() + 4.0 + hint.size().x <= rect.right() - 6.0 {
        p.galley(egui::pos2(rect.right() - 6.0 - hint.size().x, rect.center().y - hint.size().y / 2.0), hint, muted);
    }
    r.on_hover_text(t("Find a tool, a view or a setting (Ctrl+K)"))
}

impl BimApp {
    /// What Find lists for `query`: the tools and commands, then the views, `MOST` at most; each with the shortcut it has.
    pub(crate) fn find_matches(&self, query: &str) -> Vec<(String, Option<&str>, Found)> {
        let keys = crate::shortcuts();
        if self.active_family().is_some() {
            return self.family_find_matches(query, &keys);
        }
        let focus = self.interface == crate::settings::Interface::Engineer;
        let actions = crate::shortcuts::ACTIONS.iter().filter_map(|&a| {
            let label = match a {
                "Wire" if focus && crate::lang::get() == crate::lang::Lang::Russian => "Трасса",
                "Modify" if focus => t("Select"),
                _ => t(a),
            };
            if !action_matches(a, query) && (label == t(a) || !matches(label, query)) {
                return None;
            }
            let key = if focus { self.shortcut_for_action(a, &keys) } else { keys.iter().find(|(_, does)| *does == a).map(|(k, _)| *k) };
            Some((label.to_owned(), key, Found::Action(a)))
        });
        let views = self.openable().into_iter().map(|(label, f)| (label, None, f));
        // The plugins' functions, as their ribbon tabs and the Tools palette list them.
        let plugin_commands = self.plugin_actions().map(|(id, label)| (label, None, Found::Plugin(id)));
        let choices = actions.chain(plugin_commands.chain(views).filter(|(label, ..)| matches(label, query)));
        if query.trim().is_empty() || self.interface != crate::settings::Interface::Engineer {
            return choices.take(MOST).collect();
        }
        let m = &self.session.model;
        let rooms = m.rare("room").into_iter().filter_map(|id| {
            let bimcraft_core::model::Element::Room(room) = m.elements.get(id)? else { return None };
            let level = m.level(room.level).map_or("", |l| l.name.as_str());
            let label = format!("{} {} · {} · {level}", t("Room"), room.number, room.name);
            matches(&label, query).then_some((room.number.trim() == query.trim(), label, id))
        });
        let mut rooms: Vec<_> = rooms.collect();
        rooms.sort_by_key(|(exact, _, _)| !exact);
        let rooms = rooms.into_iter().map(|(_, label, id)| (label, None, Found::Room(id)));
        if query.trim().starts_with(|c: char| c.is_ascii_digit()) {
            rooms.chain(choices).take(MOST).collect()
        } else {
            choices.chain(rooms).take(MOST).collect()
        }
    }

    fn show_found_room(&mut self, id: Id) {
        let model = &self.session.model;
        let Some(bimcraft_core::model::Element::Room(room)) = model.elements.get(id) else { return };
        let Some(level) = model.elements.id(room.level) else { return };
        // A plan annotation can be far smaller than the room. Frame its actual boundary.
        let (mut lo, mut hi) = (room.point, room.point);
        for p in model.room_outline(room).0 {
            lo.0 = lo.0.min(p.0);
            lo.1 = lo.1.min(p.1);
            hi.0 = hi.0.max(p.0);
            hi.1 = hi.1.max(p.1);
        }
        let width = self.view_rect.width().max(1.0);
        let inspector = 306.0_f32.min(width * 0.4);
        hi.0 += (hi.0 - lo.0).max(2000.0) * f64::from(inspector / (width - inspector));
        self.open_sheet(Sheet::Plan(level));
        self.selection = vec![id];
        self.canvas.show(level, lo, hi);
    }

    /// What Find lists on a family tab: the family document's commands, then its views.
    fn family_find_matches(&self, query: &str, keys: &[(&'static str, &'static str)]) -> Vec<(String, Option<&'static str>, Found)> {
        use bimcraft_core::family::views::{Side, Which};
        let actions = self.family_find_actions().into_iter().map(|a| {
            let key = keys.iter().find(|(_, does)| *does == a).map(|(k, _)| *k);
            (t(a).to_string(), key, Found::Action(a))
        });
        let views = [None, Some(Which::Plan), Some(Which::Ceiling)]
            .into_iter()
            .chain(Side::ALL.iter().map(|s| Some(Which::Elevation(*s))))
            .map(|w| (crate::editor::views::view_title(w), None, Found::FamilyView(w)));
        actions.chain(views).filter(|(label, ..)| matches(label, query)).take(MOST).collect()
    }

    fn find_row(
        &self,
        ui: &mut egui::Ui,
        (label, key, f): (&str, Option<&str>, &Found),
        focus: bool,
        active: bool,
        reveal: bool,
    ) -> egui::Response {
        let detail = if focus && let Found::Plugin(id) = f {
            let access = if self.missing_path(id).is_some() && self.plugin_without_files(id).is_some() {
                t(bimcraft_i18n::msg!("File access required"))
            } else {
                t(bimcraft_i18n::msg!("Ready to run"))
            };
            let shortcut =
                self.custom_shortcuts.iter().filter(|(_, action)| *action == id).map(|(key, _)| format!("Ctrl+{key}")).collect::<Vec<_>>();
            let shortcut =
                if shortcut.is_empty() { t(bimcraft_i18n::msg!("No shortcut assigned")).to_owned() } else { shortcut.join(", ") };
            let activate = if active { " · Enter" } else { "" };
            Some(format!("{access} · {shortcut}{activate}"))
        } else {
            None
        };
        let scaled =
            detail.as_ref().filter(|_| crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian).map(|detail| {
                let width = (ui.available_width() - 46.).max(1.);
                let layout =
                    |text: &str, style: egui::TextStyle, ink| ui.painter().layout(text.to_owned(), style.resolve(ui.style()), ink, width);
                (layout(label, egui::TextStyle::Body, pal().text), layout(detail, egui::TextStyle::Small, pal().muted))
            });
        let height = if let Some((title, help)) = &scaled {
            (title.size().y + help.size().y + 12.).max(44.)
        } else if detail.is_some() {
            44.
        } else if focus {
            32.
        } else {
            26.
        };
        let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());

        row.widget_info(|| {
            if focus {
                WidgetInfo::selected(WidgetType::Button, true, active, label)
            } else {
                WidgetInfo::labeled(WidgetType::Button, true, label)
            }
        });
        if active {
            ui.painter().rect_filled(rect, 4., pal().select_fill);
            ui.painter().rect_filled(egui::Rect::from_min_size(rect.min + vec2(1., 4.), vec2(3., height - 8.)), 1., pal().accent_ink);
            if reveal {
                row.scroll_to_me(None);
            }
        } else if row.hovered() {
            ui.painter().rect_filled(rect, 4., pal().hover_fill);
        }
        let mut text = rect.shrink2(vec2(8., 2.));
        if focus {
            crate::icons::paint(
                ui.painter(),
                f.icon(),
                egui::Rect::from_center_size(text.left_center() + vec2(11., 0.), vec2(21., 21.)),
                if active { pal().accent_ink } else { pal().icon },
            );
            text.min.x += 30.;
        }
        let font = egui::FontId::proportional(13.);
        let mut hint = key.map(|k| if focus { format!("Ctrl+{k}") } else { k.to_owned() }).unwrap_or_default();
        if active && detail.is_none() {
            if !hint.is_empty() {
                hint.push_str(" · ");
            }
            hint.push_str("Enter");
        }
        if !hint.is_empty() {
            let r = ui.painter().text(text.right_center(), Align2::RIGHT_CENTER, hint, font.clone(), pal().muted);
            text.max.x = (r.left() - 8.).max(text.min.x);
        }
        let painter = ui.painter().with_clip_rect(text);
        if let Some(detail) = detail {
            if let Some((title, help)) = scaled {
                painter.galley(text.left_top() + vec2(0., 2.), title, pal().text);
                painter.galley(text.left_bottom() - vec2(0., help.size().y + 2.), help, pal().muted);
            } else {
                painter.text(text.left_top() + vec2(0., 1.), Align2::LEFT_TOP, label, font, pal().text);
                painter.text(text.left_bottom() - vec2(0., 1.), Align2::LEFT_BOTTOM, &detail, egui::FontId::proportional(12.), pal().muted);
            }
            row.clone().on_hover_text(format!("{label}\n{detail}"));
        } else {
            let r = painter.text(text.left_center(), Align2::LEFT_CENTER, label, font, pal().text);
            if r.width() > text.width() {
                row.clone().on_hover_text(label);
            }
        }
        row
    }

    /// Find, while it's open: a field across the top of the window, and under it what matches.
    pub(crate) fn find_window(&mut self, ctx: &Context) {
        // Whether it was open last frame: the click that opened it (its button's) is no click beside it.
        let was_open = UiId::new("find-was-open");
        let Some(mut query) = self.find.take() else {
            ctx.data_mut(|d| d.insert_temp(was_open, false));
            return;
        };
        let restore = was_open.with("previous-field");
        if self.interface == crate::settings::Interface::Engineer && !ctx.data(|d| d.get_temp::<bool>(was_open)).unwrap_or(false) {
            let previous = ctx.memory(|m| m.focused());
            ctx.data_mut(|d| d.insert_temp(restore, previous));
        }
        let escape = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut close = escape;
        let mut run = None;
        let shown = Area::new(UiId::new("find")).order(Order::Foreground).anchor(Align2::CENTER_TOP, vec2(0.0, 52.0)).show(ctx, |ui| {
            Frame::popup(ui.style()).fill(pal().surface).show(ui, |ui| {
                let focus = self.interface == crate::settings::Interface::Engineer && self.active_family().is_none();
                // A popup remembers its last size. Let a longer result list grow again after a short query.
                if focus {
                    ui.set_max_height((ctx.content_rect().height() - 76.).max(84.));
                }
                let cursor = was_open.with("result");
                let mut selected = ctx.data(|d| d.get_temp::<usize>(cursor)).unwrap_or_default();
                let down = focus && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowDown));
                let up = focus && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowUp));
                ui.set_width(if focus { (ctx.content_rect().width() - 32.).clamp(100., 460.) } else { 460. });
                let field = ui.add(
                    TextEdit::singleline(&mut query)
                        .hint_text(t(if self.interface == crate::settings::Interface::Engineer {
                            bimcraft_i18n::msg!("Find a room, tool or view")
                        } else {
                            "Find a tool, a view or a setting"
                        }))
                        .desired_width(f32::INFINITY)
                        .font(egui::TextStyle::Heading),
                );
                let found = self.find_matches(&query);
                let reset = field.changed() || !ctx.data(|d| d.get_temp::<bool>(was_open)).unwrap_or(false);
                selected = if reset || !focus {
                    0
                } else {
                    (selected + usize::from(down)).saturating_sub(usize::from(up)).min(found.len().saturating_sub(1))
                };
                ctx.data_mut(|d| d.insert_temp(cursor, selected));
                if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    run = found.get(selected).map(|(.., f)| f.clone());
                }
                field.request_focus();
                if !found.is_empty() {
                    ui.add_space(4.0);
                }
                let mut rows = |ui: &mut egui::Ui| {
                    for (index, (label, key, f)) in found.iter().enumerate() {
                        let active = focus && index == selected;
                        let row = self.find_row(ui, (label, *key, f), focus, active, reset || up || down);
                        if row.clicked() {
                            run = Some(f.clone());
                        }
                    }
                };
                if focus && !found.is_empty() {
                    egui::ScrollArea::vertical().max_height((ctx.content_rect().height() - 116.).max(44.)).show(ui, rows);
                } else {
                    rows(ui);
                }
                if found.is_empty() && !query.trim().is_empty() {
                    ui.label(RichText::new(t("Nothing by that name")).color(pal().muted));
                }
            });
        });
        // A click beside it closes it, as a menu's does.
        let (clicked, at) = ctx.input(|i| (i.pointer.primary_clicked(), i.pointer.interact_pos()));
        if clicked && at.is_some_and(|p| !shown.response.rect.contains(p)) && ctx.data(|d| d.get_temp::<bool>(was_open)) == Some(true) {
            close = true;
        }
        ctx.data_mut(|d| d.insert_temp(was_open, run.is_none() && !close));
        match run {
            // On a family tab, the family document's own (Find lists nothing else there).
            Some(Found::Action(a)) if self.active_family().is_some() => {
                self.family_find_action(a);
            }
            Some(Found::Action(a)) => {
                self.execute_shortcut_action(a);
            }
            Some(Found::FamilyView(which)) => {
                if let Some(ed) = self.active_family_mut() {
                    ed.views.show(which);
                }
            }
            Some(Found::Room(id)) => self.show_found_room(id),
            Some(Found::View(sheet)) => self.open_sheet(sheet),
            Some(Found::View3D(id)) => self.open_3d(id),
            Some(Found::Plugin(id)) => {
                let command = self
                    .plugin_tabs
                    .iter()
                    .flat_map(|tab| &tab.panels)
                    .flat_map(|panel| &panel.commands)
                    .find(|cmd| cmd.id == id)
                    .filter(|_| crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian);
                let label = command
                    .map(|cmd| cmd.label.clone())
                    .or_else(|| self.plugins.owners().get(id.as_str()).cloned())
                    .unwrap_or_else(|| id.clone());
                self.run_plugin_function(&id, label, ctx);
            }
            None if !close => self.find = Some(query),
            None if escape && self.interface == crate::settings::Interface::Engineer => {
                if let Some(id) = ctx.data(|d| d.get_temp::<Option<UiId>>(restore)).flatten() {
                    ctx.memory_mut(|m| m.request_focus(id));
                }
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn focus_find_has_an_icon_for_every_project_action() {
        use super::{Found, Icon};
        for action in crate::shortcuts::ACTIONS {
            assert_ne!(Found::Action(action).icon(), Icon::Search, "{action}");
        }
        assert_eq!(Found::Action("Network Switch").icon(), Icon::NetworkSwitch);
        assert_eq!(Found::Action("Patch Panel").icon(), Icon::PatchPanel);
    }

    #[test]
    fn every_word_typed_is_in_the_label_whatever_its_case_and_order() {
        assert!(matches("Floor Plan: Level 2", "level 2 plan"));
        assert!(matches("Wall", "WA"));
        assert!(!matches("Ceiling", "wall"));
        assert!(!matches("Wall", ""), "nothing typed lists nothing");
    }
}
