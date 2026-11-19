//! Integration tests of s3lite-s3select: public contract only (`s3lite_s3select::*`).
mod contract;
mod csv_options;
mod e2e_go;
mod from_paths;
mod go_time_native;
mod json_syntax;
mod json_values;
mod large_input;
mod panics;
mod pipelines;
mod request_diff;
mod restore_request;
mod sql_coverage;
mod sql_features;
mod sql_features_more;
mod support;
mod xml_requests;
