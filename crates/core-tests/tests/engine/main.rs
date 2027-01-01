//! The engine through its commands: the sample house and the sweep of every command, framing, IFC and export.
// The whole program is tests: their helpers stop one as its own body does.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unreachable)]

#[path = "../shared/drawn.rs"]
mod drawn;

mod arrange_tests;
mod bridge_tests;
mod central_folder_files_tests;
mod central_folder_local_tests;
mod central_replica_tests;
mod clipboard_tests;
mod crosscheck_tests;
mod detail_tests;
mod engine_stamp_tests;
mod export_formats_coordination_tests;
mod export_formats_document_tests;
mod export_formats_line_tests;
mod export_formats_mesh_tests;
mod export_formats_picture_tests;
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
mod groups_tests;
mod ids_journal_tests;
mod ifc_colour_tests;
mod ifc_exact_tests;
mod ifc_generic_tests;
mod ifc_geometry_tests;
mod ifc_member_tests;
mod ifc_tests;
mod import_tests;
mod inquiry_tests;
mod insert_makemut_tests;
mod insert_tests;
mod model_tests;
mod pdf_tests;
mod quantities_tests;
mod read_only_tests;
mod rebar_detail_tests;
mod rehost_tests;
mod selection_tests;
mod shared_parameter_tests;
mod shortcuts_tests;
mod steel_tests;
mod surround_tests;
mod survey_tests;
mod sweep_payloads;
mod tests;
mod transfer_tests;
mod work_plane_tests;
