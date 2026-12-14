use super::*;
use crate::{
    geom::{P2, contains},
    runs::Geom,
    view3d::{add, dot, mul, sub},
};
#[derive(Clone, Copy)]
pub struct Crossing {
    pub route: Id,
    pub host: Id,
    pub at: P3,
    pub width: f64,
    pub height: f64,
    pub depth: f64,
    axes: [P3; 2],
    normal: P3,
}
pub(super) fn risk(m: &Model, id: Id) -> (bool, bool) {
    let Some(e) = m.elements.get(id) else { return (false, false) };
    let flag = |keys: &[&str]| {
        e.params().is_some_and(|v| {
            v.iter().any(|(k, x)| {
                keys.contains(&k.to_lowercase().as_str())
                    && !matches!(x.to_string().trim_matches('"').trim().to_lowercase().as_str(), "" | "нет" | "no" | "false" | "0" | "null")
            })
        })
    };
    (
        matches!(e,Element::Floor(f) if f.structural)
            || flag(&["несущая", "несущая конструкция", "structural", "load bearing", "loadbearing"]),
        flag(&["противопожарная", "огнестойкость", "предел огнестойкости", "fire rating", "firerating"]),
    )
}
pub fn crossings(m: &Model, id: Id) -> Vec<Crossing> {
    let id = route_id(m, id);
    m.elements
        .iter()
        .filter(|(_, e)| matches!(e, Element::Wall(_) | Element::Floor(_)))
        .filter_map(|(&host, _)| crossing(m, id, host))
        .collect()
}
pub(super) fn crossing(m: &Model, id: Id, host: Id) -> Option<Crossing> {
    let e = m.elements.get(id)?;
    if !matches!(e, Element::Wire(_) | Element::CableCarrier(_)) {
        return None;
    }
    intersect(m, id, host, &m.run_geom(e)?)
}
fn intersect(m: &Model, route: Id, host: Id, g: &Geom) -> Option<Crossing> {
    let e = m.elements.get(host)?;
    let z = [0., 0., 1.];
    let (origin, normal, axes, depth) = match e {
        Element::Wall(w) if w.arc.abs() < 1e-6 => {
            let u = (w.end - w.start).unit();
            let n = u.perp();
            let (a, b) = crate::walls::faces(m, w);
            let o = w.start + n * ((a + b) / 2.);
            ([o.0, o.1, 0.], [n.0, n.1, 0.], [[u.0, u.1, 0.], z], (a - b).abs())
        }
        Element::Floor(f) if f.slope.abs() < 1e-6 => {
            let d = m.floor_depth(f);
            ([0., 0., m.elevation(f.level) + f.offset - d / 2.], z, [[1., 0., 0.], [0., 1., 0.]], d)
        }
        _ => return None,
    };
    let a = dot(sub(g.a, origin), normal);
    let b = dot(sub(g.b, origin), normal);
    if a * b >= 0. || a.abs().min(b.abs()) + 0.001 < depth / 2. {
        return None;
    }
    let at = add(g.a, mul(sub(g.b, g.a), a / (a - b)));
    let xy = P2(at[0], at[1]);
    match e {
        Element::Wall(w)
            if !(0.0..=w.start.dist(w.end)).contains(&dot(sub(at, origin), axes[0])) || at[2] < m.base_z(w) || at[2] > m.top_z(w) =>
        {
            return None;
        }
        Element::Floor(f) if !contains(&f.boundary, xy) || f.openings.iter().any(|r| contains(r, xy)) => return None,
        _ => {}
    }
    let (dir, side, up) = g.frame();
    // Project both ends of the section through the full thickness, including skew.
    let span = |u| {
        let slope = dot(dir, u) / dot(dir, normal);
        let v = sub(u, mul(normal, slope));
        let x = dot(side, v).abs() * g.width;
        let y = dot(up, v).abs() * g.depth;
        depth * slope.abs() + if g.round { x.hypot(y) } else { x + y }
    };
    Some(Crossing { route, host, at, width: span(axes[0]), height: span(axes[1]), depth, axes, normal })
}
impl Crossing {
    pub fn draft(&self, m: &Model) -> Passage {
        let (structural, fire) = risk(m, self.host);
        let marks: BTreeSet<_> = m.passages.iter().map(|p| &p.mark).collect();
        let mark = (1..).map(|i| format!("ПР-{i:02}")).find(|s| !marks.contains(s)).unwrap_or_default();
        let section = |e: &Element| {
            e.params().and_then(|p| {
                ["Раздел", "Альбом", "Section"].iter().find_map(|k| p.get(*k)?.as_str().filter(|v| !v.trim().is_empty()).map(str::to_owned))
            })
        };
        let installer = m
            .elements
            .get(self.route)
            .and_then(section)
            .or_else(|| {
                let sections: BTreeSet<_> = m
                    .elements
                    .values()
                    .filter(|e| matches!(e,Element::Wire(w) if w.carrier==Some(m.guid(self.route))))
                    .filter_map(section)
                    .collect();
                if sections.len() == 1 { sections.into_iter().next() } else { None }
            })
            .unwrap_or_else(|| "ИОС5".into());
        let size = |v: f64| ((v + 100.) / 10.).ceil() * 10.;
        Passage {
            assembly: None,
            product: None,
            adopted: false,
            mark,
            host: m.guid(self.host),
            routes: vec![m.guid(self.route)],
            opening: None,
            at: self.at,
            width: size(self.width),
            height: size(self.height),
            shape: "rect".into(),
            reserve: 10.,
            album: "АР".into(),
            installer,
            insert: "Гильза".into(),
            seal: String::new(),
            rating: String::new(),
            structural,
            fire,
            reference: String::new(),
            status: "requested".into(),
            allowed: vec![],
        }
    }
    pub(super) fn delta(&self, p: P3) -> [f64; 2] {
        self.axes.map(|u| dot(sub(p, self.at), u).abs())
    }
    pub fn fits(&self, m: &Model, p: &Passage, gap: f64) -> bool {
        let [x, y] = self.delta(p.at);
        let a = x + self.width / 2. + gap;
        let b = y + self.height / 2. + gap;
        m.guid(self.host) == p.host
            && dot(sub(p.at, self.at), self.normal).abs() < 0.01
            && if p.shape == "round" { a.hypot(b) <= p.width / 2. + 0.001 } else { a <= p.width / 2. + 0.001 && b <= p.height / 2. + 0.001 }
    }
    pub fn can_reuse(&self, m: &Model, p: &Passage) -> bool {
        if !p.active() || !self.fits(m, p, 0.) || p.routes.contains(&m.guid(self.route)) {
            return false;
        }
        let mut row = p.clone();
        row.routes.push(m.guid(self.route));
        row.compatible(m).is_ok() && validate(m, &row).is_ok()
    }
}
pub(super) fn valid_void(m: &Model, p: &Passage) -> bool {
    let Some(host) = m.elements.id(p.host) else { return false };
    m.hosted_voids(host).iter().any(|(id, voids)| Some(m.guid(*id)) == p.opening && !voids.is_empty())
        && p.routes
            .iter()
            .all(|g| m.elements.get(*g).and_then(|e| m.run_geom(e)).is_some_and(|g| super::super::carrier_clashes::clear(m, host, &g)))
}
pub(super) fn validate(m: &Model, p: &Passage) -> Result<(), String> {
    let host = m.elements.id(p.host).ok_or("Нет основания")?;

    let mut seen: Vec<Crossing> = vec![];
    for guid in &p.routes {
        let c = crossing(m, m.elements.id(*guid).ok_or("Нет трассы")?, host).ok_or("Трасса не пересекает конструкцию")?;
        if !c.fits(m, p, 0.) {
            return Err("Трасса выходит за пределы отверстия".into());
        }
        for other in &seen {
            let [x, y] = c.delta(other.at);
            if x < (other.width + c.width) / 2. && y < (other.height + c.height) / 2. {
                return Err("Трассы пересекаются в проходке".into());
            }
        }

        seen.push(c);
    }
    let c = seen.first().ok_or("Нет трассы")?;
    if p.fill(m).is_none_or(|fill| fill > 100. - p.reserve + 0.0001) {
        return Err("Недостаточный резерв проходки".into());
    }
    for x in [-p.width / 2., p.width / 2.] {
        for y in [-p.height / 2., p.height / 2.] {
            let q = add(add(p.at, mul(c.axes[0], x)), mul(c.axes[1], y));
            let pt = P2(q[0], q[1]);
            match m.elements.get(host) {
                Some(Element::Wall(w))
                    if (0.0..=w.start.dist(w.end)).contains(&(pt - w.start).dot((w.end - w.start).unit()))
                        && (m.base_z(w)..=m.top_z(w)).contains(&q[2]) => {}
                Some(Element::Floor(f)) if contains(&f.boundary, pt) && !f.openings.iter().any(|r| contains(r, pt)) => {}
                _ => return Err("Отверстие выходит за границы конструкции".into()),
            }
        }
    }
    if p.active() && !valid_void(m, p) {
        return Err("Проверьте фактическое отверстие".into());
    }
    for q in m.passages.iter().filter(|q| q.mark != p.mark && q.host == p.host && q.status != "blocked") {
        let [x, y] = c.axes.map(|u| dot(sub(q.at, p.at), u).abs());
        if x < (p.width + q.width) / 2. && y < (p.height + q.height) / 2. {
            return Err(format!("Пересечение с {}. Используйте существующую проходку.", q.mark));
        }
    }
    Ok(())
}
pub(in crate::low_voltage) fn passable(m: &Model, id: Id, host: Id, g: &Geom) -> bool {
    if !matches!(m.elements.get(host), Some(Element::Wall(_))) || m.hosted_voids(host).is_empty() {
        return false;
    }
    let Some(c) = intersect(m, id, host, g) else { return false };
    for p in m.passages.iter().filter(|p| p.host == m.guid(host)) {
        let attached = p.routes.contains(&m.guid(id));
        let [x, y] = c.delta(p.at);
        if attached || x < (p.width + c.width) / 2. && y < (p.height + c.height) / 2. {
            return attached
                && p.active()
                && p.compatible(m).is_ok()
                && c.fits(m, p, 0.)
                && super::super::carrier_clashes::clear(m, host, g);
        }
    }
    super::super::carrier_clashes::clear(m, host, g)
}
pub(super) fn cut(s: &mut Session, p: &Passage) -> Result<Guid, String> {
    let m = &s.model;
    let host = m.elements.id(p.host).ok_or("Нет основания")?;
    let c = crossing(m, m.elements.id(p.routes[0]).ok_or("Нет трассы")?, host).ok_or("Нет пересечения")?;
    let mut trial = Session::new();
    trial.model = s.model.clone();
    let family = (1..).map(|i| format!("Проходка {i}")).find(|name| !m.families.contains_key(name)).ok_or("Нет имени семейства")?;
    let form = |gap: f64| {
        let a = p.width / 2. + gap;
        let b = p.height / 2. + gap;
        let mut f = if p.shape == "round" {
            json!({"circle":{"centre":[0,0],"radius":a}})
        } else {
            json!({"profile":[[-a,-b],[a,-b],[a,b],[-a,b]]})
        };
        f["from"] = json!(-c.depth - if gap == 0. { 10. } else { 0. });
        f["to"] = json!(if gap == 0. { 10. } else { 2. });
        f["void"] = json!(gap == 0.);
        f
    };
    trial.execute("family",&json!({"name":family,"category":"generic","types":{"A":{}},"options":{"work_plane_based":true,"always_vertical":false},"forms":[form(2.),form(0.)]}))?;
    let (face, at) = if matches!(m.elements.get(host), Some(Element::Wall(_))) {
        ("exterior", json!(add(p.at, mul(c.normal, c.depth / 2.))))
    } else {
        ("top", json!([p.at[0], p.at[1]]))
    };
    trial.execute("component", &json!({"family":family,"at":at,"host":{"face":{"element":host,"face":face}}}))?;
    let id = trial.model.hosted_voids(host).into_iter().find(|(id, _)| !m.elements.contains_key(*id)).ok_or("Отверстие не создано")?.0;
    let guid = trial.model.guid(id);
    let mut row = p.clone();
    row.opening = Some(guid);
    if !valid_void(&trial.model, &row) {
        return Err("Осталось пересечение с конструкцией".into());
    }
    s.model = trial.model;
    Ok(guid)
}

// Only adopt single, through rectangular or circular cuts. A door or a blind recess is not a sleeve.
impl Crossing {
    pub fn existing(&self, m: &Model) -> Option<Passage> {
        for (id, voids) in m.hosted_voids(self.host) {
            if voids.len() != 1 || m.passages.iter().any(|p| p.opening == Some(m.guid(id))) {
                continue;
            }
            let points: Vec<_> =
                voids[0].iter().flatten().map(|&pt| [self.axes[0], self.axes[1], self.normal].map(|u| dot(sub(pt, self.at), u))).collect();
            let [x, y, z] =
                [0, 1, 2].map(|i| points.iter().fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], pt| [a.min(pt[i]), b.max(pt[i])]));
            if z[0] > -self.depth / 2. || z[1] < self.depth / 2. || x[0] > 0. || y[0] > 0. || x[1] < 0. || y[1] < 0. {
                continue;
            }
            let mut row = self.draft(m);
            row.width = x[1] - x[0];
            row.height = y[1] - y[0];
            let (a, b) = ((x[1] + x[0]) / 2., (y[1] + y[0]) / 2.);
            let rect = points
                .iter()
                .all(|p| ((p[0] - a).abs() - row.width / 2.).abs() < 0.01 && ((p[1] - b).abs() - row.height / 2.).abs() < 0.01);
            if !rect {
                if (row.width - row.height).abs() > 0.01
                    || !points.iter().all(|p| ((p[0] - a).hypot(p[1] - b) - row.width / 2.).abs() < 0.01)
                {
                    continue;
                }
                row.shape = "round".into();
                row.height = row.width;
            }
            row.at = add(add(self.at, mul(self.axes[0], a)), mul(self.axes[1], b));
            row.opening = Some(m.guid(id));
            row.adopted = true;
            row.status = "created".into();
            if self.fits(m, &row, 0.) && valid_void(m, &row) {
                return Some(row);
            }
        }
        None
    }
}
