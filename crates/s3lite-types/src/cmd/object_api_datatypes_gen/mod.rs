//! msgp codecs of the types of go-src/cmd/object-api-datatypes_gen.go (generated files of this folder: scripts/msgp_gen.py, model scripts/msgp_model.json).
mod backend_type_gen;
mod list_multiparts_info_gen;
mod list_objects_v2_info_gen;
mod new_multipart_upload_result_gen;
mod object_info_gen;
mod part_info_gen;
mod replicate_object_info_gen;
mod transitioned_object_gen;
pub use backend_type_gen::backend_type_marshal_msg;
pub use backend_type_gen::backend_type_unmarshal_msg;
