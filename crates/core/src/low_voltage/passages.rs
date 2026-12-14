//! Opening ownership and installation materials are deliberately independent.
mod drawing;
mod geometry;
mod selection;
use crate::{
    commands::{R, edit, element_id, only, other_files, string},
    engine::{Command, Files, Session},
    model::{Element, Guid, Id, MAX_POINTS, Model},
    view3d::P3,
};
pub(crate) use drawing::symbols;
pub(super) use geometry::passable;
pub use geometry::{Crossing, crossings};
pub(crate) use selection::CATALOGUE;
pub use selection::Product;
pub(super) use selection::required;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(crate) const EDIT: Command = edit(
    "passage",
    "Engineering penetration",
    &[],
    "{route?:id|GUID,host?:id|GUID,mark?:text,action?:create|adopt|request|approve|block|reuse|update|remove,shape?:rect|round,width?:mm,height?:mm,reserve?:percent,album?:text,installer?:text,insert?:text,seal?:text,rating?:text,reference?:text,structural?:bool,fire?:bool,allowed?:[system],auto?:bool} Create a hosted penetration, issue a request without cutting, or address an existing mark. Album owns the opening, installer owns the insert and seal.",
    apply,
);
pub(crate) const REPORT: Command = other_files(
    "passage_schedule",
    "Penetration schedule",
    "{album?:text,path?:PDF|ODS} Opening register and separate installation materials. PDF produces dimensioned assignment sheets.",
    drawing::report,
    Files::Conditional,
);

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Passage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assembly: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<Product>,
    #[serde(default)]
    pub adopted: bool,
    pub mark: String,
    pub host: Guid,
    pub routes: Vec<Guid>,
    pub opening: Option<Guid>,
    pub at: P3,
    pub width: f64,
    pub height: f64,
    pub shape: String,
    pub reserve: f64,
    pub album: String,
    pub installer: String,
    pub insert: String,
    pub seal: String,
    pub rating: String,
    pub structural: bool,
    pub fire: bool,
    pub reference: String,
    pub status: String,
    pub allowed: Vec<String>,
}
impl Passage {
    pub fn active(&self) -> bool {
        matches!(self.status.as_str(), "created" | "approved")
    }
    pub fn status_ru(&self) -> &'static str {
        match self.status.as_str() {
            "approved" => "Согласовано",
            "created" => "Создано",
            "blocked" => "Запрещено",
            _ => "Задание",
        }
    }
    pub fn size(&self) -> String {
        if self.shape == "round" { format!("Ø{:.0}", self.width) } else { format!("{:.0}×{:.0}", self.width, self.height) }
    }
    pub(super) fn counted(&self) -> bool {
        (self.active() || self.status == "requested") && !self.routes.is_empty()
    }
    pub fn material_rows(&self) -> impl Iterator<Item = &str> {
        self.work_rows().map(|(_, name)| name)
    }
    pub(super) fn work_rows(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [("Монтаж закладной", self.insert.as_str()), ("Заделка проходки", self.seal.as_str())]
            .into_iter()
            .filter(|(_, s)| !s.trim().is_empty() && self.counted())
    }
    pub fn article(&self) -> &str {
        self.product.as_ref().map_or("", |p| p.article.as_str())
    }
    pub fn systems(&self, m: &Model) -> BTreeSet<String> {
        self.routes.iter().filter_map(|g| m.elements.id(*g)).flat_map(|id| systems(m, id, self.host)).collect()
    }
    pub(super) fn occupied<'a>(&'a self, m: &'a Model) -> impl Iterator<Item = Crossing> + 'a {
        self.routes.iter().filter_map(|g| geometry::crossing(m, m.elements.id(*g)?, m.elements.id(self.host)?))
    }
    pub fn fill(&self, m: &Model) -> Option<f64> {
        let host = m.elements.id(self.host)?;
        let mut used = 0.;
        for g in &self.routes {
            let c = geometry::crossing(m, m.elements.id(*g)?, host)?;
            used += c.width * c.height;
        }
        let area = self.product.as_ref().map_or(self.width * self.height, |p| p.clear_width * p.clear_height)
            * if self.shape == "round" { std::f64::consts::FRAC_PI_4 } else { 1. };
        Some(100. * used / area)
    }
    pub fn issue(&self, m: &Model) -> Option<String> {
        if self.routes.is_empty() {
            return Some("Нет связанной трассы".into());
        }
        let host = m.elements.id(self.host)?;
        for g in &self.routes {
            let id = m.elements.id(*g)?;
            let Some(c) = geometry::crossing(m, id, host) else {
                return Some("Трасса больше не пересекает конструкцию".into());
            };
            if !c.fits(m, self, 0.) {
                return Some("Изменились положение или габарит трассы".into());
            }
        }
        let (structural, fire) = geometry::risk(m, host);
        if self.active() && ((structural || fire) && self.reference.is_empty() || fire && (self.rating.is_empty() || self.seal.is_empty()))
        {
            return Some("Проверьте согласование и огнестойкость".into());
        }
        self.compatible(m).and_then(|_| geometry::validate(m, self)).err()
    }
    fn compatible(&self, m: &Model) -> Result<(), String> {
        let systems = self.systems(m);
        self.check_product(m, &systems)?;
        if !self.allowed.is_empty() && systems.iter().any(|v| !self.allowed.contains(v)) {
            return Err("Система не разрешена для этой проходки.".into());
        }
        if self.routes.len() > 1
            && (systems.contains("?") || (systems.len() > 1 && (self.allowed.is_empty() || self.reference.trim().is_empty())))
        {
            return Err("Для общей проходки задайте системы, а для разных систем также разрешение и ссылку на согласование.".into());
        }
        Ok(())
    }
    fn validate(&self) -> Result<(), String> {
        if let Some(product) = &self.product {
            product.check()?;
            if self.shape != product.shape
                || self.width != product.width
                || self.height != product.height
                || self.seal != product.seal
                || self.insert != product.insert
            {
                return Err("Размеры или состав не совпадают с картой изделия.".into());
            }
        }
        if self.mark.trim().is_empty()
            || self.album.trim().is_empty()
            || self.installer.trim().is_empty()
            || [&self.mark, &self.album, &self.installer, &self.insert, &self.seal, &self.rating, &self.reference]
                .into_iter()
                .chain(&self.allowed)
                .any(|v| v.chars().count() > 100 || v.chars().any(char::is_control))
            || self.allowed.len() > 64
            || self.routes.len() > MAX_POINTS
            || !self.at.iter().all(|v| v.is_finite() && v.abs() <= crate::model::MAX_COORD)
            || !matches!(self.status.as_str(), "requested" | "blocked" | "created" | "approved")
            || self.active() != self.opening.is_some()
            || !matches!(self.shape.as_str(), "round" | "rect")
            || (self.shape == "round" && self.width != self.height)
            || ![self.width, self.height].into_iter().all(|v| (10.0..=20000.).contains(&v))
            || !(0.0..=95.).contains(&self.reserve)
        {
            return Err("Проверьте марку, альбомы, размеры и резерв проходки.".into());
        }
        if self.active()
            && ((self.fire || self.structural || self.status == "approved") && self.reference.trim().is_empty()
                || self.fire && (self.rating.trim().is_empty() || self.seal.trim().is_empty()))
        {
            return Err("Укажите согласование, а для противопожарной преграды также предел огнестойкости и заделку.".into());
        }
        Ok(())
    }
}

pub(super) fn check(m: &Model) -> Result<(), String> {
    selection::check(&m.passage_products)?;
    if m.passages.len() > MAX_POINTS {
        return Err("Слишком много проходок".into());
    }
    let mut marks = BTreeSet::new();
    let mut used = BTreeSet::new();
    for p in &m.passages {
        p.validate()?;
        if !marks.insert(&p.mark)
            || !matches!(m.elements.get(p.host), Some(Element::Wall(_) | Element::Floor(_)))
            || p.opening.is_some_and(|v| !matches!(m.elements.get(v), Some(Element::Component(_))))
            || p.routes
                .iter()
                .any(|&v| !matches!(m.elements.get(v), Some(Element::Wire(_) | Element::CableCarrier(_))) || !used.insert((p.host, v)))
        {
            return Err(format!("Проверьте связи и марку проходки {}", p.mark));
        }
    }
    Ok(())
}

pub(crate) fn follow(m: &mut Model) {
    if m.passages.is_empty() {
        return;
    }
    let mut rows = std::mem::take(&mut m.passages);
    rows.retain_mut(|p| {
        if !p.adopted
            && let Some(Element::Component(c)) = p.opening.and_then(|id| m.elements.get(id))
        {
            match m.elements.get(p.host) {
                Some(Element::Wall(w)) => {
                    let n = (w.end - w.start).unit().perp();
                    let xy = c.at - n * (m.thickness(w) / 2.);
                    p.at = [xy.0, xy.1, m.elevation(c.level) + c.offset];
                }
                Some(Element::Floor(f)) => p.at = [c.at.0, c.at.1, m.elevation(f.level) + f.offset - m.floor_depth(f) / 2.],
                _ => {}
            }
        }
        p.routes.retain(|g| m.elements.get(*g).is_some());
        m.elements.get(p.host).is_some() && p.opening.is_none_or(|g| m.elements.get(g).is_some())
    });
    m.passages = rows;
}

fn systems(m: &Model, id: Id, host: Guid) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let profiles = super::systems::wire_profiles(m);
    let mut add = |key: Guid, name: &str| {
        if let Some(profile) = profiles.get(&key) {
            out.insert(profile.code().to_owned());
        } else if !name.trim().is_empty() {
            out.insert(super::systems::System::named(name).map_or_else(|| name.trim().to_lowercase(), |s| s.code().to_string()));
        }
    };
    let guid = m.guid(id);
    if let Some(r) = m.run_of(id) {
        add(guid, &r.system);
    }
    if matches!(m.elements.get(id), Some(Element::CableCarrier(_))) {
        for (&wire, e) in m.elements.iter() {
            if let Element::Wire(w) = e
                && w.carrier == Some(guid)
                && m.elements.id(host).and_then(|h| geometry::crossing(m, wire, h)).is_some()
            {
                add(m.guid(wire), if w.system.trim().is_empty() { "?" } else { &w.system });
            }
        }
    }
    if out.is_empty() {
        out.insert("?".into());
    }
    out
}

pub fn route_id(m: &Model, id: Id) -> Id {
    m.run_of(id).and_then(|r| r.carrier).and_then(|g| m.elements.id(g)).unwrap_or(id)
}

#[derive(Default)]
pub(super) struct RoutePassages {
    pub active: BTreeSet<String>,
    pub requests: BTreeSet<String>,
    // Only the exact cable leg and construction covered by a checked request
    // may intersect. The physical clash remains visible until approval.
    pub pending: BTreeSet<(Id, Id)>,
}

/// Check only the part actually traversed by the cable, even on a longer tray.
/// Count a carried cable inside the carrier's envelope, never as a second opening.
pub(super) fn connect_wire(s: &mut Session, wire: Id, album: Option<&str>, used: &mut RoutePassages) -> Result<(), (Id, String)> {
    let route = route_id(&s.model, wire);
    let hosts: Vec<_> = s
        .model
        .elements
        .iter()
        .filter_map(|(&id, e)| {
            (matches!(e, Element::Wall(_) | Element::Floor(_)) && geometry::crossing(&s.model, wire, id).is_some()).then_some(id)
        })
        .collect();
    for host in hosts {
        let m = &s.model;
        let Some(c) = geometry::crossing(m, route, host) else {
            return Err((host, format!("Нет сквозной проходки в конструкции №{host}")));
        };
        let mut reason = format!("Нет действующей проходки в конструкции №{host}");
        let mut selected = None;
        let mut missing = true;
        for (i, p) in m.passages.iter().enumerate().filter(|(_, p)| p.host == m.guid(host)) {
            let linked = p.routes.contains(&m.guid(route));
            if !linked && !c.fits(m, p, 0.) {
                continue;
            }
            missing = false;
            let pending = linked && album.is_some() && p.status == "requested";
            if !p.active() && !pending {
                reason = format!("Проходка {} · {}", p.mark, p.status_ru());
                if linked {
                    break;
                }
                continue;
            }
            let mut row = p.clone();
            if !linked {
                row.routes.push(m.guid(route));
            }
            if let Some(issue) = row.issue(m) {
                reason = format!("Проходка {} · {issue}", p.mark);
                if linked {
                    break;
                }
                continue;
            }
            selected = Some((i, row));
            break;
        }
        if let Some((i, row)) = selected {
            if row.active() {
                used.active.insert(row.mark.clone());
                s.model_mut().passages[i] = row;
            } else {
                used.requests.insert(row.mark);
                used.pending.insert((wire, host));
            }
        } else if let Some(album) = album
            && missing
        {
            let draft = c.draft(m);
            for p in m.passages.iter().filter(|p| p.host == draft.host && p.status == "blocked") {
                let [x, y] = c.delta(p.at);
                if x < (draft.width + p.width) / 2. && y < (draft.height + p.height) / 2. {
                    return Err((host, format!("Проходка {} · {}", p.mark, p.status_ru())));
                }
            }
            if c.existing(m).is_some() {
                return Err((host, format!("Оформите существующее отверстие в конструкции №{host}")));
            }
            apply(s, &json!({"route":route,"host":host,"action":"request","album":album})).map_err(|e| (host, e))?;
            used.requests.insert(draft.mark);
            used.pending.insert((wire, host));
        } else {
            return Err((host, reason));
        }
    }
    Ok(())
}

fn apply(s: &mut Session, p: &Value) -> R {
    let c = "passage";
    only(
        c,
        p,
        &[
            "route",
            "host",
            "mark",
            "action",
            "shape",
            "width",
            "height",
            "reserve",
            "album",
            "installer",
            "insert",
            "seal",
            "rating",
            "reference",
            "structural",
            "fire",
            "allowed",
            "auto",
        ],
    )?;
    let m = &s.model;
    let id = |key: &str| p.get(key).map(|v| element_id(c, m, v)).transpose();
    let route = id("route")?.map(|v| route_id(m, v));
    let mark = string(c, p, "mark")?;
    let existing = m.passages.iter().position(|r| Some(&r.mark) == mark.as_ref());
    if let Some(i) = existing
        && p.get("album").is_some()
        && p.as_object().is_some_and(|v| v.len() == 2)
    {
        let mut row = m.passages[i].clone();
        row.album = string(c, p, "album")?.ok_or("Выберите альбом")?.trim().to_string();
        row.validate()?;
        s.model_mut().passages[i] = row.clone();
        return Ok(json!(row));
    }
    let action = string(c, p, "action")?.unwrap_or_else(|| if existing.is_some() { "update" } else { "create" }.into());
    let mut item = if let Some(i) = existing {
        let old = &m.passages[i];
        if id("host")?.is_some_and(|h| m.elements.id(old.host) != Some(h)) {
            return Err("Марка занята другой конструкцией.".into());
        }
        if action == "remove" {
            let opening = old.opening.filter(|_| !old.adopted).and_then(|g| m.elements.id(g));
            let mut trial = Session::new();
            trial.model = m.clone();
            trial.model_mut().passages.remove(i);
            if let Some(id) = opening {
                trial.execute("delete", &json!({"ids":[id]}))?;
            }
            s.model = trial.model;
            return Ok(json!({"removed":mark}));
        }
        if !matches!(action.as_str(), "update" | "approve" | "reuse" | "request" | "block") {
            return Err("Выберите действие с существующей проходкой.".into());
        }
        if old.active() && ["shape", "width", "height"].iter().any(|k| p.get(*k).is_some()) {
            return Err("Изменение выреза требует нового задания.".into());
        }
        if old.active() && matches!(action.as_str(), "request" | "block") {
            return Err("Сначала удалите физическую проходку.".into());
        }
        let mut row = old.clone();
        if action == "reuse" {
            let id = route.ok_or("Выберите трассу")?;
            if !row.active() || m.run_of(id).is_none() {
                return Err("Нужна действующая проходка и трасса.".into());
            }
            let guid = m.guid(id);
            if !row.routes.contains(&guid) {
                row.routes.push(guid);
            }
        } else if let Some(id) = route
            && !row.routes.contains(&m.guid(id))
        {
            return Err("Марка уже занята. Выберите совместную прокладку.".into());
        }
        row
    } else {
        if !matches!(action.as_str(), "create" | "adopt" | "request" | "block") {
            return Err("Неизвестная проходка.".into());
        }
        let id = route.ok_or("Выберите трассу")?;
        let host = id_host(m, p)?;
        let cross = geometry::crossing(m, id, host).ok_or("Нет сквозного пересечения с прямой стеной или плоским перекрытием.")?;
        if m.passages.iter().any(|q| q.host == m.guid(host) && q.routes.contains(&m.guid(id))) {
            return Err("Для этого пересечения уже есть решение.".into());
        }
        let mut row = if action == "adopt" {
            cross.existing(m).ok_or("Нет подходящего сквозного отверстия")?
        } else {
            cross.draft(m)
        };
        if let Some(name) = mark {
            row.mark = name;
        }
        row
    };
    let host = m.elements.id(item.host).ok_or("Нет основания")?;
    for (key, value) in [
        ("album", &mut item.album),
        ("installer", &mut item.installer),
        ("insert", &mut item.insert),
        ("seal", &mut item.seal),
        ("rating", &mut item.rating),
        ("reference", &mut item.reference),
        ("shape", &mut item.shape),
    ] {
        if let Some(v) = string(c, p, key)? {
            *value = v.trim().to_string();
        }
    }
    for (key, v) in [("width", &mut item.width), ("height", &mut item.height), ("reserve", &mut item.reserve)] {
        if let Some(n) = crate::commands::num(c, p, key)? {
            *v = n;
        }
    }
    if item.shape == "round" {
        item.height = item.width;
    }
    for (key, v) in [("structural", &mut item.structural), ("fire", &mut item.fire)] {
        if let Some(b) = p.get(key) {
            *v = b.as_bool().ok_or("Ожидается логическое значение")?;
        }
    }
    if let Some(v) = p.get("allowed") {
        item.allowed = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
    }
    if action == "adopt" && ["width", "height", "shape"].iter().any(|k| p.get(*k).is_some()) {
        return Err("Размеры определяются существующим отверстием".into());
    }
    for name in &mut item.allowed {
        *name = super::systems::System::named(name).map_or_else(|| name.trim().to_lowercase(), |s| s.code().to_owned());
    }
    let (structural, fire) = geometry::risk(m, host);
    item.structural |= structural;
    item.fire |= fire;
    if action == "reuse" && p.get("auto").is_some() {
        return Err("При привязке сохраняется установленная закладная.".into());
    }
    if p.get("auto").is_some() {
        if crate::commands::flag(c, p, "auto")? {
            item = item.select_product(m)?;
        } else {
            item.product = None;
        }
    }
    if action == "block" {
        item.status = "blocked".into();
    }
    if action == "request" {
        item.status = "requested".into();
    }
    if action == "approve" && item.reference.is_empty() {
        return Err("Укажите ссылку на согласование.".into());
    }
    let cut = item.opening.is_none() && matches!(action.as_str(), "approve" | "create");
    if cut && item.status == "blocked" {
        return Err("Сначала снимите запрет и оформите задание.".into());
    }
    item.validate()?;
    if action != "block" {
        item.compatible(m)?;
        geometry::validate(m, &item)?;
    }
    if cut {
        if item.fire && (item.rating.is_empty() || item.seal.is_empty()) {
            return Err("Укажите огнестойкость и заделку".into());
        }
        if (item.structural || item.fire) && item.reference.is_empty() {
            return Err("Нужно согласование. Сформируйте задание без выреза.".into());
        }
        if geometry::crossing(m, m.elements.id(item.routes[0]).ok_or("Нет трассы")?, host).and_then(|c| c.existing(m)).is_some() {
            return Err("Используйте существующее отверстие".into());
        }
        item.opening = Some(geometry::cut(s, &item)?);
    }
    if cut || action == "approve" || action == "adopt" {
        item.status = if item.reference.is_empty() { "created" } else { "approved" }.into();
    }
    item.validate()?;
    if let Some(i) = existing {
        s.model_mut().passages[i] = item.clone();
    } else {
        s.model_mut().passages.push(item.clone());
    }
    Ok(json!(item))
}

fn id_host(m: &Model, p: &Value) -> Result<Id, String> {
    let host = element_id("passage", m, &p["host"])?;
    if m.elements.contains_key(host) { Ok(host) } else { Err("Нет конструкции".into()) }
}
