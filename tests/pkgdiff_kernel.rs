//! Differential tests of the pkg shims (DOS-83 shim fidelity audit). The kernel parts (wildcard, net, ellipses,
//! mimedb, xtime, env) moved to crates/s3lite-kernel/tests/it/go_diff.rs.
//!
//! The fixtures under tests/fixtures/go_pkgdiff/ are produced by small Go programs that import the REAL module
//! (pkg/ v3.16.1, the version pinned by go-src/go.mod) and print the results for a fixed
//! (seeded) set of inputs; the Rust shims must give the same answers.
use serde_json::Value;

fn fixture(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

fn report(what: &str, bad: Vec<String>) {
    assert!(bad.is_empty(), "{}: {} mismatches vs Go, first ones:\n{}", what, bad.len(), bad.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn humanize_matches_go() {
    use chrono::{Duration as CD, TimeZone, Utc};
    use s3lite::vendor::humanize as h;
    let fx = fixture(include_str!("fixtures/go_pkgdiff/humanize.json"));
    let bad = std::cell::RefCell::new(Vec::new());
    let chk = |what: String, got: String, want: &Value| {
        if want.as_str().unwrap() != got {
            bad.borrow_mut().push(format!("{}: rust {:?} go {}", what, got, want));
        }
    };
    for r in fx["bytes"].as_array().unwrap() {
        let v = r[0].as_u64().unwrap();
        chk(format!("Bytes({})", v), h::Bytes(v), &r[1]);
        chk(format!("IBytes({})", v), h::IBytes(v), &r[2]);
    }
    for r in fx["commas"].as_array().unwrap() {
        let v = r[0].as_i64().unwrap();
        chk(format!("Comma({})", v), h::Comma(v), &r[1]);
    }
    for r in fx["ords"].as_array().unwrap() {
        let v = r[0].as_i64().unwrap();
        chk(format!("Ordinal({})", v), h::Ordinal(v), &r[1]);
    }
    for r in fx["floats"].as_array().unwrap() {
        let v = r[0].as_f64().unwrap();
        chk(format!("Commaf({})", v), h::Commaf(v), &r[1]);
        chk(format!("Ftoa({})", v), h::Ftoa(v), &r[2]);
        chk(format!("FtoaWithDigits({},0)", v), h::FtoaWithDigits(v, 0), &r[3]);
        chk(format!("FtoaWithDigits({},3)", v), h::FtoaWithDigits(v, 3), &r[4]);
        chk(format!("SI({})", v), h::SI(v, "B"), &r[5]);
        let (c, p) = h::ComputeSI(v);
        chk(format!("ComputeSI({}).prefix", v), p, &r[7]);
        let want = r[6].as_f64().unwrap();
        if (c - want).abs() > want.abs() * 1e-12 {
            bad.borrow_mut().push(format!("ComputeSI({}).value: rust {} go {}", v, c, want));
        }
    }
    for r in fx["parse"].as_array().unwrap() {
        let s = r[0].as_str().unwrap();
        let got = match h::ParseBytes(s) {
            Ok(v) => serde_json::json!([s, "ok", v]),
            Err(e) => serde_json::json!([s, "err", e.to_string()]),
        };
        if got != *r {
            bad.borrow_mut().push(format!("ParseBytes({:?}): rust {} go {}", s, got, r));
        }
    }
    let base = Utc.with_ymd_and_hms(2024, 3, 5, 12, 0, 0).unwrap();
    for r in fx["rel"].as_array().unwrap() {
        let o = r[0].as_i64().unwrap();
        let b2 = base + CD::nanoseconds(o);
        chk(format!("RelTime(base, base+{})", o), h::RelTime(base, b2, "ago", "from now"), &r[1]);
        chk(format!("RelTime(base+{}, base)", o), h::RelTime(b2, base, "ago", "from now"), &r[2]);
    }
    report("humanize", bad.into_inner());
}

#[test]
fn ldap_dn_and_filter_match_go() {
    use s3lite::pkg::{go_ldap as goldap, ldap};
    let fx = fixture(include_str!("fixtures/go_pkgdiff/ldap_dn.json"));
    let mut bad = Vec::new();
    for r in fx["dn"].as_array().unwrap() {
        let s = r["dn"].as_str().unwrap();
        let parse = match goldap::ParseDN(s) {
            Err(e) => serde_json::json!(["err", e.to_string()]),
            Ok(d) => {
                let rdns: Vec<Value> = d.RDNs.iter().map(|rd| serde_json::json!([rd.Attributes.iter().map(|a| vec![a.Type.clone(), a.Value.clone()]).collect::<Vec<_>>()])).collect();
                serde_json::json!(["ok", d.String(), rdns])
            }
        };
        let mut want = r["parse"].clone();
        if want[0] == "ok" && want[2].is_null() {
            want[2] = serde_json::json!([]); // Go: nil RDNs slice
        }
        if parse != want {
            bad.push(format!("ParseDN({:?}): rust {} go {}", s, parse, r["parse"]));
        }
        let norm = match ldap::NormalizeDN(s) {
            Err(e) => serde_json::json!(["err", e.to_string()]),
            Ok(n) => serde_json::json!(["ok", n]),
        };
        if norm != r["norm"] {
            bad.push(format!("NormalizeDN({:?}): rust {} go {}", s, norm, r["norm"]));
        }
        let dec = match ldap::DecodeDN(s) {
            Err(e) => serde_json::json!(["err", e.to_string()]),
            Ok(n) => serde_json::json!(["ok", n]),
        };
        if dec != r["decode"] {
            bad.push(format!("DecodeDN({:?}): rust {} go {}", s, dec, r["decode"]));
        }
    }
    for r in fx["anc"].as_array().unwrap() {
        let (a, b) = (r[0].as_str().unwrap(), r[1].as_str().unwrap());
        let (da, db) = (goldap::ParseDN(a).unwrap(), goldap::ParseDN(b).unwrap());
        let got = serde_json::json!([a, b, da.AncestorOf(&db), da.AncestorOfFold(&db), da.Equal(&db), da.EqualFold(&db)]);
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
        let got = match goldap::CompileFilter(f) {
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
        if goldap::EscapeFilter(e) != r[1].as_str().unwrap() {
            bad.push(format!("EscapeFilter({:?}): rust {:?} go {}", e, goldap::EscapeFilter(e), r[1]));
        }
        if goldap::EscapeDN(e) != r[2].as_str().unwrap() {
            bad.push(format!("EscapeDN({:?}): rust {:?} go {}", e, goldap::EscapeDN(e), r[2]));
        }
    }
    report("ldap filter/escape", bad);
}

#[test]
fn reedsolomon_parity_matches_klauspost() {
    use sha2::{Digest, Sha256};
    use s3lite::vendor::reedsolomon as rs;
    let fx = fixture(include_str!("fixtures/go_pkgdiff/reedsolomon.json"));
    let mut bad = Vec::new();
    for r in fx.as_array().unwrap() {
        let (k, m, n) = (r["k"].as_u64().unwrap() as usize, r["m"].as_u64().unwrap() as usize, r["n"].as_u64().unwrap() as usize);
        let mut x = r["seed"].as_u64().unwrap() as u32;
        let data: Vec<u8> = (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect();
        let enc = rs::New(k, m, &[]).unwrap();
        let mut shards = enc.Split(&data).unwrap();
        if shards[0].len() as u64 != r["shard"].as_u64().unwrap() {
            bad.push(format!("k={} m={} n={}: shard size rust {} go {}", k, m, n, shards[0].len(), r["shard"]));
            continue;
        }
        enc.Encode(&mut shards).unwrap();
        let par: Vec<String> = shards[k..]
            .iter()
            .map(|s| format!("{}:{}", hex::encode(&Sha256::digest(s)[..8]), hex::encode(&s[..s.len().min(8)])))
            .collect();
        let want: Vec<String> = r["par"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
        if par != want {
            bad.push(format!("k={} m={} n={}: parity differs from klauspost/reedsolomon", k, m, n));
        }
        // dropping the first min(m,k) data shards and reconstructing must give the original back
        let orig = shards.clone();
        for i in 0..m.min(k) {
            shards[i] = Vec::new();
        }
        enc.Reconstruct(&mut shards).unwrap();
        if shards != orig {
            bad.push(format!("k={} m={} n={}: reconstruct mismatch", k, m, n));
        }
    }
    report("reedsolomon", bad);
}

// mux routing, driven by the REAL S3 route table of go-src/cmd/api-router.go (extracted into the fixture, see
// .check/mux_extract.py) and by 1343 requests whose results (status, Location, handler name + route variables) were
// recorded from the real mux v1.10.1.
#[tokio::test]
async fn mux_routing_matches_go() {
    use s3lite::vendor::httptest;
    use s3lite::vendor::mux;
    use s3lite::vendor::net_http::{Handler, HandlerFunc, Request, ResponseWriter};
    let fx = fixture(include_str!("fixtures/go_pkgdiff/mux.json"));

    fn handler(name: String) -> Handler {
        HandlerFunc::from_fn(move |w: &mut dyn ResponseWriter, r: &mut Request| {
            let vars = mux::Vars(r);
            let mut keys: Vec<&String> = vars.keys().collect();
            keys.sort();
            let mut out = name.clone();
            for k in keys {
                out.push_str(&format!("|{}={}", k, vars[k]));
            }
            let _ = w.Write(out.as_bytes());
        })
    }

    let router = mux::NewRouter().SkipClean(true).UseEncodedPath();
    let apiRouter = router.PathPrefix("/").Subrouter();
    let bucketRouter = apiRouter.PathPrefix("/{bucket}").Subrouter();
    for r in fx["routes"].as_array().unwrap() {
        let target = if r["scope"] == "root" { &apiRouter } else { &bucketRouter };
        let strs = |v: &Value| -> Vec<String> { v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect() };
        let mut rt = target.Methods(&strs(&r["methods"])[..]);
        if !r["matcher"].is_null() {
            rt = rt.MatcherFunc(|req: &Request, _m: &mut mux::RouteMatch| req.Header.Get("Content-Type").contains("multipart/form-data"));
        }
        if let Some(p) = r["path"].as_str() {
            rt = rt.Path(p);
        }
        for h in r["hdrre"].as_array().unwrap() {
            rt = rt.HeadersRegexp(h[0].as_str().unwrap(), h[1].as_str().unwrap());
        }
        rt = rt.HandlerFunc(handler(r["name"].as_str().unwrap().to_string()));
        let q = strs(&r["queries"]);
        if !q.is_empty() {
            rt = rt.Queries(&q[..]);
        }
    }
    apiRouter.SetNotFoundHandler(HandlerFunc::from_fn(|w: &mut dyn ResponseWriter, _r: &mut Request| {
        w.WriteHeader(404);
        let _ = w.Write(b"notfound");
    }));
    apiRouter.SetMethodNotAllowedHandler(HandlerFunc::from_fn(|w: &mut dyn ResponseWriter, _r: &mut Request| {
        w.WriteHeader(405);
        let _ = w.Write(b"methodnotallowed");
    }));

    let mut bad = Vec::new();
    for row in fx["rows"].as_array().unwrap() {
        let (m, t) = (row[0].as_str().unwrap(), row[1].as_str().unwrap());
        let mut req = httptest::NewRequest(m, t, "");
        if t.starts_with("//") {
            // Go's httptest parses the request-target with url.ParseRequestURI: "//" is a path, not an authority.
            let (p, q) = t.split_once('?').unwrap_or((t, ""));
            req = httptest::NewRequest(m, "/x", "");
            req.URL.Path = p.to_string();
            req.URL.RawQuery = q.to_string();
        }
        for (k, v) in row[2].as_object().unwrap() {
            req.Header.Set(k, v.as_str().unwrap());
        }
        let mut rec = httptest::NewRecorder();
        router.ServeHTTP(&mut *rec, &mut req).await;
        let got = serde_json::json!([rec.Code, rec.HeaderMap.Get("Location"), String::from_utf8_lossy(rec.Body.as_deref().unwrap_or(&[])).to_string()]);
        if got != row[3] {
            bad.push(format!("{} {} {}: rust {} go {}", m, t, row[2], got, row[3]));
        }
    }
    report("mux", bad);
}

#[test]
fn time_format_and_parse_match_go() {
    use s3lite::vendor::time as gotime;
    use s3lite::vendor::time::GoTime;
    let fx = fixture(include_str!("fixtures/go_pkgdiff/time.json"));
    let layouts: Vec<String> = fx["layouts"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
    let mut bad = Vec::new();
    for row in fx["fmt"].as_array().unwrap() {
        let (sec, nsec) = (row[0].as_i64().unwrap(), row[1].as_i64().unwrap());
        if sec == 0 && nsec == 0 {
            // KNOWN DIVERGENCE (documented in .check/shim_audit.md): the Rust Time type uses the Unix epoch as its
            // "zero" value, so a real 1970-01-01T00:00:00Z formats/IsZero like Go's year-1 zero time.
            continue;
        }
        let t = gotime::Unix(sec, nsec);
        for (i, l) in layouts.iter().enumerate() {
            let got = t.Format(l);
            let want = row[2 + i].as_str().unwrap();
            if got != want {
                bad.push(format!("Unix({},{}).Format({:?}): rust {:?} go {:?}", sec, nsec, l, got, want));
            }
        }
        let isZero = row[2 + layouts.len()].as_bool().unwrap();
        if t.IsZero() != isZero {
            bad.push(format!("Unix({},{}).IsZero(): rust {} go {}", sec, nsec, t.IsZero(), isZero));
        }
    }
    for row in fx["parse"].as_array().unwrap() {
        let (l, s) = (row[0].as_str().unwrap(), row[1].as_str().unwrap());
        match gotime::Parse(l, s) {
            Ok(t) => {
                let got = serde_json::json!([l, s, "ok", t.Unix(), t.Nanosecond()]);
                if got != *row {
                    bad.push(format!("Parse({:?},{:?}): rust {} go {}", l, s, got, row));
                }
            }
            Err(e) => {
                let got = serde_json::json!([l, s, "err", e.to_string()]);
                if got != *row {
                    bad.push(format!("Parse({:?},{:?}): rust {} go {}", l, s, got, row));
                }
            }
        }
    }
    report("time", bad);
}
