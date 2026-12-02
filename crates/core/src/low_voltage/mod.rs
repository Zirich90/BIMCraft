//! Low-voltage design and document production.
pub(crate) mod calc;
pub(crate) mod carrier;
pub(crate) mod catalogue;
pub mod coverage;
pub(crate) mod device_path;
#[cfg(test)]
mod device_path_tests;
pub(crate) mod diagram_devices;
pub(crate) mod diagram_layout;
mod diagram_overview;
pub(crate) mod diagrams;
pub(crate) mod documents;
pub mod equipment;
pub(crate) mod faults;
pub(crate) mod fire_design;
pub(crate) mod junction;
pub(crate) mod layout;
pub(crate) mod lines;
pub(crate) mod network_reports;
#[cfg(test)]
mod node_tests;
pub mod nodes;
pub(crate) mod ods;
mod odt;
#[cfg(test)]
mod odt_tests;
pub mod ports;
pub(crate) mod routing;
pub mod sks;
mod sks_sheet;
#[cfg(test)]
mod sks_tests;
mod spds;
pub mod systems;
pub(crate) mod wire_geometry;
pub(crate) mod zone_geometry;
pub(crate) mod zones;

pub use device_path::preview_device_wire;
pub use diagrams::electrical_diagram_preview;
pub use lines::{route_ending_at, route_head, route_members, wire_ending_at, wire_ends_at};

use crate::model::{Element, Model};

pub(crate) fn check(model: &Model) -> Result<(), String> {
    lines::check(model)?;
    sks::check(model)
}

pub(crate) fn check_element(model: &Model, who: &str, element: &Element) -> Result<(), String> {
    match element {
        Element::FireZone(zone) => zones::check_zone(model, who, zone),
        Element::ElectricalTerminal(terminal) => lines::check_terminal(model, who, terminal),
        _ => Ok(()),
    }
}

// Add fork-specific migrations here only when older data needs conversion.
// Existing missing fields are handled by serde defaults.
pub(crate) fn migrate(_model: &mut Model) {}

pub(crate) fn unknown_fields(category: &str, value: &serde_json::Value) -> Option<Vec<String>> {
    use crate::lenient::unknown;
    Some(match category {
        "electricalnode" => unknown::<nodes::ElectricalNode>(value),
        "electricalline" => unknown::<lines::ElectricalLine>(value),
        "electricalterminal" => unknown::<lines::ElectricalTerminal>(value),
        "fire_zone" => unknown::<zones::FireZone>(value),
        _ => return None,
    })
}

#[cfg(test)]
mod ports_tests;
