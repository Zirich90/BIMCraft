//! The Focus navigator shares the current document, selection and inspector.
mod calculations;
mod issues;
use super::{BimApp, Element, Guid, Model, Tool, pick, t};
use crate::{Sheet, lang};
use bimcraft_core::{
    low_voltage::network::directory::{Kind, Node, directory},
    model::Id,
};
use bimcraft_i18n::msg;
pub(crate) use calculations::Calculations;
use egui::{Button, Color32, Ui};
pub(crate) use issues::Review;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Weak},
};

pub(crate) const HIGHLIGHT: Color32 = Color32::from_rgb(255, 182, 64);

#[derive(Default)]
pub(crate) struct NetworkView {
    source: Weak<Model>,
    line: Option<Id>,
    preview: Option<(String, Arc<BTreeSet<Id>>)>,
    pub(crate) visibility: Option<Visibility>,
}

#[derive(Clone, PartialEq)]
pub(crate) enum Visibility {
    Hide(Arc<BTreeSet<Id>>),
    Isolate(Arc<BTreeSet<Id>>),
}

impl Visibility {
    pub(crate) fn hides(&self, id: Id) -> bool {
        match self {
            Self::Hide(ids) => ids.contains(&id),
            Self::Isolate(ids) => !ids.contains(&id),
        }
    }
}

struct Row {
    title: String,
    search: String,
    id: Option<Id>,
    line: Option<Id>,
    branch: Option<Id>,
    ids: Arc<BTreeSet<Id>>,
    open: bool,
    children: Vec<Row>,
}

impl Row {
    fn new(m: &Model, node: &Node, system: &str, line: Option<Id>, marks: &BTreeMap<Guid, String>) -> Self {
        let line = if let Kind::Line(id) = node.kind { Some(id) } else { line };
        let mut key = system;
        let mut line_marks = BTreeMap::new();
        let mut extra = String::new();
        let ids = Arc::new(node.object().map_or_else(|| node.ids(), |id| BTreeSet::from([id])));
        let title = match &node.kind {
            Kind::Root => format!("{} · {}", t(msg!("Unique objects")), ids.len()),
            Kind::System(code) => {
                key = code;
                let name = if code.is_empty() { t(msg!("No system")) } else { pick::system_label(code) };
                extra = code.clone();
                format!("{name} · {}", ids.len())
            }
            Kind::Line(id) => {
                let mut label = format!("#{id}");
                if let Some(Element::ElectricalLine(l)) = m.elements.get(*id) {
                    line_marks.extend(l.order(m).into_iter().zip(l.marks(m)));
                    let shape = if l.ring_to.is_some() { t(msg!("Ring line")) } else { t(msg!("Radial line")) };
                    label = format!("{shape}  #{id}");
                    if !l.mark_prefix.is_empty() {
                        label.push_str(&format!(" · {}", l.mark_prefix));
                    }
                    if !l.system.is_empty() && !l.system.eq_ignore_ascii_case(system) && l.system != pick::system_label(system) {
                        label.push_str(&format!(" · {}", l.system));
                    }
                    for &g in &l.terminals {
                        if let Some(Element::ElectricalTerminal(port)) = m.elements.get(g) {
                            extra.push_str(&format!(" {}", port.name));
                        }
                    }
                }
                label
            }
            Kind::Branch(from) => format!("{} #{from}", t(msg!("Branch from"))),
            Kind::Unlinked => t(msg!("Without a line")).into(),
            Kind::Devices | Kind::Cables | Kind::Carriers => {
                let name = match node.kind {
                    Kind::Devices => t(msg!("Devices")),
                    Kind::Cables => t(msg!("Cables")),
                    _ => t(msg!("Cable carrier")),
                };
                format!("{name} · {}", node.children.len())
            }
            Kind::Object(id) | Kind::SharedCarrier(id) => {
                let e = m.elements.get(*id);
                let mut parts = Vec::new();
                let mark = e.and_then(Element::params).and_then(|p| p.get("Mark")).and_then(|v| v.as_str()).filter(|s| !s.is_empty());
                let local = marks.get(&m.guid(*id)).map(String::as_str);
                if let Some(mark) = mark.or(local) {
                    parts.push(mark);
                }
                if let Some(local) = local {
                    extra.push_str(local);
                }
                match e {
                    Some(Element::Component(c)) => {
                        if let Some(i) = c.systems.iter().position(|p| p.code() == system) {
                            parts.push(if i == 0 { t(msg!("Primary system")) } else { t(msg!("Additional system")) });
                        }
                        parts.push(t(&c.family));
                        extra.push_str(&format!(" {} {} {}", c.family, c.type_name, t(&c.type_name)));
                    }
                    Some(Element::Wire(w) | Element::CableCarrier(w)) => {
                        if matches!(node.kind, Kind::SharedCarrier(_)) {
                            parts.push(t(msg!("Shared carrier")));
                        }
                        parts.push(if w.cable.is_empty() { t(&w.type_name) } else { &w.cable });
                        extra.push_str(&format!(" {}", w.type_name));
                    }
                    _ => {}
                }
                format!("#{id}  {}", parts.join(" · "))
            }
        };
        let marks = if matches!(node.kind, Kind::Line(_)) { &line_marks } else { marks };
        let children = node.children.iter().map(|n| Self::new(m, n, key, line, marks)).collect();
        Self {
            search: format!("{title} {extra}").to_lowercase(),
            title,
            id: node.object(),
            line,
            branch: if let Kind::Line(id) = node.kind { Some(id) } else { None },
            ids,
            open: !matches!(node.kind, Kind::Line(_) | Kind::Object(_)),
            children,
        }
    }

    fn hit(&self, q: &str) -> bool {
        if let Some(id) = q.strip_prefix('#').and_then(|v| v.parse::<Id>().ok()) {
            return self.id.or(self.branch) == Some(id);
        }
        self.search.contains(q)
    }

    fn matches(&self, q: &str) -> bool {
        self.hit(q) || self.children.iter().any(|r| r.matches(q))
    }

    fn show<'a>(&'a self, ui: &mut Ui, q: &str, selection: &[Id], chosen: &mut Option<&'a Self>) {
        let filter = if self.hit(q) { "" } else { q };
        let body = |ui: &mut Ui| {
            for (i, row) in self.children.iter().enumerate() {
                if filter.is_empty() || row.matches(filter) {
                    ui.push_id(i, |ui| row.show(ui, filter, selection, chosen));
                }
            }
        };
        let selected = self.id.is_some_and(|id| selection.contains(&id));
        let pick = |ui: &mut Ui| ui.add(Button::selectable(selected, &self.title).truncate()).on_hover_text(&self.title).clicked();
        let clicked = if self.children.is_empty() {
            pick(ui)
        } else {
            let key = ui.make_persistent_id("network-row");
            let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), key, self.open);
            if !q.is_empty() {
                state.set_open(true);
            }
            state.show_header(ui, pick).body(body).1.inner
        };
        if clicked {
            *chosen = Some(self);
        }
    }
}

impl BimApp {
    pub(crate) fn network_view(&self) -> Option<&NetworkView> {
        (self.interface == crate::settings::Interface::Engineer
            && matches!(self.sheet, Sheet::Plan(_) | Sheet::View3D)
            && std::ptr::eq(self.network_view.source.as_ptr(), Arc::as_ptr(&self.session.model)))
        .then_some(&self.network_view)
    }

    pub(crate) fn network_highlight(&self) -> Option<&BTreeSet<Id>> {
        self.network_view()?.preview.as_ref().map(|(_, ids)| ids.as_ref())
    }

    pub(super) fn system_directory(&mut self, ui: &mut Ui) {
        let revision = self.session.revision();
        if !std::ptr::eq(self.network_view.source.as_ptr(), Arc::as_ptr(&self.session.model)) {
            self.network_view = NetworkView { source: Arc::downgrade(&self.session.model), ..NetworkView::default() };
        }
        self.network_view_actions(ui);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.network_highlight().is_some(), Button::new(t(msg!("Select branch"))))
                .on_disabled_hover_text(t(msg!("Select a network branch first")))
                .on_hover_text(t(msg!("Ctrl-click a row to add or remove it from the selection.")))
                .clicked()
                && let Some(ids) = self.network_highlight()
            {
                let selection = ids.iter().copied().collect();
                self.set_tool(Tool::Modify);
                self.selection = selection;
            }
            if ui
                .add_enabled(!self.selection.is_empty(), Button::new(t(msg!("Edit group"))))
                .on_disabled_hover_text(t(msg!("Select objects first")))
                .clicked()
            {
                self.network_group = Some(crate::low_voltage_ui::group::Editor::new(revision, &self.session.model, &self.selection));
            }
        });
        let (mark, calculate) = ui
            .horizontal_wrapped(|ui| (ui.button(t(msg!("Network marking"))).clicked(), ui.button(t(msg!("Live calculations"))).clicked()))
            .inner;
        if mark || calculate {
            let preferred = if let Some(line) = self.network_view.line {
                vec![line]
            } else {
                self.network_highlight().map(|ids| ids.iter().copied().collect()).unwrap_or_else(|| self.selection.clone())
            };
            if mark {
                self.open_network_marking(&preferred);
            } else {
                self.open_calculations(&preferred);
                self.show_calculation_page();
            }
        }
        if ui.button(t(msg!("Network issues"))).clicked() {
            self.open_network_issues();
        }
        let m = &self.session.model;
        let key = ui.make_persistent_id(("system-directory", m.uid));
        let cache = ui.data(|d| d.get_temp::<(Guid, lang::Lang, Arc<Row>)>(key));
        let tree = if let Some((rev, language, tree)) = cache
            && rev == revision
            && language == lang::get()
        {
            tree
        } else {
            let tree = Arc::new(Row::new(m, &directory(m), "", None, &BTreeMap::new()));
            ui.data_mut(|d| d.insert_temp(key, (revision, lang::get(), tree.clone())));
            tree
        };
        let mut query = std::mem::take(&mut self.network_search);
        let previous = query.clone();
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut query).desired_width(183.).hint_text(t(msg!("Mark, name or number"))));
            if ui.small_button("×").on_hover_text(t(msg!("Clear the Search"))).clicked() {
                query.clear();
            }
            if ui
                .add_enabled(self.selection.len() == 1, Button::new(t(msg!("Find selection"))))
                .on_disabled_hover_text(t(msg!("Select one object first")))
                .clicked()
            {
                query = format!("#{}", self.selection[0]);
            }
        });
        let q = query.trim().to_lowercase();
        let mut scroll = egui::ScrollArea::vertical().id_salt(key).auto_shrink([false, true]);
        if previous != query {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        self.network_search = query;
        ui.weak(&tree.title);
        ui.separator();
        let mut chosen = None;
        scroll.show(ui, |ui| {
            ui.spacing_mut().indent = 13.;
            let mut found = false;
            for (i, row) in tree.children.iter().enumerate() {
                if row.matches(&q) {
                    found = true;
                    ui.push_id(i, |ui| row.show(ui, &q, &self.selection, &mut chosen));
                }
            }
            if !found {
                ui.weak(t(msg!("No matching objects")));
            }
        });
        let Some(row) = chosen else { return };
        self.network_view.line = row.line;
        self.network_view.preview = Some((row.title.clone(), Arc::clone(&row.ids)));
        if ui.input(|i| i.modifiers.command) {
            let mut ids: BTreeSet<_> = self.selection.iter().copied().collect();
            if row.ids.is_subset(&ids) {
                ids.retain(|id| !row.ids.contains(id));
            } else {
                ids.extend(row.ids.iter().copied());
            }
            self.set_tool(Tool::Modify);
            self.selection = ids.into_iter().collect();
            return;
        }
        if let Some(id) = row.id
            && let Some(level) = m.elements.get(id).and_then(|e| m.level_of(e)).and_then(|g| m.elements.id(g))
        {
            self.set_tool(Tool::Modify);
            if self.sheet != Sheet::View3D && self.sheet != Sheet::Plan(level) {
                self.open_sheet(Sheet::Plan(level));
            }
            self.selection = vec![id];
            self.focus_show_properties = Some(id);
        }
    }

    fn network_view_actions(&mut self, ui: &mut Ui) {
        let available = self.network_view().is_some();
        let net = &mut self.network_view;
        ui.horizontal(|ui| {
            for (label, isolate) in [(msg!("Isolate network"), true), (msg!("Hide network"), false)] {
                let active =
                    matches!((&net.visibility, isolate), (Some(Visibility::Isolate(_)), true) | (Some(Visibility::Hide(_)), false));
                if ui
                    .add_enabled(available && net.preview.is_some(), Button::selectable(active, t(label)))
                    .on_disabled_hover_text(t(if available {
                        msg!("Select a network branch first")
                    } else {
                        msg!("Available on a plan or in 3D")
                    }))
                    .clicked()
                    && let Some((_, ids)) = &net.preview
                {
                    let mode = if isolate { Visibility::Isolate(Arc::clone(ids)) } else { Visibility::Hide(Arc::clone(ids)) };
                    self.selection.retain(|id| !mode.hides(*id));
                    net.visibility = Some(mode);
                }
            }
        });
        ui.horizontal(|ui| {
            if ui
                .add_enabled(net.visibility.is_some(), Button::new(t(msg!("Restore network visibility"))))
                .on_disabled_hover_text(t(msg!("No temporary changes in this view")))
                .clicked()
            {
                net.visibility = None;
            }
            if ui
                .add_enabled(net.preview.is_some(), Button::new(t(msg!("Clear network highlight"))))
                .on_disabled_hover_text(t(msg!("Select a network branch first")))
                .clicked()
            {
                net.line = None;
                net.preview = None;
            }
        });
        // This row belongs to the header even when a revision invalidates the preview.
        let title = net.preview.as_ref().map_or(" ", |(title, _)| title.as_str());
        ui.add(egui::Label::new(egui::RichText::new(title).color(HIGHLIGHT)).truncate()).on_hover_text(title);
    }
}

impl BimApp {
    pub(super) fn port_connections(&mut self, ui: &mut Ui, guid: Guid) {
        let m = self.session.model.clone();
        for (&id, e) in m.elements.iter() {
            match e {
                Element::ElectricalLine(line) if line.terminals.contains(&guid) => {
                    let report = bimcraft_core::low_voltage::load::line_report(&m, id);
                    ui.horizontal_wrapped(|ui| {
                        if ui.link(format!("{} #{id}", t(msg!("Line")))).clicked() {
                            if report.is_some() {
                                self.open_issue_calculation(id);
                                self.show_calculation_page();
                            } else {
                                self.selection = vec![id];
                            }
                        }
                        ui.label(&line.mark_prefix);
                    });
                    if let Some(r) = report {
                        ui.weak(t(msg!("Line total")));
                        calculations::line_totals(ui, &r);
                    }
                }
                Element::Wire(w) if w.feeder.is_none() && w.connections.iter().any(|c| c.terminal == Some(guid)) => {
                    ui.horizontal_wrapped(|ui| {
                        if ui.link(format!("{} #{id}", t(msg!("Cable")))).clicked() {
                            self.selection = vec![id];
                        }
                        for c in &w.connections {
                            if c.terminal != Some(guid)
                                && let Some(peer) = m.elements.id(c.device)
                            {
                                let name = match c.terminal.and_then(|g| m.elements.get(g)) {
                                    Some(Element::ElectricalTerminal(p)) => &p.name,
                                    _ => "",
                                };
                                if ui.link(format!("→ #{peer} {name}")).clicked() {
                                    self.selection = vec![peer];
                                }
                            }
                        }
                    });
                }
                _ => {}
            }
        }
    }
}
