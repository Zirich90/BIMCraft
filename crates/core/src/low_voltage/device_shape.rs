//! Type-local solids and plan strokes in family axes, in millimetres.
use crate::{
    family::{Family, Frame, Mark, Piece, sweep},
    geom::{P2, Region},
    model::MAX_COORD,
    view3d::P3,
};
use serde::{Deserialize, Serialize};

pub const MAX_BODIES: usize = 32;
pub const MAX_STROKES: usize = crate::family::MAX_SYMBOLS;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Body {
    pub center: P3,
    pub size: P3,
    #[serde(default)]
    pub round: bool,
}

impl Body {
    pub fn bounds(&self) -> [P3; 2] {
        [-0.5, 0.5].map(|sign| std::array::from_fn(|i| self.center[i] + sign * self.size[i]))
    }
    pub fn outline(&self) -> Vec<P2> {
        let [[x, y, _], [u, v, _]] = self.bounds();
        if !self.round {
            return vec![P2(x, y), P2(u, y), P2(u, v), P2(x, v)];
        }
        (0..48)
            .map(|i| {
                let (sin, cos) = (f64::from(i) * std::f64::consts::TAU / 48.).sin_cos();
                P2(self.center[0] + cos * self.size[0] / 2., self.center[1] + sin * self.size[1] / 2.)
            })
            .collect()
    }
    fn piece(&self, material: String) -> Result<Piece, String> {
        let [[_, _, bottom], [_, _, top]] = self.bounds();
        let outline = self.outline();
        let (tris, caps) = sweep(&[Region { outer: outline.clone(), holes: vec![] }], bottom, top, &Frame::LEVEL)?;
        Ok(Piece {
            tris,
            caps,
            outline,
            holes: vec![],
            bottom,
            top,
            material,
            round: self.round && self.size[0] == self.size[1],
            vis: None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokeKind {
    Line,
    Rectangle,
    Circle,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stroke {
    pub kind: StrokeKind,
    pub a: [f64; 2],
    pub b: [f64; 2],
}
impl Stroke {
    pub fn points(&self) -> Vec<[f64; 2]> {
        let [x, y] = self.a;
        let [u, v] = self.b;
        match self.kind {
            StrokeKind::Line => vec![self.a, self.b],
            StrokeKind::Rectangle => vec![self.a, [u, y], self.b, [x, v], self.a],
            StrokeKind::Circle => {
                let r = (u - x).hypot(v - y);
                (0..=48)
                    .map(|i| {
                        let (s, c) = (f64::from(i % 48) * std::f64::consts::TAU / 48.).sin_cos();
                        [x + r * c, y + r * s]
                    })
                    .collect()
            }
        }
    }
}

impl super::passport::DevicePassport {
    pub(super) fn check_geometry(&self) -> Result<(), String> {
        if self.body.len() > MAX_BODIES || self.symbol.len() > MAX_STROKES {
            return Err("Слишком много частей корпуса или линий УГО.".into());
        }
        for b in &self.body {
            if b.size.iter().any(|x| !(0.1..=MAX_COORD).contains(x))
                || b.bounds().into_iter().flatten().any(|x| !x.is_finite() || x.abs() > MAX_COORD)
            {
                return Err("Недопустимы размеры или координаты корпуса.".into());
            }
            b.piece(String::new())?;
        }
        for s in &self.symbol {
            if s.points().iter().flatten().any(|x| !x.is_finite() || x.abs() > MAX_COORD)
                || s.a == s.b
                || (s.kind == StrokeKind::Rectangle && (s.a[0] == s.b[0] || s.a[1] == s.b[1]))
            {
                return Err("Проверьте координаты и размеры элементов УГО.".into());
            }
        }
        Ok(())
    }
}

impl Family {
    pub fn device_body(&self, ty: &str) -> Option<&[Body]> {
        self.device_passports.get(ty).map(|p| p.body.as_slice()).filter(|b| !b.is_empty())
    }
    /// ODS creates an empty family with three zero-default type lengths. Derive its
    /// box on demand so old imports and subsequent dimension edits work alike.
    pub fn effective_device_body(&self, ty: &str) -> Option<std::borrow::Cow<'_, [Body]>> {
        if let Some(parts) = self.device_body(ty) {
            return Some(std::borrow::Cow::Borrowed(parts));
        }
        if !self.forms.is_empty() || self.category != crate::family::Category::Furniture || self.parameters.len() != 3 {
            return None;
        }
        let values = self.types.get(ty)?;
        let keys = ["Width", "Depth", "Height"];
        let params = &self.parameters;
        if !params
            .iter()
            .all(|p| !p.instance && p.formula.is_none() && p.kind == crate::family::Kind::Length && p.value.as_f64() == Some(0.))
            || !crate::language::Language::ALL.iter().any(|lang| params.iter().zip(keys).all(|(p, key)| p.name == lang.word(key)))
        {
            return None;
        }
        let length = |i: usize| values.get(&params[i].name)?.as_f64().filter(|n| (0.1..=MAX_COORD).contains(n));
        let size = [length(0)?, length(1)?, length(2)?];
        Some(std::borrow::Cow::Owned(vec![Body { center: [0., 0., size[2] / 2.], size, round: false }]))
    }
    pub fn device_bounds(&self, ty: &str) -> Option<[P3; 2]> {
        let parts = self.effective_device_body(ty)?;
        let mut bounds = parts[0].bounds();
        for p in &parts[1..] {
            let [a, b] = p.bounds();
            for i in 0..3 {
                bounds[0][i] = bounds[0][i].min(a[i]);
                bounds[1][i] = bounds[1][i].max(b[i]);
            }
        }
        Some(bounds)
    }
    pub(crate) fn device_pieces(&self, ty: &str, base: Vec<Piece>) -> Vec<Piece> {
        let Some(parts) = self.effective_device_body(ty) else { return base };
        let material = base.first().map(|p| p.material.clone()).unwrap_or_default();
        parts.iter().filter_map(|b| b.piece(material.clone()).ok()).collect()
    }
    pub fn device_symbol(&self, ty: &str) -> Option<&[Stroke]> {
        self.device_passports.get(ty).map(|p| p.symbol.as_slice()).filter(|s| !s.is_empty())
    }
    pub(crate) fn device_marks(&self, ty: &str) -> Option<Vec<Mark>> {
        Some(self.device_symbol(ty)?.iter().map(|s| Mark::Line(s.points().into_iter().map(|[x, y]| P2(x, y)).collect())).collect())
    }
}
#[cfg(test)]
mod tests {
    use crate::{engine::Session, model::Element};
    use serde_json::json;

    #[test]
    fn custom_shape_and_marks_are_type_local_and_contacts_follow_the_cable() {
        let mut s = Session::new();
        let r=s.script(r#"
family {"name":"Demo","category":"equipment","types":{"A":{},"B":{}},"device_passports":{"A":{"body":[{"size":[200,100,300],"center":[0,0,150]}],"symbol":[{"kind":"line","a":[-30,0],"b":[30,0]}],"ports":[{"name":"X","purpose":"als","system":"sps"}]}}}
component {"family":"Demo","type":"A","at":[0,0]}
component {"family":"Demo","type":"B","at":[600,0]}
"#).unwrap();
        let a = r[1]["id"].as_u64().unwrap();
        for (i, count) in [(1, 1), (2, 0)] {
            let Some(Element::Component(c)) = s.model.elements.get(r[i]["id"].as_u64().unwrap()) else { panic!() };
            assert_eq!(s.model.component_marks(c).len(), count);
            assert_eq!(s.model.component_pieces(c).len(), count);
        }
        let result=s.execute("wire",&json!({"points":[[0,0],[1000,0]],"offset":150,"justify":"centre","start_connection":{"device":a,"free_port":true,"dynamic":true,"point":[0,0,150]}})).unwrap();
        let wire = result["ids"][0].as_u64().unwrap();
        let contact = |s: &Session| {
            let e = s.model.elements.get(wire).unwrap();
            let c = &e.run().unwrap().connections[0];
            (c.terminal.unwrap(), c.point, s.model.run_geom(e).unwrap().length())
        };
        let (port, pt, len) = contact(&s);
        assert_eq!(pt, [100., 0., 150.]);
        assert!((len - 900.).abs() < 0.001);
        let changed = s.execute("modify", &json!({"id":wire,"end":[0,1000]})).unwrap();
        assert_eq!(changed["length"], 950.0);
        let (after, pt, len) = contact(&s);
        assert_eq!(after, port);
        assert_eq!(pt, [0., 50., 150.]);
        assert!((len - 950.).abs() < 0.001);
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(contact(&s).1, [100., 0., 150.]);
    }

    #[test]
    fn invalid_shapes_are_rejected_before_placement() {
        let mut s = Session::new();
        for bad in [json!({"body":[{"size":[-1,1,1],"center":[0,0,0]}]}), json!({"symbol":[{"kind":"circle","a":[0,0],"b":[0,0]}]})] {
            assert!(s.execute("family", &json!({"name":"Demo","types":{"A":{}},"device_passports":{"A":bad}})).is_err());
        }
    }
}
