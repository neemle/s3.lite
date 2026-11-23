//! msgp codecs of the types of go-src/cmd/storage-datatypes_gen.go (generated files of this folder: scripts/msgp_gen.py, model scripts/msgp_model.json).
mod base_options_gen;
mod delete_version_handler_params_gen;
mod disk_info_options_gen;
mod file_info_gen;
mod file_info_versions_gen;
mod read_all_handler_params_gen;
mod rename_file_handler_params_gen;
mod write_all_handler_params_gen;
pub use rename_file_handler_params_gen::vols_info_marshal_msg;
pub use rename_file_handler_params_gen::vols_info_unmarshal_msg;
