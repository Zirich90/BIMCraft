//! Type defaults for new devices. Instance identity, addresses and links never enter a family.
use super::systems::System;
use crate::{
    family::Family,
    model::{Component, ElectricalTerminal, Element, Id, MAX_COORD, Model, text},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DevicePassport {
    pub manufacturer: String,
    pub designation: String,
    pub article: String,
    pub brand: String,
    pub voltage_v: Option<f64>,
    pub power_w: Option<f64>,
    pub systems: Vec<System>,
    pub ports: Vec<Port>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub body: Vec<super::device_shape::Body>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub front: Option<super::rack::front::LayoutSpec>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub symbol: Vec<super::device_shape::Stroke>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Port {
    pub name: String,
    pub system: String,
    pub purpose: String,
    pub output: Option<bool>,
    pub load_ma: Option<f64>,
    pub standby_ma: Option<f64>,
    pub fire_ma: Option<f64>,
    pub limit_ma: Option<f64>,
}

impl From<&ElectricalTerminal> for Port {
    fn from(p: &ElectricalTerminal) -> Self {
        Self {
            name: p.name.clone(),
            system: p.system.clone(),
            purpose: p.purpose.clone(),
            output: p.output,
            load_ma: p.load_ma,
            standby_ma: p.standby_ma,
            fire_ma: p.fire_ma,
            limit_ma: p.limit_ma,
        }
    }
}

pub const MAX_PORTS: usize = 128;

impl DevicePassport {
    pub fn check(&self) -> Result<(), String> {
        self.check_geometry()?;
        if let Some(front) = self.front {
            front.check()?;
        }
        for (key, value) in
            [("manufacturer", &self.manufacturer), ("designation", &self.designation), ("article", &self.article), ("brand", &self.brand)]
        {
            text("device_passports", key, value)?;
        }
        if [self.voltage_v, self.power_w].into_iter().flatten().any(|v| !v.is_finite() || v <= 0.0 || v > MAX_COORD) {
            return Err("Укажите положительные напряжение и мощность или отключите ненужные поля.".into());
        }
        if self.systems.iter().collect::<BTreeSet<_>>().len() != self.systems.len() {
            return Err("Система прибора указана дважды.".into());
        }
        if self.ports.len() > MAX_PORTS {
            return Err(format!("Допускается до {MAX_PORTS} портов."));
        }
        let mut names = BTreeSet::new();
        for p in &self.ports {
            text("device_passports", "name", &p.name)?;
            if p.name.trim().is_empty() || p.name.trim() != p.name || !names.insert(p.name.to_lowercase()) {
                return Err(format!("Задайте уникальное имя порта без пробелов по краям «{}».", p.name));
            }
            if !matches!(p.purpose.as_str(), "als" | "dc" | "ac" | "data")
                || !(matches!(p.system.as_str(), "power" | "dc") || System::GRAPHIC_SYSTEMS.iter().any(|s| s.code() == p.system))
            {
                return Err(format!("Проверьте систему и назначение порта «{}».", p.name));
            }
            if [p.load_ma, p.limit_ma, p.standby_ma, p.fire_ma].into_iter().flatten().any(|v| !(0.0..=MAX_COORD).contains(&v)) {
                return Err(format!("Проверьте токи порта «{}» (мА).", p.name));
            }
        }
        Ok(())
    }
}

pub(crate) fn check(f: &Family) -> Result<(), String> {
    for (ty, passport) in &f.device_passports {
        if f.is_annotation() || !f.types.contains_key(ty) {
            return Err(format!("device_passports: unknown device type '{ty}'"));
        }
        passport.check()?;
    }
    Ok(())
}

pub fn product<'a>(model: &'a Model, family: &str, ty: &str) -> Option<&'a crate::library::Product> {
    let id = model.library.id(&crate::library::Kind::FamilyType, &format!("{family}: {ty}"))?;
    model.library.get(id)?.product.as_ref()
}

/// Keep the fields used by specifications and node labels in the project catalogue.
/// Preserve mass and other product data that the passport does not edit.
pub(crate) fn update_products(m: &mut Model, name: &str, f: &Family, previous: Option<&Family>) -> Result<(), String> {
    if f.device_passports.is_empty() {
        return Ok(());
    }
    m.sync_library();
    for (ty, p) in &f.device_passports {
        let before = previous.and_then(|old| old.device_passports.get(ty));
        if before == Some(p) {
            continue;
        }
        let mut item = product(m, name, ty).cloned().unwrap_or_default();
        for (field, new, old) in [
            (&mut item.description, &p.designation, before.map(|b| &b.designation)),
            (&mut item.brand, &p.brand, before.map(|b| &b.brand)),
            (&mut item.article, &p.article, before.map(|b| &b.article)),
            (&mut item.manufacturer, &p.manufacturer, before.map(|b| &b.manufacturer)),
        ] {
            if !new.is_empty() || old.is_some_and(|s| !s.is_empty()) {
                field.clone_from(new);
            }
        }
        let value = (item != crate::library::Product::default()).then_some(item);
        m.library.set_product(&crate::library::Kind::FamilyType, &format!("{name}: {ty}"), value)?;
    }
    Ok(())
}

pub(crate) fn place(m: &mut Model, mut comp: Component) -> Id {
    let passport = m.families.get(&comp.family).and_then(|f| f.device_passports.get(&comp.type_name)).cloned();
    let Some(passport) = passport.filter(|_| comp.is_placed()) else { return m.insert(Element::Component(comp)) };
    if comp.systems.is_empty() {
        comp.systems = passport.systems;
    }
    let id = m.insert(Element::Component(comp));
    let device = m.guid(id);
    for p in passport.ports {
        m.insert(Element::ElectricalTerminal(ElectricalTerminal {
            device,
            name: p.name,
            system: p.system,
            purpose: p.purpose,
            address: String::new(),
            network_port: None,
            output: p.output,
            load_ma: p.load_ma,
            limit_ma: p.limit_ma,
            standby_ma: p.standby_ma,
            fire_ma: p.fire_ma,
        }));
    }
    id
}

#[cfg(test)]
mod tests {
    use crate::{engine::Session, model::Element};
    use serde_json::json;

    #[test]
    fn type_ports_are_independent_and_round_trip() {
        let mut s = Session::new();
        let r = s.script(r#"
family {"name":"Unit","category":"equipment","types":{"A":{},"B":{}},"device_passports":{"A":{"manufacturer":"Test","article":"A1","voltage_v":24,"power_w":1.2,"systems":["sps","ots"],"ports":[{"name":"Loop","system":"sps","purpose":"als","standby_ma":2,"fire_ma":5,"output":false}]}}}
component {"family":"Unit","type":"A","at":[0,0]}
component {"family":"Unit","type":"A","at":[400,0]}
component {"family":"Unit","type":"B","at":[800,0]}
"#).unwrap();
        let ports: Vec<_> = s
            .model
            .elements
            .with_guids()
            .filter_map(|(_, g, e)| match e {
                Element::ElectricalTerminal(p) => Some((g, p.clone())),
                _ => None,
            })
            .collect();
        let product = super::product(&s.model, "Unit", "A").unwrap();
        assert_eq!(product.article, "A1");
        assert_eq!(product.manufacturer, "Test");
        assert_eq!(ports.len(), 2);
        assert_ne!(ports[0].0, ports[1].0);
        assert_ne!(ports[0].1.device, ports[1].1.device);
        for (_, p) in &ports {
            assert_eq!(p.fire_ma, Some(5.0));
            assert!(p.address.is_empty() && p.network_port.is_none());
            let Some(Element::Component(c)) = s.model.elements.get(p.device) else { panic!() };
            assert_eq!(c.type_name, "A");
            assert_eq!(c.systems.len(), 2);
        }
        let mut other = Session::new();
        other.execute("family", &json!({"name":"Unit","definition":r[0]["family"]})).unwrap();
        assert_eq!(other.model.families["Unit"].device_passports, s.model.families["Unit"].device_passports);
        s.execute("family", &json!({"name":"Unit","device_passports":{}})).unwrap();
        assert!(matches!(s.model.elements.get(ports[0].0),Some(Element::ElectricalTerminal(p)) if p == &ports[0].1));
    }

    #[test]
    fn invalid_passports_do_not_change_the_family() {
        let mut s = Session::new();
        s.execute("family", &json!({"name":"Unit","category":"equipment","types":{"A":{}}})).unwrap();
        for bad in [
            json!({"B":{}}),
            json!({"A":{"power_w":-1}}),
            json!({"A":{"systems":["sps","sps"]}}),
            json!({"A":{"ports":[{"name":"DC","purpose":"dc","system":"dc"},{"name":"dc","purpose":"dc","system":"dc"}]}}),
            json!({"A":{"ports":[{"name":"DC","purpose":"dc","system":"dc","address":"42"}]}}),
            json!({"A":{"ports":[{"name":"DC","purpose":"dc","system":"dc","limit_ma":-1}]}}),
        ] {
            assert!(s.execute("family", &json!({"name":"Unit","device_passports":bad})).is_err(), "{bad}");
            assert!(s.model.families["Unit"].device_passports.is_empty());
        }
    }
}
