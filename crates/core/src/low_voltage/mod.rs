//! Low-voltage design and document production.
pub mod addresses;
pub mod assemblies;
pub(crate) mod calc;
pub(crate) mod carrier;
pub mod carrier_clashes;
pub mod carrier_edit;
pub(crate) mod catalogue;
pub mod coverage;
pub(crate) mod device_path;
#[cfg(test)]
mod device_path_tests;
pub mod device_shape;
pub(crate) mod diagram_devices;
pub(crate) mod diagram_layout;
mod diagram_overview;
pub(crate) mod diagrams;
pub(crate) mod documents;
pub mod equipment;
pub(crate) mod faults;
pub use faults::line_faults;
pub(crate) mod fire_design;
pub mod hardware;
pub(crate) mod junction;
pub(crate) mod layout;
pub(crate) mod lines;
pub mod load;
pub mod marking;
pub mod network;
pub(crate) mod network_reports;
#[cfg(test)]
mod node_tests;
pub mod nodes;
pub(crate) mod ods;
mod odt;
#[cfg(test)]
mod odt_tests;
pub mod orthogonal;
#[cfg(test)]
mod passage_tests;
pub mod passages;
pub mod passport;
mod placement;
pub mod ports;
pub mod quantity;
#[cfg(test)]
mod quantity_tests;
pub mod rack;
#[cfg(test)]
mod rack_tests;
pub(crate) mod routing;
pub mod sks;
pub mod sks_reports;
mod sks_sheet;
#[cfg(test)]
mod sks_tests;
mod spds;
pub mod support_catalogue;
pub mod systems;
pub(crate) mod wire_geometry;
pub mod zone_geometry;
pub(crate) mod zones;

pub use device_path::{device_carriers, preview_device_wire};
pub use diagrams::electrical_diagram_preview;
pub use lines::{route_ending_at, route_head, route_members, wire_ending_at, wire_ends_at};

use crate::model::{Element, Model};

pub(crate) fn check(model: &Model) -> Result<(), String> {
    rack::check(model)?;
    assemblies::check(model)?;
    quantity::check(&model.spec_groups)?;
    passages::check(model)?;
    support_catalogue::check(&model.support_products)?;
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
