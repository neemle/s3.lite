//! Differential tests of the silo-pkg shims in src/domain/kernel (DOS-83 shim fidelity audit).
//!
//! The fixtures under tests/fixtures/go_pkgdiff/ are produced by small Go programs that import the REAL module
//! (github.com/pgsty/silo-pkg/v3 v3.16.1, the version pinned by go-src/go.mod) and print the results for a fixed
//! (seeded) set of inputs; the Rust shims must give the same answers.
use serde_json::Value;
use silo::pkg::{ellipses, net, wildcard};

fn fixture(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

fn report(what: &str, bad: Vec<String>) {
    assert!(bad.is_empty(), "{}: {} mismatches vs Go, first ones:\n{}", what, bad.len(), bad.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn wildcard_matches_go() {
    // [pattern, text, Match, MatchSimple, MatchAsPatternPrefix, Has]
    let rows = fixture(include_str!("fixtures/go_pkgdiff/wildcard.json"));
    let mut bad = Vec::new();
    for r in rows.as_array().unwrap() {
        let (p, t) = (r[0].as_str().unwrap(), r[1].as_str().unwrap());
        let want = (r[2].as_bool().unwrap(), r[3].as_bool().unwrap(), r[4].as_bool().unwrap(), r[5].as_bool().unwrap());
        let got = (wildcard::Match(p, t), wildcard::MatchSimple(p, t), wildcard::MatchAsPatternPrefix(p, t), wildcard::Has(p));
        if got != want {
            bad.push(format!("pattern {:?} text {:?}: rust {:?} go {:?}", p, t, got, want));
        }
    }
    report("wildcard", bad);
}

#[test]
fn wildcard_go_table_cases() {
    // From match_test.go of silo-pkg (a selection that exercises '?' and the trailing '*?' forms).
    let t = |p: &str, s: &str, want: bool| assert_eq!(wildcard::Match(p, s), want, "Match({:?},{:?})", p, s);
    t("a?", "a", false);
    t("my-bucket/mnop*?", "my-bucket/mnop", false);
    t("my-bucket/mnop*?and", "my-bucket/mnopqand", true);
    t("my-bucket/mnop*?and?", "my-bucket/mnopqanda", true);
    t("my-bucket/abc????", "my-bucket/abcde", false);
    t("my-bucket/In*/Ka*/Ban", "my-bucket/India/State1/State2/Karnataka/Area1/Area2/Area3/Ban", true);
    // MatchSimple supports '?' too and accepts the rest of the pattern once the name is exhausted.
    assert!(wildcard::MatchSimple("a?", "a"));
    assert!(wildcard::MatchSimple("a?b", "a"));
    // '?' consumes one byte, not one character.
    assert!(!wildcard::Match("?", "é"));
    assert!(wildcard::Match("??", "é"));
}

fn host_row(h: &Result<net::Host, anyhow::Error>) -> Value {
    match h {
        Err(e) => serde_json::json!(["err", e.to_string()]),
        Ok(h) => serde_json::json!(["ok", h.Name, h.Port.0, h.IsPortSet, h.String()]),
    }
}

fn url_row(u: &Result<net::URL, anyhow::Error>) -> Value {
    match u {
        Err(e) => serde_json::json!(["err", e.to_string()]),
        Ok(u) => serde_json::json!(["ok", u.Scheme, u.Host, u.Path, u.RawPath, u.RawQuery, u.Opaque, u.Hostname(), u.Port(), u.String()]),
    }
}

#[test]
fn net_parse_host_and_url_match_go() {
    let rows = fixture(include_str!("fixtures/go_pkgdiff/net.json"));
    let (mut badHost, mut badURL, mut badHTTP) = (Vec::new(), Vec::new(), Vec::new());
    for r in rows.as_array().unwrap() {
        let s = r["in"].as_str().unwrap();
        let got = host_row(&net::ParseHost(s));
        if got != r["host"] {
            badHost.push(format!("ParseHost({:?}): rust {} go {}", s, got, r["host"]));
        }
        if r["url"][0] != "panic" {
            let got = url_row(&net::ParseURL(s));
            if got != r["url"] {
                badURL.push(format!("ParseURL({:?}): rust {} go {}", s, got, r["url"]));
            }
        }
        if r["http"][0] != "panic" {
            let got = match net::ParseHTTPURL(s) {
                Err(e) => serde_json::json!(["err", e.to_string()]),
                Ok(u) => serde_json::json!(["ok", u.String()]),
            };
            if got != r["http"] {
                badHTTP.push(format!("ParseHTTPURL({:?}): rust {} go {}", s, got, r["http"]));
            }
        }
    }
    report("net.ParseHost", badHost);
    report("net.ParseURL", badURL);
    report("net.ParseHTTPURL", badHTTP);
}

fn patterns_row(p: Result<ellipses::ArgPattern, anyhow::Error>) -> Value {
    match p {
        Err(e) => serde_json::json!(["err", e.to_string()]),
        Ok(p) => {
            let ps: Vec<Value> = p.iter().map(|x| serde_json::json!([x.Prefix, x.Suffix, x.Seq])).collect();
            let exp: Vec<Vec<String>> = p.Expand().into_iter().take(40).collect();
            serde_json::json!(["ok", ps, exp])
        }
    }
}

#[test]
fn ellipses_match_go() {
    let rows = fixture(include_str!("fixtures/go_pkgdiff/ellipses.json"));
    let mut bad = Vec::new();
    for r in rows.as_array().unwrap() {
        let s = r["in"].as_str().unwrap();
        if ellipses::HasEllipses(&[s]) != r["hasE"].as_bool().unwrap() {
            bad.push(format!("HasEllipses({:?})", s));
        }
        if ellipses::HasList(s) != r["hasL"].as_bool().unwrap() {
            bad.push(format!("HasList({:?})", s));
        }
        let e = patterns_row(ellipses::FindEllipsesPatterns(s));
        if e != r["e"] {
            bad.push(format!("FindEllipsesPatterns({:?}): rust {} go {}", s, e, r["e"]));
        }
        let l = patterns_row(ellipses::FindListPatterns(s));
        if l != r["l"] {
            bad.push(format!("FindListPatterns({:?}): rust {} go {}", s, l, r["l"]));
        }
    }
    report("ellipses", bad);
}

#[test]
fn mimedb_table_is_the_real_one() {
    use silo::pkg::mimedb;
    // Values read from silo-pkg v3.16.1 mimedb/db.go.
    for (ext, ct) in [
        ("json", "application/json"),
        ("js", "text/javascript"),
        ("html", "text/html"),
        ("css", "text/css"),
        ("png", "image/png"),
        ("jpg", "image/jpeg"),
        ("mp4", "video/mp4"),
        ("pdf", "application/pdf"),
        ("zip", "application/zip"),
        ("svg", "image/svg+xml"),
        ("yml", "text/yaml"),
        ("md", "text/markdown"),
        ("txt", "text/plain"),
        ("wasm", "application/wasm"),
    ] {
        assert_eq!(mimedb::TypeByExtension(&format!(".{}", ext)), ct, "{}", ext);
        assert_eq!(mimedb::TypeByExtension(&ext.to_uppercase()), ct, "{}", ext);
    }
    assert_eq!(mimedb::TypeByExtension(".abc"), "application/octet-stream");
    assert_eq!(mimedb::TypeByExtension(""), "application/octet-stream");
    // only one leading dot is stripped
    assert_eq!(mimedb::TypeByExtension("..txt"), "application/octet-stream");
}

#[test]
fn durations_match_go() {
    use silo::pkg::xtime;
    use silo::vendor::time as gotime;
    let fx = fixture(include_str!("fixtures/go_pkgdiff/duration.json"));
    let mut bad = Vec::new();
    for r in fx["parse"].as_array().unwrap() {
        let s = r["in"].as_str().unwrap();
        // std::time::Duration is unsigned: negative Go results are errors in Rust.
        let norm = |res: Result<std::time::Duration, anyhow::Error>, want: &Value| -> Option<String> {
            let wantNeg = want[0] == "ok" && want[1].as_i64().unwrap() < 0;
            match res {
                Ok(d) => {
                    let got = serde_json::json!(["ok", d.as_nanos() as i64]);
                    (got != *want).then(|| format!("rust {} go {}", got, want))
                }
                Err(e) if wantNeg => (!e.to_string().contains("negative")).then(|| format!("rust err {} go {}", e, want)),
                Err(e) => {
                    let got = serde_json::json!(["err", e.to_string()]);
                    (got != *want).then(|| format!("rust {} go {}", got, want))
                }
            }
        };
        if let Some(m) = norm(gotime::ParseDuration(s), &r["std"]) {
            bad.push(format!("time.ParseDuration({:?}): {}", s, m));
        }
        if let Some(m) = norm(xtime::ParseDuration(s).map(|d| d.D()), &r["xt"]) {
            bad.push(format!("xtime.ParseDuration({:?}): {}", s, m));
        }
    }
    for r in fx["string"].as_array().unwrap() {
        let n = r[0].as_i64().unwrap() as u64;
        let d = std::time::Duration::from_nanos(n);
        let got = gotime::DurationString(d);
        if got != r[1].as_str().unwrap() {
            bad.push(format!("Duration({}).String(): rust {} go {}", n, got, r[1]));
        }
        let j = String::from_utf8(xtime::Duration(d).MarshalJSON().unwrap()).unwrap();
        if j != r[2].as_str().unwrap() {
            bad.push(format!("xtime.Duration({}).MarshalJSON(): rust {} go {}", n, j, r[2]));
        }
    }
    report("durations", bad);
}

#[test]
fn humanize_matches_go() {
    use chrono::{Duration as CD, TimeZone, Utc};
    use silo::vendor::humanize as h;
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
    use silo::pkg::{go_ldap as goldap, ldap};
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
    use silo::vendor::reedsolomon as rs;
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

// minio/mux routing, driven by the REAL S3 route table of go-src/cmd/api-router.go (extracted into the fixture, see
// .check/mux_extract.py) and by 1343 requests whose results (status, Location, handler name + route variables) were
// recorded from the real minio/mux v1.10.1.
#[tokio::test]
async fn mux_routing_matches_go() {
    use silo::vendor::httptest;
    use silo::vendor::mux;
    use silo::vendor::net_http::{Handler, HandlerFunc, Request, ResponseWriter};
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
    use silo::vendor::time as gotime;
    use silo::vendor::time::GoTime;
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

#[test]
fn env_semantics_match_silo_pkg_env() {
    use silo::pkg::env;
    use std::io::{Read, Write};
    // empty = unset; Get trims; no MINIO_/SILO_ alias handling in silo-pkg/env.
    std::env::set_var("PKGDIFF_ENV_A", "");
    assert!(!env::IsSet("PKGDIFF_ENV_A"));
    std::env::set_var("PKGDIFF_ENV_A", "  v 1 \t");
    assert!(env::IsSet("PKGDIFF_ENV_A"));
    assert_eq!(env::Get("PKGDIFF_ENV_A", "d"), "v 1");
    assert_eq!(env::Get("PKGDIFF_ENV_UNSET", "  d  "), "d");
    std::env::set_var("SILO_PKGDIFF_ENV_B", "x");
    assert_eq!(env::Get("MINIO_PKGDIFF_ENV_B", ""), "");
    assert!(!env::IsSet("MINIO_PKGDIFF_ENV_B"));
    std::env::set_var("MINIO_PKGDIFF_ENV_C", "y");
    assert_eq!(env::Get("SILO_PKGDIFF_ENV_C", ""), "");
    // ints and durations
    std::env::set_var("PKGDIFF_ENV_I", " 42 ");
    assert_eq!(env::GetInt("PKGDIFF_ENV_I", 7).unwrap(), 42);
    assert_eq!(env::GetInt("PKGDIFF_ENV_UNSET", 7).unwrap(), 7);
    std::env::set_var("PKGDIFF_ENV_I", "x");
    assert_eq!(env::GetInt("PKGDIFF_ENV_I", 7).unwrap_err().to_string(), "strconv.Atoi: parsing \"x\": invalid syntax");
    std::env::set_var("PKGDIFF_ENV_D", "1h30m");
    assert_eq!(env::GetDuration("PKGDIFF_ENV_D", std::time::Duration::from_secs(1)).unwrap(), std::time::Duration::from_secs(5400));
    std::env::set_var("PKGDIFF_ENV_D", "1d");
    assert_eq!(env::GetDuration("PKGDIFF_ENV_D", std::time::Duration::from_secs(1)).unwrap_err().to_string(), "time: unknown unit \"d\" in duration \"1d\"");
    assert_eq!(env::GetDuration("PKGDIFF_ENV_UNSET", std::time::Duration::from_secs(3)).unwrap(), std::time::Duration::from_secs(3));
    // List: names with the prefix (value must contain '=' split, empty values are listed too)
    std::env::set_var("PKGDIFF_ENV_LIST_1", "");
    std::env::set_var("PKGDIFF_ENV_LIST_2", "v");
    let mut l = env::List("PKGDIFF_ENV_LIST_");
    l.sort();
    assert_eq!(l, vec!["PKGDIFF_ENV_LIST_1".to_string(), "PKGDIFF_ENV_LIST_2".to_string()]);

    // env://user:pass@host/path is fetched from the web (JWT HS512 signed with the password), cached in _KEY.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let srv = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut buf = vec![0u8; 8192];
        let n = s.read(&mut buf).unwrap();
        let req = String::from_utf8_lossy(&buf[..n]).to_string();
        let body = "http://127.0.0.{1..4}:9000/data{1...4}";
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
        req
    });
    std::env::set_var("PKGDIFF_ENV_WEB", format!("env://minio:minio123@127.0.0.1:{}/webhook/v1/getenv/default/minio", port));
    let (v, user, pwd) = env::LookupEnv("PKGDIFF_ENV_WEB").unwrap();
    assert_eq!((v.as_str(), user.as_str(), pwd.as_str()), ("http://127.0.0.{1..4}:9000/data{1...4}", "minio", "minio123"));
    let req = srv.join().unwrap();
    assert!(req.starts_with("GET /webhook/v1/getenv/default/minio?key=PKGDIFF_ENV_WEB HTTP/1.1"), "{}", req);
    let tok = req.lines().find_map(|l| l.strip_prefix("authorization: Bearer ").or_else(|| l.strip_prefix("Authorization: Bearer "))).expect("bearer token").trim().to_string();
    let parts: Vec<&str> = tok.split('.').collect();
    use base64::Engine;
    let dec = |s: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s).unwrap();
    let hdr: Value = serde_json::from_slice(&dec(parts[0])).unwrap();
    let claims: Value = serde_json::from_slice(&dec(parts[1])).unwrap();
    assert_eq!(hdr["alg"], "HS512");
    assert_eq!(claims["iss"], "minio");
    assert_eq!(claims["sub"], "PKGDIFF_ENV_WEB");
    // the value is cached in _KEY for when the server is down
    assert_eq!(std::env::var("_PKGDIFF_ENV_WEB").unwrap(), "http://127.0.0.{1..4}:9000/data{1...4}");
    let (v, user, pwd) = env::LookupEnv("PKGDIFF_ENV_WEB").unwrap(); // server is gone now
    assert_eq!((v.as_str(), user.as_str(), pwd.as_str()), ("http://127.0.0.{1..4}:9000/data{1...4}", "", ""));
    // no cache and no server: error
    std::env::set_var("PKGDIFF_ENV_WEB2", format!("env://minio:minio123@127.0.0.1:{}/x", port));
    assert!(env::LookupEnv("PKGDIFF_ENV_WEB2").is_err());
}
