//! The error codes of the vendor under the compatibility profile, in a process of its own: every code the sources derive from the
//! active vendor is, with the vendor name of the original server installed, the original one (recorded in
//! `tests/fixtures/vendor_compat.txt`), and the sources derive no code the fixture does not record.
#[path = "vendor_fixture/mod.rs"]
mod vendor_fixture;
use s3lite_kernel::domain::kernel::vendor_ident::error_code;
use s3lite_types::reloc::api_errors::ERROR_CODES;
use s3lite_types::reloc::usage::{ERR_TIER_BACKEND_IN_USE, ERR_TIER_BACKEND_NOT_EMPTY, ERR_TIER_INVALID_CONFIG, ERR_TIER_MISSING_CREDENTIALS, ERR_TIER_TYPE_UNSUPPORTED};
use std::collections::BTreeSet;
use std::path::Path;
use vendor_fixture::{all, expect, install_compat};

fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if path.is_dir() {
            if !matches!(name.as_str(), "tests" | "target" | "node_modules") && !name.ends_with("_tests") {
                sources(&path, out);
            }
        } else if name.ends_with(".rs") && !name.ends_with("_tests.rs") && name != "tests.rs" {
            out.push((name, std::fs::read_to_string(&path).unwrap()));
        }
    }
}

fn derived_in_sources() -> BTreeSet<String> {
    let mut texts = Vec::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("crates"), &mut texts);
    let mut rests = BTreeSet::new();
    for (name, text) in &texts {
        let markers: &[(&str, char)] = if name == "cmd_admin_handler_utils.rs" { &[("=> \"", ','), ("error_code(\"", ')')] } else { &[("error_code(\"", ')')] };
        for (marker, closing) in markers {
            for part in text.split(marker).skip(1) {
                if let Some((rest, tail)) = part.split_once('"') {
                    if tail.starts_with(*closing) && rest.chars().all(|c| c.is_ascii_alphanumeric()) && !rest.is_empty() {
                        rests.insert(rest.to_string());
                    }
                }
            }
        }
    }
    rests
}

#[test]
fn the_codes_derived_in_the_sources_are_the_recorded_originals() {
    install_compat();
    let recorded: BTreeSet<String> = all("code.").into_iter().map(|(rest, _)| rest.to_string()).collect();
    assert_eq!(derived_in_sources(), recorded, "the sources and the fixture list the same error codes");
    for (rest, original) in all("code.") {
        assert_eq!(error_code(rest), original, "{rest}");
    }
}

#[test]
fn the_error_tables_hold_the_recorded_originals_only() {
    install_compat();
    let prefix = expect("error_prefix");
    let recorded: BTreeSet<&str> = all("code.").into_iter().map(|(_, original)| original).collect();
    let mut seen = 0;
    for error in ERROR_CODES.0.values() {
        if error.code.starts_with(prefix) {
            assert!(recorded.contains(error.code.as_str()), "{}", error.code);
            seen += 1;
        }
    }
    assert!(seen > 0, "the table holds codes of the vendor");
    for error in [&*ERR_TIER_BACKEND_IN_USE, &*ERR_TIER_BACKEND_NOT_EMPTY, &*ERR_TIER_INVALID_CONFIG, &*ERR_TIER_MISSING_CREDENTIALS, &*ERR_TIER_TYPE_UNSUPPORTED] {
        assert!(recorded.contains(error.code.as_str()), "{}", error.code);
    }
}
