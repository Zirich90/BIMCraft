//! A view of the project's actual types. ODS synchronization remains in the catalogue dialog.
use super::passport::{PURPOSES, system_label};
use super::{BimApp, Guid, Model, Tool, shape, symbols, t};
use crate::popup;
use bimcraft_core::{
    family::{Family, Mark},
    files,
    library::Kind,
};
use bimcraft_i18n::msg;
use egui::{Ui, vec2};
use std::{
    collections::BTreeSet,
    sync::{Arc, Weak},
};

struct Item {
    family: String,
    ty: String,
    guid: Guid,
    title: String,
    maker: String,
    detail: String,
    search: String,
    lines: Option<Vec<Vec<egui::Pos2>>>,
}

#[derive(Default)]
pub(crate) struct Browser {
    project: u64,
    model: Weak<Model>,
    items: Vec<Item>,
    makers: BTreeSet<String>,
    query: String,
    maker: String,
    selected: Option<Guid>,
}

impl Browser {
    fn refresh(&mut self, model: &Arc<Model>) {
        let current = Arc::downgrade(model);
        if self.model.ptr_eq(&current) {
            return;
        }
        self.model = current;
        self.items.clear();
        self.makers.clear();
        for (name, f) in &model.families {
            if f.is_annotation() {
                continue;
            }
            for ty in f.types.keys() {
                let key = format!("{name}: {ty}");
                let Some(entry) = model.library.id(&Kind::FamilyType, &key).and_then(|id| model.library.get(id)) else { continue };
                if entry.placeholder {
                    continue;
                }
                let product = entry.product.as_ref();
                let maker = product.map(|p| p.manufacturer.trim()).unwrap_or_default().to_owned();
                if !maker.is_empty() {
                    self.makers.insert(maker.clone());
                }
                let detail = product
                    .map(|p| {
                        [maker.as_str(), &p.brand, &p.article, &p.description]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(" · ")
                    })
                    .unwrap_or_default();
                let title = format!("{} · {}", t(name), super::placement::type_label(ty));
                let search = format!("{key} {title} {detail}").to_lowercase();
                self.items.push(Item { family: name.clone(), ty: ty.clone(), guid: entry.guid, title, maker, detail, search, lines: None });
            }
        }
        if !self.makers.contains(&self.maker) {
            self.maker.clear();
        }
        self.items.sort_by_key(|i| {
            (!model.families[&i.family].device_passports.contains_key(&i.ty), symbols::starter(model, &i.family).is_none())
        });
    }

    fn list(&mut self, ui: &mut Ui, model: &Model) -> bool {
        let mut place = false;
        let mut changed = false;
        ui.horizontal(|ui| {
            let label = ui.label(t(msg!("Find device")));
            changed |= ui
                .add(
                    egui::TextEdit::singleline(&mut self.query)
                        .desired_width(ui.available_width() * 0.47)
                        .hint_text(t(msg!("Name, brand or article"))),
                )
                .labelled_by(label.id)
                .changed();
            egui::ComboBox::from_id_salt("maker")
                .width(ui.available_width() - 10.)
                .selected_text(if self.maker.is_empty() { t(msg!("All manufacturers")) } else { &self.maker })
                .show_ui(ui, |ui| {
                    changed |= ui.selectable_value(&mut self.maker, String::new(), t(msg!("All manufacturers"))).changed();
                    for name in &self.makers {
                        changed |= ui.selectable_value(&mut self.maker, name.clone(), name).changed();
                    }
                });
        });
        let query = self.query.to_lowercase();
        let words: Vec<_> = query.split_whitespace().collect();
        let rows: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| (self.maker.is_empty() || i.maker == self.maker) && words.iter().all(|word| i.search.contains(word)))
            .map(|(n, _)| n)
            .collect();
        if !rows.iter().any(|&n| Some(self.items[n].guid) == self.selected) {
            self.selected = rows.first().map(|&n| self.items[n].guid);
        }
        ui.separator();
        let height = (ui.ctx().content_rect().height() - 255.).clamp(120., 420.);
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.weak(format!("{} / {}", rows.len(), self.items.len()));
            let mut scroll = egui::ScrollArea::vertical().max_height(height).auto_shrink([false, false]);
            if changed {
                scroll = scroll.vertical_scroll_offset(0.);
            }
            scroll.show_rows(ui, 52., rows.len(), |ui, range| {
                for &n in &rows[range] {
                    let item = &mut self.items[n];
                    let selected = self.selected == Some(item.guid);
                    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 52.), egui::Sense::click());
                    r.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, &item.title));
                    if selected || r.hovered() {
                        ui.painter().rect_filled(rect, 4., ui.style().interact_selectable(&r, selected).bg_fill);
                    }
                    let lines = item.lines.get_or_insert_with(|| outline(&model.families[&item.family], &item.ty));
                    paint(ui, egui::Rect::from_min_size(rect.min, vec2(48., 52.)), lines);
                    let label = |text: &str, y: f32, color| {
                        let mut job =
                            egui::text::LayoutJob::simple_singleline(text.to_owned(), egui::TextStyle::Body.resolve(ui.style()), color);
                        job.wrap = egui::text::TextWrapping::truncate_at_width((rect.width() - 62.).max(1.));
                        ui.painter().galley(rect.min + vec2(54., y), ui.painter().layout_job(job), color);
                    };
                    label(&item.title, if item.detail.is_empty() { 17. } else { 7. }, ui.visuals().strong_text_color());
                    if !item.detail.is_empty() {
                        label(&item.detail, 28., ui.visuals().text_color());
                    }
                    if r.clicked() {
                        self.selected = Some(item.guid);
                    }
                    place |= r.double_clicked();
                    r.on_hover_text(format!("{}\n{}", item.title, item.detail));
                }
            });
            let ui = &mut cols[1];
            let Some(i) = self.items.iter_mut().find(|i| Some(i.guid) == self.selected) else {
                ui.label(t(msg!("No matching devices")));
                return;
            };
            egui::ScrollArea::vertical().id_salt("device-detail").max_height(height).show(ui, |ui| {
                ui.heading(&i.title);
                if !i.detail.is_empty() {
                    ui.label(&i.detail);
                }
                let f = &model.families[&i.family];
                if let Some(parts) = f.effective_device_body(&i.ty) {
                    shape::preview(ui, &parts, usize::MAX);
                } else {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 132.), egui::Sense::hover());
                    paint(ui, rect, i.lines.get_or_insert_with(|| outline(f, &i.ty)));
                }
                ui.separator();
                if let Some(p) = f.device_passports.get(&i.ty) {
                    ui.strong(format!("{} · {}", t(msg!("Ports")), p.ports.len()));
                    for port in &p.ports {
                        let purpose =
                            PURPOSES.iter().find(|(code, _)| *code == port.purpose).map_or(port.purpose.as_str(), |(_, label)| t(label));
                        let system = system_label(&port.system);
                        if purpose == system {
                            ui.label(format!("{}   ·   {system}", port.name));
                        } else {
                            ui.label(format!("{}   ·   {system}   ·   {purpose}", port.name));
                        }
                    }
                } else if let Some(d) = symbols::starter(model, &i.family) {
                    ui.strong(t(msg!("Ports")));
                    for &(name, system, _) in d.ports {
                        ui.label(format!("{}   ·   {}", t(name), system_label(system)));
                    }
                } else {
                    ui.weak(t(msg!("No type passport")));
                }
            });
        });
        place
    }
}

fn outline(f: &Family, ty: &str) -> Vec<Vec<egui::Pos2>> {
    let point = |x: f64, y: f64| egui::pos2(x as f32, -y as f32);
    if let Some(strokes) = f.device_symbol(ty) {
        return strokes.iter().map(|s| s.points().into_iter().map(|[x, y]| point(x, y)).collect()).collect();
    }
    family_outline(f, ty)
}

pub(super) fn family_outline(f: &Family, ty: &str) -> Vec<Vec<egui::Pos2>> {
    let point = |x: f64, y: f64| egui::pos2(x as f32, -y as f32);
    let Ok(values) = f.values(ty, &Default::default()) else { return vec![] };
    let mut lines = Vec::new();
    for m in f.marks(&values).unwrap_or_default() {
        match m {
            Mark::Line(ps) => lines.push(ps.iter().map(|p| point(p.0, p.1)).collect()),
            Mark::Dot { centre, radius } => lines.push(
                (0..=32)
                    .map(|n| {
                        let a = std::f64::consts::TAU * n as f64 / 32.;
                        point(centre.0 + radius * a.cos(), centre.1 + radius * a.sin())
                    })
                    .collect(),
            ),
            Mark::Label { .. } => {}
        }
    }
    if lines.is_empty() {
        let mut add = |ps: Vec<_>| lines.push(ps.iter().chain(ps.first()).map(|p: &bimcraft_core::geom::P2| point(p.0, p.1)).collect());
        if let Some(parts) = f.effective_device_body(ty) {
            for part in parts.iter() {
                add(part.outline());
            }
        } else {
            for part in f.pieces(&values).unwrap_or_default() {
                add(part.outline);
            }
        }
    }
    lines
}

fn paint(ui: &Ui, rect: egui::Rect, lines: &[Vec<egui::Pos2>]) {
    let mut bounds = egui::Rect::NOTHING;
    for &p in lines.iter().flatten() {
        bounds.extend_with(p);
    }
    if !bounds.is_finite() {
        return;
    }
    let scale = ((rect.width() - 10.) / bounds.width().max(0.01)).min((rect.height() - 10.) / bounds.height().max(0.01));
    for line in lines {
        ui.painter_at(rect).add(egui::Shape::line(
            line.iter().map(|&p| rect.center() + (p - bounds.center()) * scale).collect(),
            (1.4, ui.visuals().strong_text_color()),
        ));
    }
}

impl BimApp {
    pub(super) fn open_device_library(&mut self) {
        self.device_library = Some(Browser { project: self.session.model.uid, ..Default::default() });
    }

    pub(crate) fn device_library_window(&mut self, ctx: &egui::Context) {
        if self.show_catalogue {
            return;
        }
        let Some(mut b) = self.device_library.take() else { return };
        if b.project != self.session.model.uid {
            return;
        }
        b.refresh(&self.session.model);
        let (mut place, mut edit, mut load, mut export, mut catalogue) = (false, false, false, false, false);
        let response = popup::Modal::new(egui::Id::new("device-library"), t(msg!("Device library"))).width(840.).show(ctx, |ui| {
            ui.horizontal(|ui| {
                catalogue = ui.button(t("Equipment Catalogue")).clicked();
                let path = self.session.catalogue_path().map(|p| p.display().to_string()).unwrap_or_else(|| t("Not linked").into());
                ui.add(egui::Label::new(format!("ODS · {path}")).truncate()).on_hover_text(path);
            });
            place = b.list(ui, &self.session.model);
            popup::footer(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled_ui(b.selected.is_some(), |ui| {
                        place |= ui.button(t(msg!("Place device"))).clicked();
                        edit = ui.button(t(msg!("Type passport"))).clicked();
                        export = ui
                            .button(t(msg!("Export family")))
                            .on_hover_text(t(msg!("All family types and passports, without the ODS link")))
                            .clicked();
                    });
                    load = ui.button(t("Load Family")).clicked();
                });
            });
        });
        if response.should_close() {
            return;
        }
        let project = b.project;
        if catalogue {
            self.device_library = Some(b);
            self.show_catalogue = true;
        } else if load {
            let dialog = rfd::AsyncFileDialog::new().add_filter(t("BIMCraft family"), &files::FAMILIES);
            self.ask_file(ctx, dialog, false, move |app, path| {
                if app.session.model.uid == project {
                    app.load_family_file(&path);
                    if app.family_loading.is_none() && !app.status.error && app.component.is_some() {
                        app.set_tool(Tool::Component);
                    }
                }
            });
        } else if (place || edit || export)
            && let Some(i) = std::mem::take(&mut b.items).into_iter().find(|i| Some(i.guid) == b.selected)
        {
            if edit {
                self.edit_passport(i.family, i.ty, None);
            } else if export {
                let name = i.family.replace(['/', '\\'], "_");
                let dialog =
                    rfd::AsyncFileDialog::new().add_filter(t("BIMCraft family"), &[files::FAMILY]).set_file_name(format!("{name}.bimf"));
                self.ask_file(ctx, dialog, true, move |app, mut path| {
                    if app.session.model.uid != project {
                        return;
                    }
                    if path.extension().is_none() && !path.with_extension(files::FAMILY).exists() {
                        path.set_extension(files::FAMILY);
                    }
                    if !path.extension().is_some_and(|s| s.eq_ignore_ascii_case(files::FAMILY)) {
                        app.status = super::Status { text: t(msg!("Choose a .bimf file")).into(), error: true };
                        return;
                    }
                    app.run("family", serde_json::json!({"name":i.family,"save":path}));
                });
            } else {
                self.choose_device(i.family, i.ty);
            }
        } else {
            self.device_library = Some(b);
        }
    }
}

#[derive(Clone)]
pub(super) struct CabinetType {
    pub family: String,
    pub ty: Option<String>,
    pub label: String,
    pub span: u16,
}
pub(super) fn cabinet_types(
    ui: &mut Ui,
    m: &Arc<Model>,
    grid: bimcraft_core::low_voltage::rack::Grid,
    query: &mut String,
) -> Option<CabinetType> {
    use bimcraft_core::low_voltage::rack::{self, Kind as Mount};
    let kind = grid.kind;
    let mut browser = Browser::default();
    browser.refresh(m);
    let mut picked = None;
    let ru = crate::lang::get() == crate::lang::Lang::Russian;
    ui.add(egui::TextEdit::singleline(query).desired_width(445.).hint_text(t(msg!("Name, brand or article"))));
    let search = query.to_lowercase();
    let mut any = false;
    let mut show = |ui: &mut Ui, item: CabinetType, detail: &str| {
        any = true;
        if ui.selectable_label(false, &item.label).on_hover_text(detail).clicked() {
            picked = Some(item);
            ui.close();
        }
    };
    for name in rack::STOCK {
        if m.families.contains_key(rack::power::label(name, true))
            || (rack::organizer::is_guide(name) && m.families.contains_key(rack::organizer::RU))
            || m.families.contains_key(name)
            || m.families.contains_key(m.language.word(name))
            || (kind == Mount::Din) != (name == "DIN module")
        {
            continue;
        }
        let label = if rack::organizer::is_guide(name) && crate::lang::get() == crate::lang::Lang::Russian {
            rack::organizer::RU
        } else {
            rack::power::label(t(name), crate::lang::get() == crate::lang::Lang::Russian)
        }
        .to_owned();
        if search.split_whitespace().all(|q| label.to_lowercase().contains(q) || name.to_lowercase().contains(q)) {
            show(
                ui,
                CabinetType {
                    family: name.into(),
                    ty: None,
                    label,
                    span: if matches!(name, "Video Recorder" | rack::power::UPS) { 2 } else { 1 },
                },
                t(name),
            );
        }
    }
    for i in &browser.items {
        let f = &m.families[&i.family];
        if (kind == Mount::Rack && (i.family == "DIN module" || i.family == m.language.word("DIN module")))
            || (kind == Mount::Din && (rack::organizer::is_guide(&i.family) || rack::power::output_count(&i.family) > 0))
            || !rack::catalogue_type(f, &i.ty)
            || i.family == "Distribution Board"
            || i.family == m.language.word("Distribution Board")
            || !search.split_whitespace().all(|q| i.search.contains(q))
        {
            continue;
        }
        let Some([lo, hi]) = f.device_bounds(&i.ty).or_else(|| f.conservative_bounds(&f.values(&i.ty, &Default::default()).ok()?)) else {
            continue;
        };
        let span = rack::span_for(kind, lo, hi);
        if kind == Mount::Rack && hi[0] - lo[0] > 483.000001 || span > grid.slots {
            continue;
        }
        let label = if i.detail.is_empty() { i.title.clone() } else { format!("{} · {}", i.title, i.detail) };
        show(ui, CabinetType { family: i.family.clone(), ty: Some(i.ty.clone()), label, span }, &i.detail);
    }
    if !any {
        ui.weak(if ru { "Нет подходящих типов" } else { "No matching types" });
    }
    picked
}
