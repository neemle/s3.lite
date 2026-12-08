//! Differential tests of the LDAP shims against the real ldap/pkg-ldap results (DOS-83 shim fidelity audit).
//!
//! The fixture tests/fixtures/reference_pkgdiff/ldap_dn.json is produced by a small reference program that
//! imports the REAL module and prints the results for a fixed (seeded) set of inputs; the Rust port must give the
//! same answers.
use s3lite_ldap::pkg::{ldapv3 as ldapv3, ldap};
use serde_json::Value;

fn fixture(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn report(what: &str, bad: Vec<String>) {
    assert!(bad.is_empty(), "{}: {} mismatches vs the reference, first ones:
{}", what, bad.len(), bad.iter().take(25).cloned().collect::<Vec<_>>().join("
"));
}

#[test]
fn ldap_dn_and_filter_match_the_reference() {
    let fx = fixture(include_str!("../fixtures/reference_pkgdiff/ldap_dn.json"));
    let mut bad = Vec::new();
    for case in fx["dn"].as_array().unwrap() {
        let dn_text = case["dn"].as_str().unwrap();
        let parse = match ldapv3::parse_dn(dn_text) {
            Err(error) => serde_json::json!(["err", error.to_string()]),
            Ok(parsed_dn) => {
                let rdns: Vec<Value> = parsed_dn.rd_ns.iter().map(|reader| serde_json::json!([reader.attributes.iter().map(|attribute| vec![attribute.type_.clone(), attribute.value.clone()]).collect::<Vec<_>>()])).collect();
                serde_json::json!(["ok", parsed_dn.string(), rdns])
            }
        };
        let mut want = case["parse"].clone();
        if want[0] == "ok" && want[2].is_null() {
            want[2] = serde_json::json!([]);
        }
        if parse != want {
            bad.push(format!("ParseDN({:?}): rust {} go {}", dn_text, parse, case["parse"]));
        }
        let norm = match ldap::normalize_dn(dn_text) {
            Err(error) => serde_json::json!(["err", error.to_string()]),
            Ok(n) => serde_json::json!(["ok", n]),
        };
        if norm != case["norm"] {
            bad.push(format!("NormalizeDN({:?}): rust {} go {}", dn_text, norm, case["norm"]));
        }
        let dec = match ldap::decode_dn(dn_text) {
            Err(error) => serde_json::json!(["err", error.to_string()]),
            Ok(n) => serde_json::json!(["ok", n]),
        };
        if dec != case["decode"] {
            bad.push(format!("DecodeDN({:?}): rust {} go {}", dn_text, dec, case["decode"]));
        }
    }
    for case in fx["anc"].as_array().unwrap() {
        let (attribute, second_dn) = (case[0].as_str().unwrap(), case[1].as_str().unwrap());
        let (da, db) = (ldapv3::parse_dn(attribute).unwrap(), ldapv3::parse_dn(second_dn).unwrap());
        let got = serde_json::json!([attribute, second_dn, da.ancestor_of(&db), da.ancestor_of_fold(&db), da.equal(&db), da.equal_fold(&db)]);
        if got != *case {
            bad.push(format!("AncestorOf({:?},{:?}): rust {} go {}", attribute, second_dn, got, case));
        }
    }
    report("ldap dn", bad);
    let mut bad = Vec::new();
    for case in fx["flt"].as_array().unwrap() {
        let f = case[0].as_str().unwrap();
        if f.contains('\u{fffd}') {
            continue; // the reference input was invalid UTF-8, not representable as a Rust &str
        }
        let got = match ldapv3::compile_filter(f) {
            Err(error) => serde_json::json!([f, "err", error.to_string()]),
            Ok(_) => serde_json::json!([f, "ok"]),
        };
        let want = if case[1] == "ok" { serde_json::json!([f, "ok"]) } else { case.clone() };
        if got != want {
            bad.push(format!("CompileFilter({:?}): rust {} go {}", f, got, case));
        }
    }
    for case in fx["esc"].as_array().unwrap() {
        let error = case[0].as_str().unwrap();
        if error.contains('\u{fffd}') {
            continue;
        }
        if ldapv3::escape_filter(error) != case[1].as_str().unwrap() {
            bad.push(format!("EscapeFilter({:?}): rust {:?} go {}", error, ldapv3::escape_filter(error), case[1]));
        }
        if ldapv3::escape_dn(error) != case[2].as_str().unwrap() {
            bad.push(format!("EscapeDN({:?}): rust {:?} go {}", error, ldapv3::escape_dn(error), case[2]));
        }
    }
    report("ldap filter/escape", bad);
}
