//! Differential tests of the LDAP shims against the real go-ldap/pkg-ldap results (DOS-83 shim fidelity audit).
//!
//! The fixture tests/fixtures/go_pkgdiff/ldap_dn.json is produced by a small Go program that imports the REAL
//! module and prints the results for a fixed (seeded) set of inputs; the Rust port must give the same answers.
use s3lite_ldap::pkg::{go_ldap as goldap, ldap};
use serde_json::Value;

fn fixture(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn report(what: &str, bad: Vec<String>) {
    assert!(bad.is_empty(), "{}: {} mismatches vs Go, first ones:
{}", what, bad.len(), bad.iter().take(25).cloned().collect::<Vec<_>>().join("
"));
}

#[test]
fn ldap_dn_and_filter_match_go() {
    let fx = fixture(include_str!("../fixtures/go_pkgdiff/ldap_dn.json"));
    let mut bad = Vec::new();
    for r in fx["dn"].as_array().unwrap() {
        let s = r["dn"].as_str().unwrap();
        let parse = match goldap::parse_dn(s) {
            Err(e) => serde_json::json!(["err", e.to_string()]),
            Ok(d) => {
                let rdns: Vec<Value> = d.rd_ns.iter().map(|reader| serde_json::json!([reader.attributes.iter().map(|a| vec![a.type_.clone(), a.value.clone()]).collect::<Vec<_>>()])).collect();
                serde_json::json!(["ok", d.string(), rdns])
            }
        };
        let mut want = r["parse"].clone();
        if want[0] == "ok" && want[2].is_null() {
            want[2] = serde_json::json!([]); // Go: nil RDNs slice
        }
        if parse != want {
            bad.push(format!("ParseDN({:?}): rust {} go {}", s, parse, r["parse"]));
        }
        let norm = match ldap::normalize_dn(s) {
            Err(e) => serde_json::json!(["err", e.to_string()]),
            Ok(n) => serde_json::json!(["ok", n]),
        };
        if norm != r["norm"] {
            bad.push(format!("NormalizeDN({:?}): rust {} go {}", s, norm, r["norm"]));
        }
        let dec = match ldap::decode_dn(s) {
            Err(e) => serde_json::json!(["err", e.to_string()]),
            Ok(n) => serde_json::json!(["ok", n]),
        };
        if dec != r["decode"] {
            bad.push(format!("DecodeDN({:?}): rust {} go {}", s, dec, r["decode"]));
        }
    }
    for r in fx["anc"].as_array().unwrap() {
        let (a, b) = (r[0].as_str().unwrap(), r[1].as_str().unwrap());
        let (da, db) = (goldap::parse_dn(a).unwrap(), goldap::parse_dn(b).unwrap());
        let got = serde_json::json!([a, b, da.ancestor_of(&db), da.ancestor_of_fold(&db), da.equal(&db), da.equal_fold(&db)]);
        if got != *r {
            bad.push(format!("AncestorOf({:?},{:?}): rust {} go {}", a, b, got, r));
        }
    }
    report("ldap dn", bad);
    let mut bad = Vec::new();
    for r in fx["flt"].as_array().unwrap() {
        let f = r[0].as_str().unwrap();
        if f.contains('\u{fffd}') {
            continue; // the Go input was invalid UTF-8, not representable as a Rust &str
        }
        let got = match goldap::compile_filter(f) {
            Err(e) => serde_json::json!([f, "err", e.to_string()]),
            Ok(_) => serde_json::json!([f, "ok"]),
        };
        let want = if r[1] == "ok" { serde_json::json!([f, "ok"]) } else { r.clone() };
        if got != want {
            bad.push(format!("CompileFilter({:?}): rust {} go {}", f, got, r));
        }
    }
    for r in fx["esc"].as_array().unwrap() {
        let e = r[0].as_str().unwrap();
        if e.contains('\u{fffd}') {
            continue;
        }
        if goldap::escape_filter(e) != r[1].as_str().unwrap() {
            bad.push(format!("EscapeFilter({:?}): rust {:?} go {}", e, goldap::escape_filter(e), r[1]));
        }
        if goldap::escape_dn(e) != r[2].as_str().unwrap() {
            bad.push(format!("EscapeDN({:?}): rust {:?} go {}", e, goldap::escape_dn(e), r[2]));
        }
    }
    report("ldap filter/escape", bad);
}
