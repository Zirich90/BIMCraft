//! Version 1 of the geometry payload. No model identifiers or file paths.
use crate::geom::{P2, Region};
use serde::{Deserialize, Serialize};
#[derive(Serialize, Deserialize)]
pub struct Beam {
    pub bottom: f64,
    pub footprint: Vec<P2>,
    pub direction: P2,
    pub horizontal: bool,
}
#[derive(Serialize, Deserialize)]
pub struct Input {
    pub region: Region,
    pub walls: Vec<(P2, P2)>,
    pub beams: Vec<Beam>,
    pub elevations: (f64, f64),
    pub reach: f64,
    pub margin: f64,
    pub heat: bool,
    pub remaining: usize,
}
