//! Reuse the export layout check. It reports the first offending viewport per sheet.
mod format;
mod marks;
use super::{BimApp, Element, Model, Tool, t};
use crate::Sheet;
use bimcraft_core::{
    geom::P2,
    graphics::{Group, Look, graphics_of},
    model::{Guid, Id, Tag},
    sheet,
};
use bimcraft_i18n::msg;
use marks::{Conflict, Printed};
use std::sync::Arc;

pub(crate) struct Review {
    revision: Guid,
    scope: Option<String>,
    pages: Vec<Page>,
    count: usize,
}

struct Page {
    sheet: Id,
    issue: Option<(Option<Id>, String)>,
    details: Vec<sheet::PaperConflict>,
    marks: Vec<Warning>,
}

impl Page {
    fn clean(&self) -> bool {
        self.issue.is_none() && self.details.is_empty() && self.marks.is_empty()
    }
}

#[derive(Clone)]
struct Warning {
    sheet: Id,
    view: Id,
    viewport: Id,
    at: P2,
    on_paper: P2,
    text: String,
    cause: Cause,
}

#[derive(Clone)]
enum Cause {
    Filters { filters: Vec<String>, local: bool },
    Crop { tag: Id },
    Crowded { pair: [Id; 2], names: [String; 2], kind: Conflict },
}

impl Warning {
    // Keep the relevant crop handles within reach even on a long plan.
    fn focus_span(&self, m: &Model) -> P2 {
        let mut radius: f64 = 4500.;
        if let Cause::Crowded { pair, .. } = self.cause {
            for id in pair {
                if let Some(Element::Tag(tag)) = m.elements.get(id)
                    && let Some(host) = m.anchor(tag.host)
                {
                    radius = radius.max(self.at.dist(host + tag.offset)).max(self.at.dist(host));
                }
            }
        }
        if let Cause::Crop { .. } = self.cause
            && let Some([lo, hi]) = m.crop_of(self.view)
        {
            let outside = [self.at.0 < lo.0, self.at.0 > hi.0, self.at.1 < lo.1, self.at.1 > hi.1];
            for (grip, needed) in bimcraft_core::geom::edge_grips([lo, hi]).into_iter().zip(outside) {
                if needed {
                    radius = radius.max(grip.dist(self.at));
                }
            }
        }
        P2(radius, radius)
    }

    fn caption(&self) -> String {
        if let Cause::Crowded { names, .. } = &self.cause
            && self.text.chars().count() > 30
        {
            return names.join("\n");
        }
        self.text.clone()
    }

    fn reason(&self) -> &str {
        match self.cause {
            Cause::Filters { .. } => t(msg!("Mark hidden by filter")),
            Cause::Crop { .. } => "Марка за границей вида",
            Cause::Crowded { kind: Conflict::Text, .. } => "Наложение марок",
            Cause::Crowded { kind: Conflict::Leader { .. }, .. } => "Выноска пересекает марку",
        }
    }
}

#[derive(Clone)]
struct Visit {
    scope: Option<String>,
    revision: Guid,
    mark: Warning,
    affected: Option<usize>,
    fixed: bool,
}

fn visit_key() -> egui::Id {
    egui::Id::new("focus-sheet-mark")
}

// Check existing mark tags. A cropped tag only matters when its host actually prints.
fn warnings<'m>(
    m: &'m Model,
    paper: Id,
    tags: &[Id],
    dark: bool,
    rooms: &std::cell::OnceCell<bimcraft_core::rooms::Rooms<'m>>,
) -> Vec<Warning> {
    let mut out = Vec::new();
    if tags.is_empty() {
        return out;
    }
    for vp in m.on_sheet(paper) {
        let Some(Element::Viewport(v)) = m.elements.get(vp) else { continue };
        let Some(view) = m.elements.id(v.view).filter(|id| m.plan_level(*id).is_some()) else { continue };
        let Some(own) = graphics_of(m, view) else { continue };
        let mut g = own.resolved(m).into_owned();
        let hidden: Vec<_> = g
            .filters
            .iter()
            .filter(|a| a.over.hidden)
            .filter_map(|a| Some((a.filter.clone(), m.view_filters.get(&a.filter)?.matching(m))))
            .collect();
        let crop = m.shown_crop(view);
        let check_crop = crop.is_some() && dark;
        if hidden.is_empty() && !check_crop && !(dark && tags.len() > 1) {
            continue;
        }
        let visible = Look::of(m, view);
        let local = !hidden.is_empty()
            && own.controlled_by(m, Group::Filters).is_none()
            && m.plan_source(view) == v.view
            && !m.elements.values().any(|e| matches!(e,Element::PlanView(p) if p.parent==Some(v.view)));
        g.template = None;
        for a in &mut g.filters {
            a.over.hidden = false;
        }
        let cleared = (!hidden.is_empty()).then(|| Look::with(m, &g));
        let inside = |p: P2| crop.is_none_or(|[a, b]| (a.0..=b.0).contains(&p.0) && (a.1..=b.1).contains(&p.1));
        let candidates: Vec<_> = tags
            .iter()
            .copied()
            .filter(|&id| {
                let Some(e @ Element::Tag(tag)) = m.elements.get(id) else { return false };
                let Some(object) = m.elements.get(tag.host) else { return false };
                m.annotation_in(e, view)
                    && visible.shows(id)
                    && matches!(tag.label.as_deref().unwrap_or_else(|| Tag::usual(object.category())), "Mark" | "Марка")
            })
            .collect();
        if candidates.is_empty() || (hidden.is_empty() && !check_crop && candidates.len() < 2) {
            continue;
        }
        let Some((frame, _)) = sheet::frame(m, vp) else { continue };
        let paper_point = |point| {
            let (x, y) = frame.px(point);
            v.at + P2(
                (f64::from(x) - f64::from(frame.width) / 2.) / sheet::DENSITY,
                (f64::from(frame.height) / 2. - f64::from(y)) / sheet::DENSITY,
            )
        };
        let printed =
            std::cell::LazyCell::new(|| sheet::draw_view(m, view, v.scale).map(|d| Printed::new(&d, &candidates)).unwrap_or_default());
        let label_for = |id: Id| {
            let Element::Tag(tag) = m.elements.get(id)? else { return None };
            let text = m.tag_text_with(tag, rooms.get_or_init(|| bimcraft_core::rooms::Rooms::new(m)));
            (text != "?").then_some((m.anchor(tag.host)? + tag.offset, text))
        };
        if dark && candidates.len() > 1 {
            for (a, b, kind) in printed.conflicts() {
                let (Some((left, first)), Some((right, second))) = (label_for(a), label_for(b)) else { continue };
                let at = match kind {
                    Conflict::Text => (left + right) * 0.5,
                    Conflict::Leader { covered } => {
                        if covered == a {
                            left
                        } else {
                            right
                        }
                    }
                };
                out.push(Warning {
                    sheet: paper,
                    viewport: vp,
                    view,
                    at,
                    on_paper: paper_point(at),
                    text: format!("{first} и {second}"),
                    cause: Cause::Crowded { pair: [a, b], names: [first, second], kind },
                });
            }
        }
        for &id in &candidates {
            let Some(Element::Tag(tag)) = m.elements.get(id) else { continue };
            let Some(host) = m.elements.id(tag.host) else { continue };
            let Some(at) = m.anchor(host) else { continue };
            let label = at + tag.offset;
            let (cause, point) = if !inside(label) {
                if !check_crop || !inside(at) || !visible.shows(host) {
                    continue;
                }
                // Resolve system profiles, diagram substitutions and masks with the same renderer as PDF.
                if !printed.owners.contains(&host) || printed.owners.contains(&id) {
                    continue;
                }
                (Cause::Crop { tag: id }, at)
            } else {
                if visible.shows(host) || !cleared.as_ref().is_some_and(|look| look.shows(host)) {
                    continue;
                }
                let filters: Vec<_> = hidden.iter().filter(|(_, ids)| ids.contains(&host)).map(|(name, _)| name.clone()).collect();
                if filters.is_empty() {
                    continue;
                }
                (Cause::Filters { filters, local }, label)
            };
            let Some((_, text)) = label_for(id) else { continue };
            let on_paper = paper_point(point);
            out.push(Warning {
                sheet: paper,
                viewport: vp,
                view,
                at: if matches!(cause, Cause::Crop { .. }) { label } else { at },
                on_paper,
                text,
                cause,
            });
        }
    }
    out
}

fn check(m: &Model, revision: Guid, scope: Option<String>) -> Arc<Review> {
    let dark = crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian;
    let sheets = if let Some(set) = scope.as_ref().and_then(|name| m.print_sets.get(name)) {
        set.views.iter().filter_map(|&g| m.elements.id(g).filter(|&id| m.sheet(id).is_some())).collect()
    } else if dark {
        crate::export::sheets_by_number(m)
    } else {
        m.sheets()
    };
    check_pages(m, revision, scope, sheets, dark)
}

pub(crate) fn check_pages(m: &Model, revision: Guid, scope: Option<String>, sheets: Vec<Id>, dark: bool) -> Arc<Review> {
    let language = if dark { bimcraft_core::language::Language::Russian } else { m.language };
    let tags = m.rare("tag");
    let rooms = std::cell::OnceCell::new();
    let pages: Vec<_> = sheets
        .into_iter()
        .map(|sheet| Page {
            sheet,
            issue: sheet::check_layout_in(m, sheet, language).err(),
            details: if dark && let Some(sh) = m.sheet(sheet) { sheet::paper_conflicts(m, sheet, &sh.size) } else { vec![] },
            marks: warnings(m, sheet, &tags, dark, &rooms),
        })
        .collect();
    let count = pages.iter().map(|p| usize::from(p.issue.is_some()) + p.details.len() + p.marks.len()).sum();
    Arc::new(Review { revision, scope, pages, count })
}

impl Review {
    pub(crate) fn count(&self) -> usize {
        self.count
    }
    pub(crate) fn has_issues(&self, id: Id) -> bool {
        self.pages.iter().any(|p| p.sheet == id && !p.clean())
    }

    /// All navigation is handled on the UI thread. The report only holds IDs
    /// and measurements from the model revision that was checked.
    pub(crate) fn paper_links(&self, app: &mut BimApp, ui: &mut egui::Ui, id: Id, compact: bool) -> bool {
        let Some(page) = self.pages.iter().find(|p| p.sheet == id) else { return false };
        let m = &app.session.model;
        let Some(sh) = m.sheet(id) else { return false };
        let first = if compact {
            if page.clean() {
                ui.label(format!("Лист {} · Замечаний нет", sh.number));
                return false;
            }
            ui.button(format!("К замечанию · {}", sh.number)).clicked()
        } else {
            false
        };
        if let Some((viewport, reason)) = &page.issue
            && (first || (!compact && ui.link(reason).clicked()))
        {
            app.set_tool(Tool::Modify);
            app.open_sheet(Sheet::Paper(id));
            app.fit();
            app.selection = viewport.iter().copied().collect();
            return true;
        }
        for &hit in &page.details {
            if first || (!compact && app.paper_conflict_link(ui, m, id, hit, None)) {
                app.show_paper_conflict(id, hit);
                return true;
            }
        }
        for mark in &page.marks {
            if first || (!compact && ui.link(format!("{} · {}", mark.reason(), mark.caption())).clicked()) {
                app.visit_sheet_mark(ui, mark.clone(), self.scope.clone(), self.revision);
                return true;
            }
        }
        false
    }
}

fn has_document_code(tb: &bimcraft_core::titleblock::TitleBlock) -> bool {
    tb.spds_form3 && tb.texts.iter().any(|t| bimcraft_core::titleblock::keys_in(&t.text).iter().any(|k| k == "PROJECT_NUMBER"))
}

fn suggested_set(m: &Model, sheet: Id) -> Option<String> {
    let g = m.guid(sheet);
    if let Some(owner) = m.numbering_set(g) {
        return Some(owner.to_owned());
    }
    let mut sets = m.print_sets.iter().filter(|(_, s)| s.views.contains(&g));
    let (first, _) = sets.next()?;
    sets.next().is_none().then(|| first.clone())
}

impl BimApp {
    // Keep the diagnostic out of the model and the drawing used by PDF and print.
    fn mark_pointer(&self, ui: &egui::Ui, point: P2, label: &str, paper: bool) {
        let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Middle, visit_key())).with_clip_rect(self.view_rect);
        let at = self.screen(point);
        let color = if paper { egui::Color32::from_rgb(144, 75, 0) } else { ui.visuals().warn_fg_color };
        let stroke = egui::Stroke::new(2., color);
        p.circle_stroke(at, 14., stroke);
        let area = self.view_rect.shrink(7.);
        let dark = crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian;
        let space = (at.x - area.left()).max(area.right() - at.x);
        let width = if dark { (space - 42.).clamp(50., 320.) } else { f32::INFINITY };
        let text = p.layout(label.to_owned(), egui::FontId::proportional(14.), color, width);
        let left = at.x + text.size().x + 48. > self.view_rect.right();
        let direction = egui::vec2(if left { -1. } else { 1. }, if at.y - 36. - text.size().y * 0.5 < area.top() { 1. } else { -1. });
        let end = at + direction * 36.;
        p.line_segment([at + direction * 10., end], stroke);
        let pos = end + egui::vec2(if left { -text.size().x - 6. } else { 6. }, -text.size().y * 0.5);
        let pos = if dark { pos.max(area.min).min((area.max - text.size()).max(area.min)) } else { pos };
        let bg = if paper { egui::Color32::from_rgb(255, 242, 222) } else { ui.visuals().panel_fill };
        p.rect(egui::Rect::from_min_size(pos, text.size()).expand(5.), 3., bg, stroke, egui::StrokeKind::Inside);
        p.galley(pos, text, color);
    }

    fn visit_sheet_mark(&mut self, ui: &egui::Ui, mark: Warning, scope: Option<String>, revision: Guid) {
        self.set_tool(Tool::Modify);
        self.open_sheet(Sheet::Plan(mark.view));
        self.selection.clear();
        let span = mark.focus_span(&self.session.model);
        self.canvas.show(mark.view, mark.at - span, mark.at + span);
        ui.data_mut(|d| d.insert_temp(visit_key(), Visit { scope: scope, revision, mark, affected: None, fixed: false }));
    }

    pub(super) fn mark_review(&mut self, ui: &mut egui::Ui) {
        let key = visit_key();
        let Some(mut visit) = ui.data(|d| d.get_temp::<Visit>(key)) else { return };
        let warning = &mut visit.mark;
        let revision = self.session.revision();
        let m = &self.session.model;
        if self.sheet != Sheet::Plan(warning.view) {
            ui.data_mut(|d| d.remove::<Visit>(key));
            return;
        }
        let Some(Element::Viewport(placement)) = m.elements.get(warning.viewport) else {
            ui.data_mut(|d| d.remove::<Visit>(key));
            return;
        };
        if m.elements.id(placement.sheet) != Some(warning.sheet) || m.elements.id(placement.view) != Some(warning.view) {
            ui.data_mut(|d| d.remove::<Visit>(key));
            return;
        }
        if visit.revision != revision
            && let Cause::Crowded { pair, kind, .. } = &mut warning.cause
        {
            let recheck = || {
                let drawing = sheet::draw_view(m, warning.view, placement.scale)?;
                Printed::new(&drawing, pair).pair(pair[0], pair[1])
            };
            let Some(result) = recheck() else {
                ui.data_mut(|d| d.remove::<Visit>(key));
                return;
            };
            visit.fixed = result.is_none();
            if let Some(updated) = result {
                *kind = updated;
            }
            visit.revision = revision;
        }
        if visit.revision != revision {
            // Keep the way back after a crop grip was dragged, only while the same mark and placement remain.
            let shown = || {
                let Cause::Crop { tag } = warning.cause else { return None };
                let Element::Tag(t) = m.elements.get(tag)? else { return None };
                if m.anchor(t.host)? + t.offset != warning.at || m.tag_text(t) != warning.text {
                    return None;
                }
                let drawing = sheet::draw_view(m, warning.view, placement.scale)?;
                if drawing.owners.contains(&Some(tag)) {
                    return Some(true);
                }
                let [lo, hi] = m.shown_crop(warning.view)?;
                let inside = |p: P2| (lo.0..=hi.0).contains(&p.0) && (lo.1..=hi.1).contains(&p.1);
                (!inside(warning.at) && inside(m.anchor(t.host)?) && drawing.owners.contains(&m.elements.id(t.host))).then_some(false)
            };
            let Some(fixed) = shown() else {
                ui.data_mut(|d| d.remove::<Visit>(key));
                return;
            };
            visit.fixed = fixed;
            visit.revision = revision;
        }
        let back = format!("{} · {}", t(msg!("Back to sheet")), m.sheet(warning.sheet).unwrap().number);
        if crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
            ui.label(format!("Масштаб на листе · {}", m.units.scale(placement.scale)));
        }
        if let Cause::Crowded { pair, ref names, .. } = warning.cause {
            if visit.fixed {
                ui.strong("Марки разнесены");
            } else {
                let description = if warning.text.chars().count() > 30 {
                    warning.reason().to_owned()
                } else {
                    format!("{} · {}", warning.text, warning.reason())
                };
                ui.colored_label(ui.visuals().warn_fg_color, description);
                let mut moving = None;
                ui.horizontal_wrapped(|ui| {
                    ui.label("Переместить");
                    if warning.text.chars().count() > 30 {
                        ui.end_row();
                        ui.spacing_mut().button_padding.x = 3.;
                    }
                    for (id, name) in pair.into_iter().zip(names) {
                        let Some(Element::Tag(tag)) = m.elements.get(id) else { continue };
                        let Some(host) = m.anchor(tag.host) else { continue };
                        let r = ui.add(egui::Button::new(name.as_str()).wrap());
                        if r.hovered() {
                            self.mark_pointer(ui, host, name, false);
                        }
                        if r.clicked() {
                            moving = Some((id, host + tag.offset));
                        }
                    }
                });
                if let Some((id, point)) = moving {
                    self.selection = vec![id];
                    self.set_tool(Tool::Move(Some(point)));
                }
            }
        } else if let Cause::Crop { .. } = warning.cause {
            if visit.fixed {
                ui.strong(format!("{} · Марка видна на листе", warning.text));
            } else {
                ui.colored_label(ui.visuals().warn_fg_color, format!("{} · {}", warning.text, warning.reason()));
                self.mark_pointer(ui, warning.at, &warning.text, false);
                if m.crop_of(warning.view).is_some() && m.crop_of(warning.view) == m.shown_crop(warning.view) {
                    ui.label("Растяните рамку вида за отмеченную точку.");
                } else {
                    ui.label("Проверьте границы области видимости плана.");
                }
            }
        } else if visit.fixed {
            ui.strong(format!("{} · {}", warning.text, t(msg!("Filter updated"))));
        } else if let Cause::Filters { filters: names, local } = &warning.cause {
            let color = ui.visuals().warn_fg_color;
            ui.colored_label(color, format!("{} · {}", warning.text, warning.reason()));
            ui.label(format!("{} · {}", t("Filter"), names.join(", ")));
            self.mark_pointer(ui, warning.at, &warning.text, false);
            if !*local {
                ui.weak(t(msg!("Shared view settings. Local changes unavailable.")));
            } else if let Some(count) = visit.affected {
                ui.label(format!("{} · {count}", t(msg!("Matching objects"))));
                if ui.button(t(msg!("Show in this view only"))).clicked() {
                    let mut filters = self.graphics_now().filters;
                    for f in &mut filters {
                        if names.contains(&f.filter) {
                            f.over.hidden = false;
                        }
                    }
                    if self.run("graphics", serde_json::json!({"view":warning.view,"filters":filters})).is_some() {
                        visit.fixed = true;
                        visit.revision = self.session.revision();
                    }
                }
            } else if ui.button(t(msg!("Edit view filter"))).clicked() {
                let mut affected = std::collections::BTreeSet::new();
                for name in names {
                    affected.extend(m.view_filters[name].matching(m));
                }
                visit.affected = Some(affected.len());
            }
        }
        if ui.button(back).clicked() {
            let report = check(&self.session.model, visit.revision, visit.scope.clone());
            ui.data_mut(|d| {
                d.remove::<Visit>(key);
                d.insert_temp(egui::Id::new("focus-sheet-review"), report);
            });
            self.open_sheet(Sheet::Paper(warning.sheet));
            self.selection.clear();
        } else {
            ui.data_mut(|d| d.insert_temp(key, visit));
        }
        ui.separator();
    }

    fn sheet_order(&mut self, ui: &mut egui::Ui, m: &Model, id: Id) {
        use bimcraft_core::printset::PrintSet;
        use serde_json::json;
        let guid = m.guid(id);
        let owner = m.numbering_set(guid);
        let sets: Vec<_> = m.print_sets.iter().filter(|(_, s)| s.views.contains(&guid)).collect();
        if sets.is_empty() {
            if ui.button("Комплекты печати…").on_hover_text("Включите лист в комплект для автоматической нумерации").clicked()
            {
                self.open_print_sets(None);
            }
            return;
        }
        for (name, set) in sets {
            if owner.is_some_and(|n| n != name) {
                continue;
            }
            let slots: Vec<_> = set.views.iter().enumerate().filter_map(|(i, &g)| m.sheet(g).map(|_| i)).collect();
            let Some(pos) = slots.iter().position(|&i| set.views[i] == guid) else { continue };
            ui.push_id(("number", name), |ui| {
                let auto = set.first_sheet.is_some();
                if ui.link(format!("{name} · {} из {}", pos + 1, slots.len())).on_hover_text("Изменить состав комплекта").clicked()
                {
                    self.open_print_sets(Some(name.clone()));
                }
                if auto {
                    let key = ui.id().with(("position", guid, &set.views));
                    let mut typed = ui.data_mut(|d| d.get_temp::<String>(key)).unwrap_or_default();
                    let mut target = None;
                    let mut enter = false;
                    ui.horizontal(|ui| {
                        for (label, to) in [("Выше", pos.checked_sub(1)), ("Ниже", Some(pos + 1))] {
                            let other = to.filter(|&i| i < slots.len());
                            let r = ui.add_enabled(other.is_some(), egui::Button::new(label));
                            if let Some(i) = other {
                                let next = m.sheet(set.views[slots[i]]).unwrap();
                                if r.on_hover_text(format!("Поменять местами с листом {} · {}", next.number, next.name)).clicked()
                                {
                                    target = Some(i);
                                }
                            }
                        }
                        if slots.len() > 2 {
                            let label = ui.label("На место");
                            let field = ui
                                .add(
                                    egui::TextEdit::singleline(&mut typed)
                                        .id(key.with("field"))
                                        .desired_width(40.)
                                        .event_filter(egui::EventFilter {
                                            escape: true,
                                            horizontal_arrows: true,
                                            vertical_arrows: true,
                                            ..Default::default()
                                        })
                                        .hint_text((pos + 1).to_string()),
                                )
                                .labelled_by(label.id)
                                .on_hover_text("Введите позицию в комплекте и нажмите Enter");
                            enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if field.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                                field.surrender_focus();
                                typed.clear();
                                ui.data_mut(|d| d.remove::<String>(key));
                            } else if field.changed() {
                                ui.data_mut(|d| d.insert_temp(key, typed.clone()));
                            }
                        }
                    });
                    if !typed.is_empty() {
                        match typed.trim().parse::<usize>().ok().filter(|n| (1..=slots.len()).contains(n)) {
                            Some(n) if n == pos + 1 => {
                                ui.label("Лист уже на этом месте");
                            }
                            Some(n) => {
                                let next = m.sheet(set.views[slots[n - 1]]).unwrap();
                                let side = if n <= pos { "Перед" } else { "После" };
                                ui.add(egui::Label::new(format!("{side} «{}»", next.name)).wrap());
                                if ui.button(format!("Переместить · лист {}", next.number)).clicked() || enter {
                                    target = Some(n - 1);
                                }
                            }
                            None => {
                                ui.colored_label(ui.visuals().warn_fg_color, format!("Укажите место от 1 до {}", slots.len()));
                            }
                        }
                    }
                    if let Some(to) = target {
                        // Shift only sheets. Other printable views stay on their original pages.
                        let mut views = set.views.clone();
                        for pair in slots[pos.min(to)..=pos.max(to)].windows(2) {
                            let (a, b) = (pair[0], pair[1]);
                            if to < pos {
                                views[b] = set.views[a];
                            } else {
                                views[a] = set.views[b];
                            }
                        }
                        views[slots[to]] = guid;
                        if self.run("print_set", json!({"name":name,"views":views})).is_some() {
                            ui.data_mut(|d| d.remove::<String>(key));
                        }
                    }
                }
                let caption = if auto { "Автонумерация" } else { "Нумерация по порядку" };
                ui.collapsing(caption, |ui| {
                    let key = ui.id().with((&set.first_sheet, &set.views));
                    let initial = set.first_sheet.clone().unwrap_or_else(|| {
                        let n = &m.sheet(set.views[slots[0]]).unwrap().number;
                        if PrintSet::number_at(n, 0).is_some() { n.clone() } else { "1".into() }
                    });
                    let mut first = ui.data_mut(|d| d.get_temp::<String>(key)).unwrap_or(initial);
                    ui.horizontal(|ui| {
                        let label = ui.label("Первый номер");
                        let edit = ui.add(egui::TextEdit::singleline(&mut first).desired_width(72.).char_limit(128)).labelled_by(label.id);
                        if edit.changed() {
                            ui.data_mut(|d| d.insert_temp(key, first.clone()));
                        }
                    });
                    let first = first.trim();
                    if let Some(last) = PrintSet::number_at(first, slots.len() - 1) {
                        ui.label(format!("Листы {first}–{last} · по порядку печати"));
                        if ui
                            .add_enabled(
                                set.first_sheet.as_deref() != Some(first),
                                egui::Button::new(if auto { "Применить" } else { "Включить автонумерацию" }),
                            )
                            .clicked()
                        {
                            self.run("print_set", json!({"name": name,"first_sheet":first}));
                        }
                    } else {
                        ui.label("Укажите номер с цифрами в конце");
                    }
                    if auto && ui.button("Ручная нумерация").clicked() {
                        self.run("print_set", json!({"name": name,"first_sheet":null}));
                    }
                });
            });
        }
    }

    /// Graph 1 is a document designation. The project number is its fallback, not a global edit target.
    fn document_code(&mut self, ui: &mut egui::Ui, m: &Model, id: Id, printed: &str) {
        use serde_json::json;
        let g = m.guid(id);
        let key = ui.id().with(("document-code", g));
        let open = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
        let draft = key.with(self.session.revision());
        let caption =
            if printed.is_empty() { "Указать обозначение".to_owned() } else { format!("Шифр · {printed}") };
        if ui.add(egui::Button::new(&caption).truncate()).on_hover_text(format!("Обозначение документа · {printed}")).clicked()
        {
            ui.data_mut(|d| {
                d.insert_temp(key, !open);
                d.remove::<(String, bool)>(draft);
            });
            return;
        }
        if !open {
            return;
        }
        let (mut value, mut all) = ui.data(|d| d.get_temp::<(String, bool)>(draft)).unwrap_or_else(|| (printed.to_owned(), false));
        let label = ui.label("Обозначение документа");
        let field = ui
            .add(
                egui::TextEdit::singleline(&mut value)
                    .id(draft)
                    .event_filter(egui::EventFilter { escape: true, horizontal_arrows: true, vertical_arrows: true, ..Default::default() })
                    .desired_width(f32::INFINITY)
                    .char_limit(bimcraft_core::titleblock::MAX_TEXT),
            )
            .labelled_by(label.id);
        if field.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            field.surrender_focus();
            ui.data_mut(|d| {
                d.remove::<(String, bool)>(draft);
                d.remove::<bool>(key);
            });
            return;
        }
        let mut targets = vec![id];
        if let Some(name) = m.numbering_set(g) {
            let sheets: Vec<_> = m.print_sets[name]
                .views
                .iter()
                .filter_map(|&guid| {
                    let target = m.elements.id(guid)?;
                    let tb = m.title_blocks.get(&m.sheet(target)?.title_block)?;
                    has_document_code(tb).then_some(target)
                })
                .collect();
            if sheets.len() > 1 {
                ui.checkbox(&mut all, format!("{name} · форма 3 · {}", sheets.len()));
                if all {
                    targets = sheets;
                }
            }
        }
        let overrides: Vec<_> = targets
            .iter()
            .filter_map(|&target| {
                let sheet = m.sheet(target)?;
                sheet.fields.get("PROJECT_NUMBER").filter(|old| !old.is_empty()).map(|_| sheet.number.as_str())
            })
            .collect();
        if !overrides.is_empty() {
            ui.add(egui::Label::new(format!("Задано на листах · {}", overrides.join(", "))).wrap());
        }
        let code = value.trim();
        let apply = if targets.len() == 1 { "На этот лист".into() } else { format!("На листы · {}", targets.len()) };
        let mut change = None;
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!code.is_empty() && (targets.len() > 1 || code != printed), egui::Button::new(apply)).clicked() {
                change = Some(json!(code));
            }
            if !overrides.is_empty() && ui.button("Из проекта").on_hover_text("Снять локальное обозначение на выбранных листах").clicked()
            {
                change = Some(serde_json::Value::Null);
            }
        });
        if let Some(new) = change {
            let edits = targets.iter().map(|&target| json!({"id":target,"fields":{"PROJECT_NUMBER":new}})).collect();
            if !self.run_all("Обозначение документа", "modify", edits).is_empty() {
                ui.data_mut(|d| {
                    d.remove::<(String, bool)>(draft);
                    d.remove::<bool>(key);
                });
            }
        } else {
            ui.data_mut(|d| d.insert_temp(draft, (value, all)));
        }
    }

    pub(crate) fn form3_family(m: &Model) -> (String, Option<serde_json::Value>) {
        use serde_json::json;
        let template = bimcraft_core::titleblock::form3::template();
        if let Some((name, _)) = m.title_blocks.iter().find(|(_, tb)| **tb == template) {
            (name.clone(), None)
        } else {
            let base = "СПДС · Форма 3";
            let name = (1..)
                .map(|i| if i == 1 { base.to_string() } else { format!("{base} ({i})") })
                .find(|name| !m.title_blocks.contains_key(name))
                .unwrap();
            let mut params = json!(template);
            params["name"] = json!(name);
            (name, Some(params))
        }
    }

    fn apply_form3(&mut self, m: &Model, id: Id) {
        use serde_json::json;
        let (name, template) = Self::form3_family(m);
        let mut commands = Vec::new();
        if let Some(params) = template {
            commands.push(("title_block", params));
        }
        commands.push(("modify", json!({"id":id,"title_block":name})));
        self.status = match self.exec_batch("СПДС · Форма 3", &commands) {
            Ok(_) => crate::Status::default(),
            Err(text) => crate::Status { text, error: true },
        };
    }

    pub(crate) fn new_form3_sheet(&mut self, m: &Model, after: Option<(Id, &str)>, plan: Option<(Id, &str)>) {
        use serde_json::json;
        // Script parameters beginning with @ or $ must stay literal project data.
        let literal = |v: &str| match v.chars().next() {
            Some(c @ ('@' | '$')) => format!("{c}{v}"),
            _ => v.to_owned(),
        };
        let (family, template) = Self::form3_family(m);
        let mut script = String::new();
        let row = usize::from(template.is_some());
        if let Some(params) = template {
            script.push_str(&format!("title_block {params}\n"));
        }
        let mut paper = json!({"name":"Чертёж","size":"A3","title_block":literal(&family)});
        let mut place = String::new();
        if let Some((view, format)) = plan {
            let Some((scale, at)) = sheet::fit_new_form3_plan(m, view, format) else {
                self.status = crate::Status {
                    text: format!("План с подписью не помещается на {}. Измените формат или границы плана.", format.replace('A', "А")),
                    error: true,
                };
                return;
            };
            paper["size"] = json!(format);
            paper["name"] = json!(literal(&self.view_display_name(Sheet::Plan(view))));
            place = format!("\nplace {}", json!({"sheet":"@paper.id","view":view,"scale":scale,"at":at}));
        }
        let mut insert = String::new();
        if let Some((id, name)) = after {
            let set = &m.print_sets[name];
            let mut views = Vec::new();
            for &g in &set.views {
                let Some(view) = m.elements.id(g) else { return };
                views.push(json!(view));
                if view == id {
                    views.push(json!("@paper.id"));
                }
            }
            let source = m.sheet(id).unwrap();
            if m.title_blocks.get(&source.title_block).is_some_and(has_document_code)
                && let Some(code) = source.fields.get("PROJECT_NUMBER")
            {
                paper["fields"] = json!({"PROJECT_NUMBER":literal(code)});
            }
            insert = format!("\nprint_set {}", json!({"name":literal(name),"views":views}));
        }
        script.push_str(&format!("@paper = sheet {paper}{place}{insert}"));
        match self.exec_script(&script) {
            Ok(rows) => {
                self.status = crate::Status::default();
                if let Some(id) = rows[row]["id"].as_u64() {
                    self.set_tool(Tool::Modify);
                    self.selection.clear();
                    self.open_sheet(Sheet::Paper(id));
                }
            }
            Err(text) => self.status = crate::Status { text, error: true },
        }
    }

    /// In the dark Russian workspace, reach the current sheet's stamp without selecting its frame.
    pub(super) fn paper_fields(&mut self, ui: &mut egui::Ui, id: Id) {
        let m = self.session.model.clone();
        let Some(paper) = m.sheet(id) else { return };
        egui::ScrollArea::vertical().id_salt(("focus-sheet-fields", id)).max_height(ui.available_height().max(40.)).show(ui, |ui| {
            if self.paper_format(ui, &m, id) {
                return;
            }
            ui.add(egui::Label::new(&paper.name).wrap());
            self.sheet_order(ui, &m, id);
            let mut views = m
                .on_sheet(id)
                .into_iter()
                .filter_map(|vp| {
                    let Element::Viewport(v) = m.elements.get(vp)? else { return None };
                    let name = crate::lang::level_label(m.view_name(v.view)?);
                    let caption = if matches!(m.elements.get(v.view), Some(Element::Schedule(_) | Element::PanelSchedule(_))) {
                        name.into_owned()
                    } else {
                        format!("{} · {name}", m.units.scale(v.scale))
                    };
                    Some((vp, caption))
                })
                .peekable();
            if views.peek().is_some() {
                ui.separator();
                ui.strong("Виды на листе");
                for (vp, caption) in views {
                    if ui.add(egui::Link::new(caption)).on_hover_text("Выделить размещение на листе").clicked() {
                        self.set_tool(Tool::Modify);
                        self.selection = vec![vp];
                    }
                }
            }
            if paper.has_no_title_block() {
                ui.colored_label(ui.visuals().warn_fg_color, "Рамка и основная надпись отключены");
            } else if paper.title_block.is_empty() {
                ui.label("Упрощённая надпись");
                if matches!(paper.size.trim_start_matches("ISO ").trim(), "A0" | "A1" | "A2" | "A3")
                    && ui
                        .button("Чертёж · Форма 3 СПДС")
                        .on_hover_text("Применить к этому листу рамку и основную надпись 185 × 55 мм")
                        .clicked()
                {
                    self.apply_form3(&m, id);
                    return;
                }
            }
            if let Some(tb) = m.title_blocks.get(&paper.title_block) {
                if tb.spds_form3 {
                    let values = sheet::title_values(&m, id);
                    ui.horizontal_wrapped(|ui| {
                        ui.strong("Форма 3");
                        if ui.button("Реквизиты проекта…").clicked() {
                            self.open_project_info();
                        }
                    });
                    if m.numbering_set(m.guid(id)).is_none() {
                        ui.label("Для графы «Листов» включите нумерацию комплекта.");
                    } else if values["SHEET_NUMBER"].is_empty() {
                        ui.label("Один лист · графа «Лист» пустая");
                    } else if !values["SHEET_COUNT"].is_empty() {
                        ui.label(format!("Лист {} · Листов {}", values["SHEET_NUMBER"], values["SHEET_COUNT"]));
                    }
                    if has_document_code(tb) {
                        self.document_code(ui, &m, id, &values["PROJECT_NUMBER"]);
                    }
                    // Measuring the placed views can require drawing the plans. Only repeat after edits.
                    let key = egui::Id::new(("form3-layout", m.guid(id)));
                    let rev = self.session.revision();
                    let cached = ui.data(|d| d.get_temp::<(Guid, Option<String>)>(key));
                    let issue = match cached {
                        Some((r, issue)) if r == rev => issue,
                        _ => {
                            let issue =
                                sheet::check_layout_in(&m, id, bimcraft_core::language::Language::Russian).err().map(|(_, reason)| reason);
                            ui.data_mut(|d| d.insert_temp(key, (rev, issue.clone())));
                            issue
                        }
                    };
                    if let Some(reason) = issue {
                        ui.colored_label(ui.visuals().warn_fg_color, reason);
                    }
                }
                // Resolve only placeholders actually printed by this template. No geometry or PDF changes.
                let used: std::collections::BTreeSet<_> =
                    tb.texts.iter().flat_map(|line| bimcraft_core::titleblock::keys_in(&line.text)).collect();
                for (key, label, expected) in [("SHEET_NUMBER", "Номер", &paper.number), ("SHEET_NAME", "Название", &paper.name)]
                {
                    if used.contains(key)
                        && (key != "SHEET_NUMBER" || m.numbering_set(m.guid(id)).is_none())
                        && let Some(printed) =
                            paper.fields.get(key).or_else(|| m.title_values.get(key)).filter(|s| !s.is_empty() && *s != expected)
                    {
                        ui.colored_label(ui.visuals().warn_fg_color, format!("{label} в основной надписи · {printed}"));
                    }
                }
                let mut project = tb
                    .fields
                    .iter()
                    .filter(|f| f.scope == bimcraft_core::titleblock::Scope::Project && used.contains(&f.key.to_ascii_uppercase()))
                    .peekable();
                if project.peek().is_some() {
                    ui.separator();
                    ui.strong("Общие поля проекта");
                    for f in project {
                        let v = m.title_values.get(&f.key.to_ascii_uppercase()).filter(|s| !s.is_empty()).unwrap_or(&f.default);
                        if v.trim().is_empty() {
                            ui.colored_label(ui.visuals().warn_fg_color, format!("{} · не заполнено", f.shown()));
                        } else {
                            ui.add(egui::Label::new(format!("{} · {v}", f.shown())).wrap());
                        }
                    }
                }
            }
            ui.separator();
            self.sheet_title_block(ui, &m, &[id]);
        });
    }

    pub(super) fn sheet_review(&mut self, ui: &mut egui::Ui) -> bool {
        ui.data_mut(|d| d.remove::<Visit>(visit_key()));
        let key = egui::Id::new("focus-sheet-review");
        let revision = self.session.revision();
        let m = &self.session.model;
        let Sheet::Paper(current) = self.sheet else { return false };
        let dark = crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian;
        let mut report = ui.data(|d| d.get_temp::<Arc<Review>>(key)).filter(|r| r.revision == revision);
        if dark
            && let [id] = self.selection.as_slice()
            && matches!(m.elements.get(*id), Some(Element::Viewport(_)))
            && let Some(review) = &report
            && review.count > 0
            && (ui.available_height() < 450. || egui::TextStyle::Body.resolve(ui.style()).size > 14.)
        {
            if ui.button(format!("К замечаниям · {}", review.count)).clicked() {
                self.selection.clear();
            }
            return false;
        }
        let has_sets = dark && !m.print_sets.is_empty();
        let mut scope = None;
        let mut refresh = false;
        if has_sets {
            let choice = key.with(("scope", m.guid(current)));
            scope = report
                .as_ref()
                .map(|r| r.scope.clone())
                .or_else(|| ui.data(|d| d.get_temp::<Option<String>>(choice)))
                .unwrap_or_else(|| suggested_set(m, current))
                .filter(|name| m.print_sets.contains_key(name));
            let old = scope.clone();
            let title = scope.as_ref().map_or_else(|| "Все листы проекта".to_string(), |name| format!("Комплект · {name}"));
            ui.menu_button(title, |ui| {
                if ui.selectable_value(&mut scope, None, "Все листы проекта").clicked() {
                    ui.close();
                }
                for (name, set) in &m.print_sets {
                    if set.views.iter().any(|&g| m.sheet(g).is_some())
                        && ui.selectable_value(&mut scope, Some(name.clone()), name).clicked()
                    {
                        ui.close();
                    }
                }
            });
            if scope != old {
                ui.data_mut(|d| d.insert_temp(choice, scope.clone()));
                refresh = report.is_some();
            }
        }
        if ui.button(t(msg!("Check sheet set"))).clicked() || refresh {
            let checked = check(m, revision, scope);
            ui.data_mut(|d| d.insert_temp(key, checked.clone()));
            report = Some(checked);
        }
        let Some(report) = report else { return false };
        let count = report.count;
        let many = dark && count > 1;
        let grouped = has_sets && report.pages.len() > 1;
        let expanded = (many || grouped) && self.selection.is_empty();
        let compact = grouped && expanded && ui.available_width() < 250. && egui::TextStyle::Body.resolve(ui.style()).size > 14.;
        let close = ui
            .horizontal(|ui| {
                if grouped {
                    let title = format!("Листов {} · Замечаний {count}", report.pages.len());
                    let width = (ui.available_width() - 31. - ui.spacing().item_spacing.x).max(1.);
                    ui.allocate_ui_with_layout(egui::vec2(width, 30.), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(width);
                        let title = egui::RichText::new(title).strong();
                        ui.add(egui::Label::new(if compact { title.small() } else { title }).wrap());
                    });
                } else if many {
                    ui.strong(format!("Замечания · {count}"));
                } else {
                    ui.strong(format!("{} · {}", t(msg!("Sheet layouts")), report.pages.len()));
                }
                if super::chrome::button(ui, crate::icons::Icon::Close, "Close", false).clicked() {
                    ui.data_mut(|d| d.remove::<Arc<Review>>(key));
                    return true;
                }
                false
            })
            .inner;
        if close {
            return false;
        }
        if count == 0 {
            ui.label(t(msg!("No layout errors found")));
            if crate::style::dark_focus() && crate::lang::get() == crate::lang::Lang::Russian {
                ui.label("Основные надписи и состав документов сверьте вручную.");
            }
            if !grouped {
                return false;
            }
        }
        let section = key.with(&report.scope);
        let filter_key = section.with("issues");
        let mut only = ui.data(|d| d.get_temp::<bool>(filter_key)).unwrap_or(false);
        if grouped && count > 0 && report.pages.iter().any(Page::clean) {
            if ui.checkbox(&mut only, "Только с замечаниями").changed() {
                ui.data_mut(|d| d.insert_temp(filter_key, only));
            }
        } else {
            only = false;
        }
        let mut jump = None;
        let mut open = None;
        let mut mark = None;
        let mut detail_jump = None;
        let mut pinpoint = None;
        let height = if expanded { ui.available_height().max(60.) } else { 160. };
        let selected_key = section.with(("marked", revision));
        let selected = ui.data(|d| d.get_temp::<(Id, usize)>(selected_key));
        let mut best = 0;
        egui::ScrollArea::vertical().id_salt((section, only)).max_height(height).show(ui, |ui| {
            if compact {
                ui.spacing_mut().item_spacing.y = 2.;
            }
            let mut first = true;
            for page in &report.pages {
                let sheet = &page.sheet;
                let clean = page.clean();
                if clean && (only || !grouped) {
                    continue;
                }
                if !first && (grouped || many) {
                    ui.separator();
                }
                first = false;
                if grouped {
                    let Some(sh) = m.sheet(*sheet) else { continue };
                    let title = format!("Лист {} · {}", sh.number, sh.name);
                    if ui.link(title).clicked() {
                        open = Some(*sheet);
                    }
                    if clean {
                        let status = egui::RichText::new("Замечаний нет").weak();
                        ui.label(if compact { status.small() } else { status });
                    }
                }
                if let Some((viewport, reason)) = &page.issue
                    && ui.link(reason).clicked()
                {
                    jump = Some((*sheet, *viewport));
                }
                for &hit in &page.details {
                    let number = m.sheet(*sheet).filter(|_| !grouped && report.pages.len() > 1).map(|sh| sh.number.as_str());
                    if self.paper_conflict_link(ui, m, *sheet, hit, number) {
                        detail_jump = Some((*sheet, hit));
                    }
                }
                for (i, w) in page.marks.iter().enumerate() {
                    let index = (page.sheet, i);
                    if many && (i > 0 || page.issue.is_some() || !page.details.is_empty()) {
                        ui.separator();
                    }
                    let number = &m.sheet(w.sheet).unwrap().number;
                    let name = self.view_display_name(Sheet::Plan(w.view));
                    let Some(Element::Viewport(v)) = m.elements.get(w.viewport) else { continue };
                    let scale = m.units.scale(v.scale);
                    let row = ui.push_id(index, |ui| {
                        if many {
                            ui.colored_label(ui.visuals().warn_fg_color, format!("{number} · {scale} · {}", w.reason()));
                            ui.add(egui::Label::new(w.caption()).wrap());
                            if let Cause::Filters { filters, .. } = &w.cause {
                                ui.label(filters.join(", "));
                            }
                            ui.add(egui::Button::new(format!("Показать · {name}")).wrap())
                        } else {
                            ui.colored_label(ui.visuals().warn_fg_color, format!("{number} · {} · {}", w.text, w.reason()));
                            let detail = if let Cause::Filters { filters, .. } = &w.cause { filters.join(", ") } else { scale };
                            ui.label(format!("{name} · {detail}"));
                            ui.button(t(msg!("Show in view")))
                        }
                    });
                    if row.inner.clicked() {
                        mark = Some(w.clone());
                    }
                    if self.sheet == Sheet::Paper(w.sheet) && ui.is_rect_visible(row.response.rect) {
                        let score = if row.response.contains_pointer() || row.inner.hovered() {
                            5
                        } else if row.inner.has_focus() {
                            4
                        } else if selected == Some(index) {
                            3
                        } else if ui.clip_rect().contains(row.inner.rect.center()) {
                            2
                        } else {
                            1
                        };
                        if score > best {
                            pinpoint = Some((index, w));
                            best = score;
                        }
                    }
                }
            }
        });
        if let Some((index, w)) = pinpoint {
            ui.data_mut(|d| d.insert_temp(selected_key, index));
            self.mark_pointer(ui, w.on_paper, &w.caption(), true);
        }
        if let Some(mark) = mark {
            self.visit_sheet_mark(ui, mark, report.scope.clone(), revision);
        } else if let Some((sheet, hit)) = detail_jump {
            self.show_paper_conflict(sheet, hit);
        } else if let Some(sheet) = open {
            self.open_sheet(Sheet::Paper(sheet));
            self.selection.clear();
        } else if let Some((sheet, viewport)) = jump {
            self.set_tool(Tool::Modify);
            self.open_sheet(Sheet::Paper(sheet));
            self.fit();
            self.selection = viewport.into_iter().collect();
        }
        expanded
    }
}
