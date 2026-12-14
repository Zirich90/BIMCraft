//! Front-view coordinates as fractions of the housing, measured from the top left.
//! The terminal number is permanent. Changing the arrangement only moves its contact.
use super::{Component, Element, Id, Layout, Model};
use crate::{
    family::Category,
    low_voltage::sks::{self, PortSide},
    view3d::P3,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LayoutSpec {
    pub rows: usize,
    pub group: usize,
    pub vertical: bool,
    pub left: f64,
    pub right: f64,
}
impl Default for LayoutSpec {
    fn default() -> Self {
        Self { rows: 1, group: 6, vertical: false, left: 0.04, right: 0.96 }
    }
}
impl LayoutSpec {
    pub fn standard(switch: bool, ports: usize) -> Self {
        let rows = ports.max(1).div_ceil(24).max(if switch && ports > 8 { 2 } else { 1 });
        let width = (ports.div_ceil(rows) as f64 / 24.).clamp(0.15, 1.) * 0.9;
        Self { rows, group: if switch { 4 } else { 6 }, vertical: switch, left: 0.05, right: 0.05 + width }
    }
    pub(crate) fn check(self) -> Result<(), String> {
        if !(1..=4).contains(&self.rows)
            || !(1..=96).contains(&self.group)
            || !(0.0..=1.).contains(&self.left)
            || !(0.0..=1.).contains(&self.right)
            || self.right - self.left < 0.1 - f64::EPSILON
        {
            return Err("Invalid front panel rows, group or horizontal limits".into());
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Panel {
    pub ports: usize,
    pub side: PortSide,
    pub layout: LayoutSpec,
}
impl Panel {
    pub fn columns(self) -> usize {
        self.ports.div_ceil(self.layout.rows)
    }
    pub fn jack(self, number: usize) -> Option<[f64; 2]> {
        if !(1..=self.ports).contains(&number) {
            return None;
        }
        let spec = self.layout;
        let index = number - 1;
        let columns = self.columns();
        let (x, y) = if spec.vertical { (index / spec.rows, index % spec.rows) } else { (index % columns, index / columns) };
        let pitch = |column: usize| column as f64 + 0.38 * (column / spec.group) as f64;
        let fraction = (pitch(x) + 0.5) / (pitch(columns - 1) + 1.);
        Some([spec.left + fraction * (spec.right - spec.left), (y as f64 + 0.5) / spec.rows as f64])
    }
}

pub fn panel(m: &Model, id: Id) -> Option<Panel> {
    let info = sks::device(m, id)?;
    let side = match info.category {
        Category::NetworkSwitch => PortSide::Switch,
        Category::PatchPanel => PortSide::Front,
        _ => return None,
    };
    let Element::Component(c) = m.elements.get(id)? else { return None };
    let layout = m
        .families
        .get(&c.family)?
        .device_passports
        .get(&c.type_name)
        .and_then(|p| p.front)
        .unwrap_or_else(|| LayoutSpec::standard(side == PortSide::Switch, info.ports));
    Some(Panel { ports: info.ports, side, layout })
}

pub(super) fn shared(a: &Component, b: &Component) -> bool {
    matches!((a.rack,b.rack),(Some(Layout::Member{cabinet:x,..}),Some(Layout::Member{cabinet:y,..})) if x==y)
}

pub(crate) fn contact(m: &Model, c: &Component, id: Id, port: usize) -> Option<P3> {
    let [x, y] = panel(m, id)?.jack(port)?;
    let [lo, hi] = super::bounds(m, c).ok()?;
    Some([lo[0] + x * (hi[0] - lo[0]), lo[1], hi[2] - y * (hi[2] - lo[2])])
}

pub(crate) fn direct(m: &Model, a: sks::Endpoint, b: sks::Endpoint) -> bool {
    let (Some(Element::Component(src)), Some(Element::Component(dst))) = (m.elements.get(a.device), m.elements.get(b.device)) else {
        return false;
    };
    shared(src, dst) && matches!((a.side, b.side), (PortSide::Front, PortSide::Switch) | (PortSide::Switch, PortSide::Front))
}
