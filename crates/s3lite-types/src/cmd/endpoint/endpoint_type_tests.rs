//! The private helpers of the endpoint parser.

use crate::cmd::endpoint::endpoint_endpoints::parse_path_style_endpoint;
use super::*;

fn gone() -> std::io::Result<std::path::PathBuf> {
    Err(std::io::Error::other("working directory is gone"))
}

#[test]
fn a_relative_path_is_resolved_against_the_working_directory_and_cleaned() {
    let working_dir = || Ok(std::path::PathBuf::from("/srv/work"));
    assert_eq!(parse_path_style_endpoint("data//d1/../d2", working_dir()).unwrap().path, "/srv/work/data/d2");
    assert_eq!(parse_path_style_endpoint("/mnt/./d1/", working_dir()).unwrap().path, "/mnt/d1");
}

#[test]
fn only_a_relative_path_fails_without_a_working_directory() {
    assert_eq!(parse_path_style_endpoint("/mnt/d1", gone()).unwrap().path, "/mnt/d1");
    assert_eq!(parse_path_style_endpoint("data/d1", gone()).unwrap_err().to_string(), "absolute path failed working directory is gone");
}
