//! AC-side estimate. Each UPS must carry its entire reachable load after loss of the other feed.
use super::{
    Circuit, Component, Element, Id, Layout, Model, Session, UPS, UPS_RU, component, edit, element_id, members, only, output_count, poe,
};
use crate::low_voltage::sks;
use crate::{
    commands::{R, flag},
    engine::Command,
    model::Guid,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rating {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watts: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poe: Option<poe::Settings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usable_wh: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curve: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_minutes: Option<f64>,
}
pub fn is_ups(c: &Component) -> bool {
    matches!(c.family.as_str(), UPS | UPS_RU)
}
impl Rating {
    pub(crate) fn check(&self, c: &Component) -> Result<(), String> {
        let valid = |v: f64| (0.001..=1e9).contains(&v);
        if self.watts.is_some_and(|w| !valid(w)) || (self.watts.is_none() && self.poe.is_none()) {
            return Err("Проверьте мощность в Вт".into());
        }
        if !is_ups(c) {
            if self.usable_wh.is_some() || !self.curve.is_empty() || self.required_minutes.is_some() || output_count(&c.family) > 0 {
                return Err("Эти параметры допустимы только для ИБП".into());
            }
            return Ok(());
        }
        let watts = self.watts.ok_or("Укажите предел мощности ИБП")?;
        if self.usable_wh.is_some() != self.curve.is_empty() || self.usable_wh.is_some_and(|v| !valid(v)) {
            return Err("Задайте ровно одно: полезную энергию ИБП в Вт·ч или паспортную кривую автономии".into());
        }
        if self.required_minutes.is_some_and(|v| !valid(v)) {
            return Err("Проверьте требуемое время автономии в минутах".into());
        }
        if !self.curve.is_empty()
            && (!(2..=64).contains(&self.curve.len())
                || self.curve.iter().any(|&[w, min]| !valid(w) || w > watts || !valid(min))
                || self.curve.windows(2).any(|p| p[0][0] >= p[1][0] || p[0][1] < p[1][1]))
        {
            return Err("Кривая ИБП: 2–64 точки [Вт, минуты], мощность строго возрастает до номинала, минуты не возрастают".into());
        }
        Ok(())
    }

    fn curve_minutes(&self, watts: f64) -> Option<f64> {
        let [first, _] = *self.curve.first()?;
        let [last, _] = *self.curve.last()?;
        // Allow one ULP at a boundary for rounding of additive decimal loads.
        if !(first.next_down()..=last.next_up()).contains(&watts) {
            return None;
        }
        let watts = watts.clamp(first, last);
        let upper = self.curve.partition_point(|p| p[0] < watts);
        let [w1, min1] = *self.curve.get(upper)?;
        if watts >= w1.next_down() {
            return Some(min1);
        }
        let [w0, min0] = *self.curve.get(upper.checked_sub(1)?)?;
        if watts <= w0.next_up() {
            return Some(min0);
        }
        let t = (watts - w0) / (w1 - w0);
        Some((1. - t).mul_add(min0, t * min1).clamp(min1, min0))
    }
}
const CMD: &str = "rack_rating";
pub(crate) const SET: Command = edit(
    CMD,
    "Rack power rating",
    &[],
    "{device:id|GUID,watts:number,usable_wh?:number,curve?:[[watts,minutes],...],required_minutes?:number} AC input W for a rack load, or input W for a camera (type passport by default). A UPS takes rated output W and exactly one of usable output Wh or 2–64 runtime points, with optional required runtime in minutes. Use reset:true alone with device to restore type defaults.",
    set,
);
fn set(s: &mut Session, p: &Value) -> R {
    only(CMD, p, &["device", "watts", "usable_wh", "curve", "required_minutes", "reset"])?;
    let id = element_id(CMD, &s.model, &p["device"])?;
    let c = component(&s.model, id)?;
    let camera = sks::device(&s.model, id).is_some_and(|d| d.category == crate::family::Category::Camera);
    if s.model.is_pinned(id)
        || (!camera && (!matches!(c.rack, Some(Layout::Member { .. })) || !Circuit::read(&s.model).on(id).any(|v| !v.output)))
    {
        return Err("Выберите незакреплённую камеру или прибор с вводом питания в шкафу".into());
    }
    let poe = c.rack_rating.as_ref().and_then(|r| r.poe.clone());
    let rating = if flag(CMD, p, "reset")? {
        if ["watts", "usable_wh", "curve", "required_minutes"].iter().any(|k| p.get(*k).is_some()) {
            return Err("Сброс не принимает значения".into());
        }
        poe.map(|poe| Rating { poe: Some(poe), ..Rating::default() })
    } else {
        let watts = p["watts"].as_f64().ok_or("Укажите мощность в Вт")?;
        let usable_wh = p.get("usable_wh").map(|v| v.as_f64().ok_or("Укажите полезную энергию в Вт·ч")).transpose()?;
        let required_minutes =
            p.get("required_minutes").map(|v| v.as_f64().ok_or("Укажите требуемое время автономии в минутах")).transpose()?;
        let curve = if let Some(v) = p.get("curve") {
            if v.as_array().is_none_or(|a| !(2..=64).contains(&a.len())) {
                return Err("Укажите 2–64 точки паспортной кривой ИБП".into());
            }
            Vec::<[f64; 2]>::deserialize(v).map_err(|_| "Каждая точка паспортной кривой ИБП должна содержать [Вт, минуты]")?
        } else {
            Vec::new()
        };
        let value = Rating { watts: Some(watts), poe, usable_wh, curve, required_minutes };
        value.check(c)?;
        Some(value)
    };
    let Some(Element::Component(c)) = s.model_mut().elements.get_mut(id) else { return Err("Missing device".into()) };
    c.rack_rating = rating;
    Ok(json!({"device":id,"rating":c.rack_rating}))
}

pub fn watts(m: &Model, c: &Component) -> Option<f64> {
    c.rack_rating.as_ref().and_then(|r| r.watts).or_else(|| m.families.get(&c.family)?.device_passports.get(&c.type_name)?.power_w)
}
#[derive(Serialize, Default)]
pub struct Load {
    pub device: Id,
    pub watts: f64,
    pub consumers: BTreeSet<Id>,
    pub missing: BTreeSet<Id>,
    pub overload: bool,
    pub minutes: Option<f64>,
    pub outside_curve: bool,
    pub meets_requirement: Option<bool>,
}
#[derive(Serialize, Default)]
pub struct Report {
    pub watts: f64,
    pub missing: BTreeSet<Id>,
    pub ups: Vec<Load>,
    #[serde(skip_serializing_if = "poe::Report::is_empty")]
    pub poe: poe::Report,
}
pub fn report(m: &Model, host: Guid, net: &Circuit) -> Report {
    let poe = poe::report(m, &sks::links(m), members(m, host).map(|v| v.0));
    let mut result = Report { poe, ..Report::default() };
    let demand = |id, c| {
        if let Some(switch) = result.poe.switches.get(&id)
            && let Some(ac_w) = switch.ac_w
        {
            return (Some(ac_w), switch.incomplete());
        }
        (watts(m, c), result.poe.switches.contains_key(&id))
    };
    let mut children = BTreeMap::<Id, Vec<Id>>::new();
    for (&child, parents) in &net.upstream {
        for &parent in parents {
            children.entry(parent).or_default().push(child);
        }
    }
    let unknown = net.ports.values().filter(|p| p.output && p.busy && p.peer.is_none()).map(|p| p.device).collect::<BTreeSet<_>>();
    for (id, c, _, _, _) in members(m, host) {
        if !is_ups(c) {
            if output_count(&c.family) == 0 && net.upstream.contains_key(&id) {
                let (w, incomplete) = demand(id, c);
                result.watts += w.unwrap_or_default();
                if w.is_none() || incomplete {
                    result.missing.insert(id);
                }
            } else if result.poe.switches.get(&id).is_some_and(|v| !v.ports.is_empty()) {
                result.missing.insert(id);
            }
            continue;
        }
        let mut load = Load { device: id, ..Default::default() };
        let mut correction = 0.;
        let mut stack = vec![id];
        let mut seen = BTreeSet::new();
        while let Some(node) = stack.pop() {
            if !seen.insert(node) {
                continue;
            }
            if unknown.contains(&node) {
                load.missing.insert(node);
            }
            if node != id {
                let Ok(child) = component(m, node) else {
                    load.missing.insert(node);
                    continue;
                };
                // A downstream UPS can charge its battery. Its output rating is not its input demand.
                if is_ups(child) {
                    load.missing.insert(node);
                    continue;
                }
                if output_count(&child.family) == 0 {
                    load.consumers.insert(node);
                    let (w, incomplete) = demand(node, child);
                    if w.is_none() || incomplete {
                        load.missing.insert(node);
                    }
                    if let Some(w) = w {
                        // Keep many small loads from accumulating rounding error at the curve boundaries.
                        let w = w - correction;
                        let sum = load.watts + w;
                        correction = (sum - load.watts) - w;
                        load.watts = sum;
                    }
                }
            }
            if let Some(next) = children.get(&node) {
                stack.extend(next);
            }
        }
        if let Some(r) = &c.rack_rating
            && let Some(limit) = r.watts
        {
            load.overload = load.watts > limit.next_up();
            if load.missing.is_empty() && !load.overload && load.watts > 0. {
                if let Some(wh) = r.usable_wh {
                    load.minutes = Some(60. * wh / load.watts).filter(|v| v.is_finite());
                } else if !r.curve.is_empty() {
                    load.minutes = r.curve_minutes(load.watts);
                    load.outside_curve = load.minutes.is_none();
                }
                load.meets_requirement = load.minutes.zip(r.required_minutes).map(|(minutes, required)| minutes >= required.next_down());
            }
        }
        result.ups.push(load);
    }
    result.ups.sort_by_key(|r| r.device);
    result
}

#[cfg(test)]
#[test]
fn sums_many_decimal_loads_at_curve_end_and_interior() {
    let mut s = Session::new();
    let rack = s.execute("component", &json!({"family":"Rack","at":[500,300]})).unwrap()["id"].as_u64().unwrap();
    let ups = s.execute("rack_insert", &json!({"cabinet":rack,"family":"Rack UPS","slot":1})).unwrap()["device"].as_u64().unwrap();
    let host = s.model.guid(rack);
    let mut circuit = Circuit::default();
    let rating = Rating { watts: Some(0.1), ..Rating::default() };
    for slot in 3..=42 {
        let id = s.execute("component", &json!({"family":"Network Switch","at":[500,300]})).unwrap()["id"].as_u64().unwrap();
        s.execute("rack_layout", &json!({"cabinet":rack,"device":id,"slot":slot})).unwrap();
        let Some(Element::Component(c)) = s.model_mut().elements.get_mut(id) else { panic!() };
        c.rack_rating = Some(rating.clone());
        circuit.upstream.insert(id, vec![ups]);
    }
    for (watts, curve) in [(4., vec![[1., 90.], [4., 60.]]), (6., vec![[1., 90.], [4., 60.], [6., 10.]])] {
        s.execute("rack_rating", &json!({"device":ups,"watts":watts,"curve":curve,"required_minutes":60})).unwrap();
        let result = report(&s.model, host, &circuit);
        let load = &result.ups[0];
        assert_eq!(load.watts, 4.);
        assert_eq!(load.minutes, Some(60.));
        assert_eq!(load.meets_requirement, Some(true));
        assert!(!load.overload && !load.outside_curve);
    }
}
