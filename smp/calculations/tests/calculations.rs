//! Fast checks for the same functions the native commands and WASM scripts call.
use bimcraft_design_calculations::{amplifier, battery, parts, sound, voltage};
use serde_json::json;

#[test]
fn battery_distinguishes_a_missing_factor_from_insufficient_capacity() {
    let mut data = json!({"standby_a":0.5,"fire_a":1,"source_a":0,"end_capacity_percent":100,"installed_ah":10});
    assert_eq!(battery(&data).unwrap()["status"], "missing_data");
    data["load_factor"] = json!(1);
    let result = battery(&data).unwrap();
    assert_eq!(result["required_ah"], 13.0);
    assert_eq!(result["status"], "insufficient_capacity");
}
#[test]
fn voltage_accounts_for_the_return_conductor_and_downstream_load() {
    let segment = json!({"length_m":100,"ohm_per_km":10,"load_ma":250,"min_v":23});
    let result = voltage(&json!({"source_v":24,"segments":[segment,segment]})).unwrap();
    assert_eq!(result["segments"][0]["voltage_v"], 23.0);
    assert_eq!(result["segments"][1]["voltage_v"], 22.5);
    assert_eq!(result["segments"][1]["below_minimum"], true);
}
#[test]
fn amplifier_reports_unknown_taps() {
    let result = amplifier(&json!({"rated_w":100,"taps_w":[25,null]})).unwrap();
    assert_eq!(result["missing_taps"], json!([2]));
    assert!(result["total_w"].is_null());
}
#[test]
fn sound_reports_a_measured_point_below_the_minimum() {
    let result = sound(&json!({"room":"other","points":[{"noise_dba":60,"signal_dba":65}]})).unwrap();
    assert_eq!(result["points"][0]["violations"], json!(["below_minimum"]));
}
#[test]
fn supports_include_both_ends_of_a_run() {
    let result = parts(&json!({"runs":[{"length_m":6,"support_pitch_m":1.5,"section_m":3}]})).unwrap();
    assert_eq!(result["supports"], 5);
    assert_eq!(result["connectors"], 1);
}
