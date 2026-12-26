//! The engine through its commands: the sample house and the sweep of every command, framing, IFC and export.
// The whole program is tests: their helpers stop one as its own body does.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unreachable)]

mod clipboard_tests;
mod detail_tests;
mod export_tests;
mod face_host_tests;
mod framing_edit_tests;
mod framing_floor_hunt_tests;
mod framing_floor_output_tests;
mod framing_floor_tests;
mod framing_output_tests;
mod framing_roof_hunt2_tests;
mod framing_roof_hunt_tests;
mod framing_roof_output_tests;
mod framing_roof_tests;
mod framing_tests;
mod geo_site_tests;
mod geo_tests;
mod ifc_colour_tests;
mod ifc_exact_tests;
mod ifc_generic_tests;
mod ifc_geometry_tests;
mod ifc_member_tests;
mod quantities_tests;
mod read_only_tests;
mod rebar_detail_tests;
mod rehost_tests;
mod shared_parameter_tests;
mod steel_tests;
mod survey_tests;
mod sweep_payloads;
mod tests;
mod work_plane_tests;
