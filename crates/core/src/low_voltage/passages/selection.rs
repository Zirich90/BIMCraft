//! Project product cards describe a complete installation, including its clear aperture.
use super::*;
use crate::low_voltage::systems::System;

pub(crate) const CATALOGUE: Command = edit(
    "passage_catalogue",
    "Penetration catalogue",
    &[],
    "{products:[{article,insert,seal,source,host:wall|floor,shape:rect|round,width,height,clear_width,clear_height,min_depth,max_depth,max_fill,ei,systems:[code],mixed?:bool}]} Replace project penetration cards. Dimensions in mm, fill in percent and EI in minutes. Empty restores generic non-fire sizing.",
    catalogue,
);

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Product {
    pub article: String,
    pub insert: String,
    pub seal: String,
    pub source: String,
    pub host: String,
    pub shape: String,
    pub width: f64,
    pub height: f64,
    pub clear_width: f64,
    pub clear_height: f64,
    pub min_depth: f64,
    pub max_depth: f64,
    pub max_fill: f64,
    pub ei: u16,
    pub systems: Vec<String>,
    #[serde(default)]
    pub mixed: bool,
}
fn system(s: &str) -> String {
    System::named(s.trim()).map_or_else(|| s.trim().to_lowercase(), |s| s.code().to_owned())
}
impl Product {
    pub fn check(&self) -> Result<(), String> {
        if self.article.trim().is_empty()
            || self.insert.trim().is_empty()
            || self.source.trim().is_empty()
            || self.systems.is_empty()
            || self.systems.len() > 64
            || self.systems.iter().any(|s| s.trim().is_empty() || s.trim() == "?" || *s != system(s))
            || [&self.article, &self.insert, &self.seal, &self.source]
                .into_iter()
                .chain(&self.systems)
                .any(|s| s.chars().count() > 100 || s.chars().any(char::is_control))
        {
            return Err("Укажите артикул, закладную, источник и допустимые системы.".into());
        }
        if !matches!(self.host.as_str(), "wall" | "floor")
            || !matches!(self.shape.as_str(), "rect" | "round")
            || !(10.0..=20000.).contains(&self.width)
            || !(10.0..=20000.).contains(&self.height)
            || !(1.0..=self.width).contains(&self.clear_width)
            || !(1.0..=self.height).contains(&self.clear_height)
            || self.shape == "round" && (self.width != self.height || self.clear_width != self.clear_height)
            || !(0.0..=20000.).contains(&self.min_depth)
            || !(self.min_depth..=20000.).contains(&self.max_depth)
            || !(0.01..=100.).contains(&self.max_fill)
            || self.ei > 0 && self.seal.trim().is_empty()
        {
            return Err("Проверьте размеры отверстия и просвета, толщину основания, заполнение и огнезаделку.".into());
        }
        Ok(())
    }
    fn area(&self) -> f64 {
        self.width * self.height * if self.shape == "round" { std::f64::consts::FRAC_PI_4 } else { 1. }
    }
    fn fits(&self, m: &Model, p: &Passage, systems: &BTreeSet<String>, required: u16) -> Result<(), String> {
        if self.ei < required {
            return Err(format!("Требуется EI {required}, у изделия EI {}.", self.ei));
        }
        if systems.contains("?") || systems.iter().any(|s| !self.systems.contains(s)) {
            return Err("Система не определена или отсутствует в карте изделия.".into());
        }
        if systems.len() > 1 && (!self.mixed || p.allowed.is_empty() || p.reference.trim().is_empty()) {
            return Err("Совместная прокладка требует допуска изделия, списка систем и согласования.".into());
        }
        let host = m.elements.id(p.host).ok_or("Нет конструкции")?;
        if self.host != if matches!(m.elements.get(host), Some(Element::Wall(_))) { "wall" } else { "floor" } {
            return Err("Другой тип конструкции.".into());
        }
        if p.shape != self.shape || p.width != self.width || p.height != self.height {
            return Err("Размер существующего отверстия не подходит.".into());
        }
        let mut clear = p.clone();
        clear.width = self.clear_width;
        clear.height = self.clear_height;
        for route in &p.routes {
            let c = geometry::crossing(m, m.elements.id(*route).ok_or("Нет трассы")?, host).ok_or("Нет пересечения")?;
            if !(self.min_depth..=self.max_depth).contains(&c.depth) {
                return Err("Толщина конструкции вне диапазона изделия.".into());
            }
            if !c.fits(m, &clear, 0.) {
                return Err("Трасса выходит за внутренний просвет.".into());
            }
        }
        let fill = p.fill(m).ok_or("Нет заполнения")?;
        let limit = self.max_fill.min(100. - p.reserve);
        if fill > limit + 1e-7 {
            return Err(format!("Занято {fill:.1} %, допускается {limit:.1} %."));
        }
        Ok(())
    }
}
pub(super) fn check(products: &[Product]) -> Result<(), String> {
    let mut keys = BTreeSet::new();
    if products.len() > 2000 {
        return Err("В каталоге допускается до 2000 изделий.".into());
    }
    for product in products {
        product.check()?;
        if !keys.insert(product.article.trim().to_lowercase()) {
            return Err("Повтор артикула проходки.".into());
        }
    }
    Ok(())
}
fn catalogue(s: &mut Session, p: &Value) -> R {
    only("passage_catalogue", p, &["products"])?;
    let mut products: Vec<Product> = serde_json::from_value(p["products"].clone()).map_err(|e| e.to_string())?;
    for v in &mut products {
        v.systems = v.systems.iter().map(|s| system(s)).collect();
        v.article = v.article.trim().to_owned();
    }
    check(&products)?;
    let count = products.len();
    s.model_mut().passage_products = products;
    Ok(json!({"count":count}))
}
fn minutes(s: &str) -> Result<u16, String> {
    let upper = s.split_whitespace().collect::<String>().to_uppercase();
    upper
        .strip_prefix("REI")
        .or_else(|| upper.strip_prefix("EI"))
        .and_then(|v| v.parse::<u16>().ok())
        .filter(|&n| n > 0)
        .ok_or_else(|| "Укажите предел в формате EI 60 или REI 60.".into())
}
pub(in crate::low_voltage) fn required(m: &Model, p: &Passage) -> Result<u16, String> {
    let e = m.elements.get(p.host).ok_or("Нет конструкции")?;
    let mut n = if p.rating.trim().is_empty() { 0 } else { minutes(&p.rating)? };
    for (key, v) in e.params().into_iter().flatten() {
        if matches!(key.to_lowercase().as_str(), "огнестойкость" | "предел огнестойкости" | "fire rating" | "firerating")
            && let Some(value) = v.as_str()
            && !value.trim().is_empty()
        {
            n = n.max(minutes(value)?);
        }
    }
    if n == 0 && (p.fire || geometry::risk(m, m.elements.id(p.host).ok_or("Нет конструкции")?).1) {
        return Err("Для противопожарной преграды задайте требуемый EI.".into());
    }
    Ok(n)
}
impl Passage {
    pub(super) fn check_product(&self, m: &Model, systems: &BTreeSet<String>) -> Result<(), String> {
        if let Some(product) = &self.product {
            if self.insert != product.insert || self.seal != product.seal {
                return Err("Изменён состав. Повторите подбор или выберите ручной режим.".into());
            }
            product.fits(m, self, systems, required(m, self)?)?;
        }
        Ok(())
    }
    pub fn select_product(&self, m: &Model) -> Result<Self, String> {
        if self.status == "blocked" {
            return Err("Пересечение запрещено.".into());
        }
        let systems = self.systems(m);
        let need = required(m, self)?;
        let host = m.elements.id(self.host).ok_or("Нет конструкции")?;
        let mut base = self.clone();
        base.product = None;
        base.allowed = base.allowed.iter().map(|s| system(s)).collect();
        base.compatible(m)?;
        if need > 0 {
            base.fire = true;
            base.rating = format!("EI {need}");
        }
        let mut products = m.passage_products.clone();
        if products.is_empty() {
            if need > 0 {
                return Err("Добавьте в каталог испытанное решение с требуемым EI.".into());
            }
            if systems.len() != 1 || systems.iter().any(|s| System::named(s).is_none()) {
                return Err("Для типовой гильзы нужна одна известная система.".into());
            }
            // Unbranded design sizes only. No fire resistance or certified capacity is assumed.
            for (shape, w, h) in [
                ("round", 40., 40.),
                ("round", 63., 63.),
                ("round", 90., 90.),
                ("round", 125., 125.),
                ("rect", 150., 100.),
                ("rect", 200., 150.),
                ("rect", 300., 200.),
                ("rect", 400., 250.),
                ("rect", 600., 400.),
                ("rect", 800., 500.),
            ] {
                let (a, b) = (w - 20., h - 20.);
                let size = if shape == "round" { format!("Ø{a}") } else { format!("{a}×{b}") };
                products.push(Product {
                    article: format!("Эскиз {size}"),
                    insert: format!("Гильза, просвет {size} мм"),
                    seal: String::new(),
                    source: "Предварительный размер, требуется подбор изделия".into(),
                    host: if matches!(m.elements.get(host), Some(Element::Wall(_))) { "wall" } else { "floor" }.into(),
                    shape: shape.into(),
                    width: w,
                    height: h,
                    clear_width: a,
                    clear_height: b,
                    min_depth: 0.,
                    max_depth: 20000.,
                    max_fill: 100.,
                    ei: 0,
                    systems: systems.iter().cloned().collect(),
                    mixed: false,
                });
            }
        }
        products.sort_by(|a, b| a.area().total_cmp(&b.area()).then(a.ei.cmp(&b.ei)).then(a.article.cmp(&b.article)));
        let mut reasons = BTreeSet::new();
        for product in products {
            let mut row = base.clone();
            if !row.active() {
                row.shape = product.shape.clone();
                row.width = product.width;
                row.height = product.height;
            }
            row.insert = product.insert.clone();
            row.seal = product.seal.clone();
            row.product = Some(product.clone());
            match product.fits(m, &row, &systems, need).and_then(|_| geometry::validate(m, &row)) {
                Ok(()) => return Ok(row),
                Err(reason) => {
                    reasons.insert(reason);
                }
            }
        }
        Err(format!("Нет подходящей проходки. {}", reasons.into_iter().take(4).collect::<Vec<_>>().join(" ")))
    }
}
