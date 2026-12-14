//! A3 sheet frame and the main table of form 3 (GOST R 21.101-2026, annexes Е and Ж).

use crate::geom::P2;
use crate::model::Model;
use crate::pen::Pen;
use crate::render::{Drawing, Rgb};
use crate::titleblock::{self, form3};
use std::collections::BTreeMap;

const INK: Rgb = Rgb(25, 25, 25);

pub(super) fn text_type(m: &Model) -> crate::text::TextType {
    let mut ty = m.text_types.get(crate::text::SPDS_TYPE).cloned().unwrap_or_else(crate::text::spds_type);
    ty.font = crate::text::ISOCPEUR.into();
    ty
}

pub(super) fn a3(d: &mut Drawing, m: &Model, title: &str, sheet: usize, sheets: usize) {
    frame(d, m, title, sheet, sheets, super::systems::DiagramPaper::A3);
}

pub(super) fn frame(d: &mut Drawing, m: &Model, title: &str, sheet: usize, sheets: usize, paper: super::systems::DiagramPaper) {
    let size = paper.size();
    let P2(w, h) = size;
    d.own(None);
    d.text_override = Some(text_type(m));
    d.line(&[P2(20., h - 5.), P2(w - 5., h - 5.), P2(w - 5., 5.), P2(20., 5.)], Pen::BORDER, INK, true);
    let tb = form3::template();
    let values = diagram_values(m, &tb, title, sheet, sheets);
    titleblock::draw(d, &tb, P2(w - 5. - tb.width, 5.), &values);
    form3::additional(d, paper.label(), size, sheet == 1);
}

// Generated pages are a document of their own. They have no placed sheet's
// local overrides or print-set number, even when the node also occurs on a plan.
pub(super) fn diagram_values(m: &Model, tb: &titleblock::TitleBlock, title: &str, sheet: usize, sheets: usize) -> BTreeMap<String, String> {
    let mut values = m.info_title_values();
    values.insert("PROJECT".into(), m.name.clone());
    for (key, value) in &mut values {
        if let Some(given) = m.title_values.get(key).filter(|v| !v.is_empty()) {
            value.clone_from(given);
        }
    }
    for field in &tb.fields {
        values.insert(field.key.clone(), field.default.clone());
    }
    values.insert("SHEET_NAME".into(), title.into());
    values.insert("SHEET_NUMBER".into(), sheet.to_string());
    values.insert("SHEET_COUNT".into(), String::new());
    form3::page_numbers(&mut values, sheet == 1, sheets);
    values
}

// The fire rules also have a legacy default in foreign files. Only an explicit
// package selection or the project's Russian defaults opt into SPDS lettering.
impl Model {
    pub fn spds_enabled(&self) -> bool {
        self.low_voltage_graphics
            .spds
            .unwrap_or(self.language == crate::language::Language::Russian || self.text_types.contains_key(crate::text::SPDS_TYPE))
    }

    pub fn spds_lettering(&self) -> crate::text::TextType {
        text_type(self)
    }

    pub(crate) fn annotation_width(&self, label: &str, height: f32) -> f32 {
        if !self.spds_enabled() {
            return crate::font::width(label, height);
        }
        let mut t = text_type(self);
        t.size = f64::from(height);
        crate::text::layout(&t, label, &crate::text::styles(&t, label, false, &[])).width as f32
    }

    pub(crate) fn note_type(&self, name: &str) -> crate::text::TextType {
        let mut ty = self.text_types.get(name).cloned().unwrap_or_default();
        if self.spds_enabled() {
            let style = text_type(self);
            ty.font = style.font;
            ty.width_factor = style.width_factor;
        }
        ty
    }
}

// An imported or sample project's language can differ from its fire package.
// Scope the automatic style to the room, including the width of its tag mask.
impl Drawing {
    pub(crate) fn with_room_lettering(&mut self, model: &Model, draw: impl FnOnce(&mut Self)) {
        let use_package = self.text_override.is_none()
            && model.low_voltage_graphics.spds != Some(false)
            && matches!(model.fire_standard, crate::standards::FireStandard::RuSp484And486Amendment1);
        if use_package {
            self.text_override = Some(model.spds_lettering());
        }
        draw(self);
        if use_package {
            self.text_override = None;
        }
    }
}

pub(super) fn specification_frame(d: &mut Drawing, m: &Model, code: &str, sheet: usize, sheets: usize) {
    let size = super::ods::SPECIFICATION_PAPER;
    d.line(&[P2(20., 292.), P2(415., 292.), P2(415., 5.), P2(20., 5.)], Pen::BORDER, INK, true);
    let mut tb = if sheet == 1 { form3::template() } else { form3::continuation() };
    let mut values = diagram_values(m, &tb, "Спецификация оборудования, изделий и материалов", sheet, sheets);
    values.insert("PROJECT_NUMBER".into(), code.into());
    if sheet > 1 {
        for t in &mut tb.texts {
            let width = match t.text.as_str() {
                "{PROJECT_NUMBER}" => 106.,
                "{SHEET_NUMBER}" => 8.,
                _ => continue,
            };
            let actual = t.layout(&tb.font, &titleblock::fill(&t.text, &values)).width;
            if actual > width {
                t.width_factor *= width / actual;
            }
        }
    }
    titleblock::draw(d, &tb, P2(230., 5.), &values);
    form3::additional(d, "A3", size, sheet == 1);
}
