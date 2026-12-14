//! Design demand from numbered camera channels; legacy AC ratings remain independent.
use super::{Id, Model, Session, component, edit, element_id, loads, only};
use crate::{
    commands::R,
    engine::Command,
    family::Category,
    low_voltage::sks::{self, Endpoint, Link, PortSide},
    model::Element,
};
use serde::{Deserialize, Deserializer, Serialize, de::Error as _};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_w: Option<f64>,
    pub budget_w: f64,
    pub port_w: f64,
    pub loss_percent: f64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "read_ports")]
    pub ports: BTreeMap<usize, f64>,
}

fn read_ports<'de, D: Deserializer<'de>>(de: D) -> Result<BTreeMap<usize, f64>, D::Error> {
    BTreeMap::<String, f64>::deserialize(de)?
        .into_iter()
        .map(|(key, watts)| {
            let n = key
                .parse::<usize>()
                .ok()
                .filter(|_| !key.starts_with('0') && key.bytes().all(|c| c.is_ascii_digit()))
                .ok_or_else(|| D::Error::custom("PoE port keys must be positive integer strings without leading zeroes"))?;
            Ok((n, watts))
        })
        .collect()
}

impl Settings {
    pub(crate) fn check(&self, m: &Model, id: Id) -> Result<(), String> {
        let n = switch_ports(m, id).ok_or("Для PoE выберите коммутатор СКС с корректным числом портов")?;
        let valid = |w: f64| (0.0..=1e9).contains(&w);
        if !valid(self.budget_w)
            || !valid(self.port_w)
            || self.base_w.is_some_and(|v| !valid(v))
            || !(0.0..100.0).contains(&self.loss_percent)
            || self.ports.iter().any(|(&i, &v)| !(1..=n).contains(&i) || !valid(v))
        {
            return Err("Проверьте мощность, номера портов и потери PoE (от 0 до <100%)".into());
        }
        Ok(())
    }
}

fn switch_ports(m: &Model, id: Id) -> Option<usize> {
    sks::device(m, id).filter(|v| v.category == Category::NetworkSwitch).map(|v| v.ports)
}

const CMD: &str = "rack_poe";
pub(crate) const SET: Command = edit(
    CMD,
    "Rack PoE settings",
    &[],
    "{device:id|GUID,base_w?:number,budget_w:number,port_w:number,loss_percent:number,ports?:{port_number:limit_w}} Enable PoE accounting on a switch. AC demand equals base_w + sum(camera W / (1 - loss_percent/100)); budget and port limits are at the switch output. Zero port limit disables PoE. Omit base_w if unknown. reset:true by itself restores existing AC accounting.",
    set,
);
fn set(s: &mut Session, p: &Value) -> R {
    let keys = ["base_w", "budget_w", "port_w", "loss_percent", "ports"];
    only(CMD, p, &["device", "base_w", "budget_w", "port_w", "loss_percent", "ports", "reset"])?;
    let id = element_id(CMD, &s.model, &p["device"])?;
    let n = switch_ports(&s.model, id).filter(|_| !s.model.is_pinned(id)).ok_or("Выберите незакреплённый коммутатор СКС")?;
    let mut rating = component(&s.model, id)?.rack_rating.clone().unwrap_or_default();
    let reset = p.get("reset").map(|v| v.as_bool().ok_or("reset принимает true или false")).transpose()?.unwrap_or(false);
    rating.poe = if reset {
        if keys.iter().any(|k| p.get(*k).is_some()) {
            return Err("Сброс PoE не принимает настройки".into());
        }
        None
    } else {
        let number = |k: &str| p[k].as_f64().ok_or_else(|| format!("PoE: укажите число в поле {k}"));
        if p.get("ports").is_some_and(|v| v.as_object().is_none_or(|v| v.len() > n)) {
            return Err("PoE: укажите ограничения по существующим номерам портов".into());
        }
        let settings = Settings {
            base_w: p.get("base_w").map(|_| number("base_w")).transpose()?,
            budget_w: number("budget_w")?,
            port_w: number("port_w")?,
            loss_percent: number("loss_percent")?,
            ports: p
                .get("ports")
                .map(read_ports)
                .transpose()
                .map_err(|_| "PoE: укажите численные ограничения по номерам портов")?
                .unwrap_or_default(),
        };
        settings.check(&s.model, id)?;
        Some(settings)
    };
    let Some(Element::Component(c)) = s.model_mut().elements.get_mut(id) else { return Err("Missing switch".into()) };
    c.rack_rating = (rating.poe.is_some() || rating.watts.is_some()).then_some(rating);
    Ok(json!({"device":id,"poe":c.rack_rating.as_ref().and_then(|r|r.poe.as_ref())}))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Issue {
    SwitchUnconfigured,
    PortDisabled,
    MissingCameraWatts,
    PortOverload,
}

#[derive(Serialize)]
pub struct Port {
    pub camera: Id,
    pub camera_w: Option<f64>,
    pub required_w: Option<f64>,
    pub limit_w: Option<f64>,
    pub issue: Option<Issue>,
}
#[derive(Default, Serialize)]
pub struct Switch {
    pub base_w: Option<f64>,
    pub required_w: f64,
    pub budget_w: Option<f64>,
    pub ac_w: Option<f64>,
    pub overload: bool,
    pub ports: BTreeMap<usize, Port>,
}

impl Switch {
    pub fn incomplete(&self) -> bool {
        self.base_w.is_none() || self.overload || self.ports.values().any(|p| p.issue.is_some())
    }
}

#[derive(Serialize)]
pub struct Unmatched {
    pub camera: Id,
    pub panel: Endpoint,
}
#[derive(Default, Serialize)]
pub struct Report {
    pub switches: BTreeMap<Id, Switch>,
    pub unmatched: Vec<Unmatched>,
}
impl Report {
    pub(super) fn is_empty(&self) -> bool {
        self.switches.is_empty() && self.unmatched.is_empty()
    }
}

pub fn report(m: &Model, links: &[Link], members: impl IntoIterator<Item = Id>) -> Report {
    let members = members.into_iter().collect::<BTreeSet<_>>();
    let mut result = Report::default();
    let settings = |id| component(m, id).ok()?.rack_rating.as_ref()?.poe.as_ref();
    for &id in &members {
        if let Some(s) = settings(id) {
            result.switches.insert(id, Switch { base_w: s.base_w, budget_w: Some(s.budget_w), ..Switch::default() });
        }
    }
    for row in sks::rows(links) {
        let Some(end) = row.outlet.filter(|e| e.side == PortSide::Outlet) else { continue };
        if sks::device(m, end.device).is_none_or(|d| d.category != Category::Camera) {
            continue;
        }
        let Some(switch) = row.switch else {
            if let Some(panel) = row.patch.filter(|e| members.contains(&e.device)) {
                result.unmatched.push(Unmatched { camera: end.device, panel });
            }
            continue;
        };
        if !members.contains(&switch.device) {
            continue;
        }
        let s = settings(switch.device);
        let camera_w = component(m, end.device).ok().and_then(|c| loads::watts(m, c));
        let required_w = camera_w.zip(s).map(|(w, s)| w / (1. - s.loss_percent / 100.));
        let limit_w = s.map(|s| s.ports.get(&switch.port).copied().unwrap_or(s.port_w));
        let issue = match (limit_w, required_w) {
            (None, _) => Some(Issue::SwitchUnconfigured),
            (Some(0.), _) => Some(Issue::PortDisabled),
            (_, None) => Some(Issue::MissingCameraWatts),
            (Some(limit), Some(w)) if w > limit.next_up() => Some(Issue::PortOverload),
            _ => None,
        };
        result
            .switches
            .entry(switch.device)
            .or_default()
            .ports
            .insert(switch.port, Port { camera: end.device, camera_w, required_w, limit_w, issue });
    }
    for switch in result.switches.values_mut() {
        // Preserve exact budget boundaries when many small decimal loads are summed.
        let mut correction = 0.;
        for w in switch.ports.values().filter_map(|p| p.required_w) {
            let term = w - correction;
            let sum = switch.required_w + term;
            correction = (sum - switch.required_w) - term;
            switch.required_w = sum;
        }
        switch.overload = switch.budget_w.is_some_and(|budget| switch.required_w > budget.next_up());
        switch.ac_w = switch.budget_w.map(|_| switch.base_w.unwrap_or_default() + switch.required_w);
    }
    result
}
