//! Differential tests of the kernel shims (DOS-83 shim fidelity audit).
#![allow(clippy::too_many_lines, clippy::cognitive_complexity)] // moved as is (original names)
//!
//! The fixtures under tests/fixtures/go_pkgdiff/ are produced by small Go programs that import the REAL module
//! (pkg/ v3.16.1, the version pinned by go-src/go.mod) and print the results for a fixed
//! (seeded) set of inputs; the Rust shims must give the same answers.
use s3lite_kernel::domain::kernel::{ellipses, net, wildcard};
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
fn wildcard_matches_go() {
    // [pattern, text, Match, MatchSimple, MatchAsPatternPrefix, Has]
    let rows = fixture(include_str!("../fixtures/go_pkgdiff/wildcard.json"));
    let mut bad = Vec::new();
    for r in rows.as_array().unwrap() {
        let (p, t) = (r[0].as_str().unwrap(), r[1].as_str().unwrap());
        let want = (r[2].as_bool().unwrap(), r[3].as_bool().unwrap(), r[4].as_bool().unwrap(), r[5].as_bool().unwrap());
        let got = (wildcard::match_(p, t), wildcard::match_simple(p, t), wildcard::match_as_pattern_prefix(p, t), wildcard::has(p));
        if got != want {
            bad.push(format!("pattern {:?} text {:?}: rust {:?} go {:?}", p, t, got, want));
        }
    }
    report("wildcard", bad);
}

#[test]
fn wildcard_go_table_cases() {
    // From match_test.go of pkg (a selection that exercises '?' and the trailing '*?' forms).
    let t = |p: &str, s: &str, want: bool| assert_eq!(wildcard::match_(p, s), want, "Match({:?},{:?})", p, s);
    t("a?", "a", false);
    t("my-bucket/mnop*?", "my-bucket/mnop", false);
    t("my-bucket/mnop*?and", "my-bucket/mnopqand", true);
    t("my-bucket/mnop*?and?", "my-bucket/mnopqanda", true);
    t("my-bucket/abc????", "my-bucket/abcde", false);
    t("my-bucket/In*/Ka*/Ban", "my-bucket/India/State1/State2/Karnataka/Area1/Area2/Area3/Ban", true);
    // MatchSimple supports '?' too and accepts the rest of the pattern once the name is exhausted.
    assert!(wildcard::match_simple("a?", "a"));
    assert!(wildcard::match_simple("a?b", "a"));
    // '?' consumes one byte, not one character.
    assert!(!wildcard::match_("?", "é"));
    assert!(wildcard::match_("??", "é"));
}

fn host_row(h: &Result<net::Host, anyhow::Error>) -> Value {
    match h {
        Err(e) => serde_json::json!(["err", e.to_string()]),
        Ok(h) => serde_json::json!(["ok", h.name, h.port.0, h.is_port_set, h.string()]),
    }
}

fn url_row(u: &Result<net::URL, anyhow::Error>) -> Value {
    match u {
        Err(e) => serde_json::json!(["err", e.to_string()]),
        Ok(u) => serde_json::json!(["ok", u.scheme, u.host, u.path, u.raw_path, u.raw_query, u.opaque, u.hostname(), u.port(), u.string()]),
    }
}

#[test]
fn net_parse_host_and_url_match_go() {
    let rows = fixture(include_str!("../fixtures/go_pkgdiff/net.json"));
    let (mut bad_host, mut bad_url, mut bad_http) = (Vec::new(), Vec::new(), Vec::new());
    for r in rows.as_array().unwrap() {
        let s = r["in"].as_str().unwrap();
        let got = host_row(&net::parse_host(s));
        if got != r["host"] {
            bad_host.push(format!("ParseHost({:?}): rust {} go {}", s, got, r["host"]));
        }
        if r["url"][0] != "panic" {
            let got = url_row(&net::parse_url(s));
            if got != r["url"] {
                bad_url.push(format!("ParseURL({:?}): rust {} go {}", s, got, r["url"]));
            }
        }
        if r["http"][0] != "panic" {
            let got = match net::parse_httpurl(s) {
                Err(e) => serde_json::json!(["err", e.to_string()]),
                Ok(u) => serde_json::json!(["ok", u.string()]),
            };
            if got != r["http"] {
                bad_http.push(format!("ParseHTTPURL({:?}): rust {} go {}", s, got, r["http"]));
            }
        }
    }
    report("net.ParseHost", bad_host);
    report("net.ParseURL", bad_url);
    report("net.ParseHTTPURL", bad_http);
}

fn patterns_row(p: Result<ellipses::ArgPattern, anyhow::Error>) -> Value {
    match p {
        Err(e) => serde_json::json!(["err", e.to_string()]),
        Ok(p) => {
            let ps: Vec<Value> = p.iter().map(|x| serde_json::json!([x.prefix, x.suffix, x.seq])).collect();
            let exp: Vec<Vec<String>> = p.expand().into_iter().take(40).collect();
            serde_json::json!(["ok", ps, exp])
        }
    }
}

#[test]
fn ellipses_match_go() {
    let rows = fixture(include_str!("../fixtures/go_pkgdiff/ellipses.json"));
    let mut bad = Vec::new();
    for r in rows.as_array().unwrap() {
        let s = r["in"].as_str().unwrap();
        if ellipses::has_ellipses(&[s]) != r["hasE"].as_bool().unwrap() {
            bad.push(format!("HasEllipses({:?})", s));
        }
        if ellipses::has_list(s) != r["hasL"].as_bool().unwrap() {
            bad.push(format!("HasList({:?})", s));
        }
        let e = patterns_row(ellipses::find_ellipses_patterns(s));
        if e != r["e"] {
            bad.push(format!("FindEllipsesPatterns({:?}): rust {} go {}", s, e, r["e"]));
        }
        let l = patterns_row(ellipses::find_list_patterns(s));
        if l != r["l"] {
            bad.push(format!("FindListPatterns({:?}): rust {} go {}", s, l, r["l"]));
        }
    }
    report("ellipses", bad);
}

#[test]
fn mimedb_table_is_the_real_one() {
    use s3lite_kernel::domain::kernel::mimedb;
    // Values read from pkg v3.16.1 mimedb/db.go.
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
        assert_eq!(mimedb::type_by_extension(&format!(".{}", ext)), ct, "{}", ext);
        assert_eq!(mimedb::type_by_extension(&ext.to_uppercase()), ct, "{}", ext);
    }
    assert_eq!(mimedb::type_by_extension(".abc"), "application/octet-stream");
    assert_eq!(mimedb::type_by_extension(""), "application/octet-stream");
    // only one leading dot is stripped
    assert_eq!(mimedb::type_by_extension("..txt"), "application/octet-stream");
}

#[test]
fn durations_match_go() {
    use s3lite_kernel::domain::kernel::xtime;
    let fx = fixture(include_str!("../fixtures/go_pkgdiff/duration.json"));
    let mut bad = Vec::new();
    for r in fx["parse"].as_array().unwrap() {
        let s = r["in"].as_str().unwrap();
        // std::time::Duration is unsigned: negative Go results are errors in Rust.
        let norm = |res: Result<std::time::Duration, anyhow::Error>, want: &Value| -> Option<String> {
            let want_neg = want[0] == "ok" && want[1].as_i64().unwrap() < 0;
            match res {
                Ok(d) => {
                    let got = serde_json::json!(["ok", d.as_nanos() as i64]);
                    (got != *want).then(|| format!("rust {} go {}", got, want))
                }
                Err(e) if want_neg => (!e.to_string().contains("negative")).then(|| format!("rust err {} go {}", e, want)),
                Err(e) => {
                    let got = serde_json::json!(["err", e.to_string()]);
                    (got != *want).then(|| format!("rust {} go {}", got, want))
                }
            }
        };
        if let Some(m) = norm(s3lite_time::parse_duration(s), &r["std"]) {
            bad.push(format!("time.ParseDuration({:?}): {}", s, m));
        }
        if let Some(m) = norm(xtime::parse_duration(s).map(|d| d.std_duration()), &r["xt"]) {
            bad.push(format!("xtime.ParseDuration({:?}): {}", s, m));
        }
    }
    for r in fx["string"].as_array().unwrap() {
        let n = r[0].as_i64().unwrap() as u64;
        let d = std::time::Duration::from_nanos(n);
        let got = s3lite_time::duration_string(d);
        if got != r[1].as_str().unwrap() {
            bad.push(format!("Duration({}).String(): rust {} go {}", n, got, r[1]));
        }
        let j = String::from_utf8(xtime::Duration(d).marshal_json().unwrap()).unwrap();
        if j != r[2].as_str().unwrap() {
            bad.push(format!("xtime.Duration({}).MarshalJSON(): rust {} go {}", n, j, r[2]));
        }
    }
    report("durations", bad);
}

#[test]
fn env_semantics_match_s3lite_pkg_env() {
    use s3lite_kernel::pkg::env;
    let _g = env::lock_set_env(); // the on/off switch and the process environment are shared with the other env tests
    env::set_env_on();
    use std::io::{Read, Write};
    // empty = unset; Get trims. Deliberate deviation from the Go package: a name of the S3LITE_ family is also looked up under
    // its legacy spellings (tests/it/envname.rs); every other name is looked up verbatim.
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("PKGDIFF_ENV_A", "") };
    assert!(!env::is_set("PKGDIFF_ENV_A"));
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("PKGDIFF_ENV_A", "  v 1 \t") };
    assert!(env::is_set("PKGDIFF_ENV_A"));
    assert_eq!(env::get_value("PKGDIFF_ENV_A", "d"), "v 1");
    assert_eq!(env::get_value("PKGDIFF_ENV_UNSET", "  d  "), "d");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("PKGDIFF_ENV_B", "x") };
    assert_eq!(env::get_value("PKGDIFF_ENV_B_OTHER", ""), "", "no prefix games for names outside the family");
    // ints and durations
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("PKGDIFF_ENV_I", " 42 ") };
    assert_eq!(env::get_int("PKGDIFF_ENV_I", 7).unwrap(), 42);
    assert_eq!(env::get_int("PKGDIFF_ENV_UNSET", 7).unwrap(), 7);
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("PKGDIFF_ENV_I", "x") };
    assert_eq!(env::get_int("PKGDIFF_ENV_I", 7).unwrap_err().to_string(), "strconv.Atoi: parsing \"x\": invalid syntax");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("PKGDIFF_ENV_D", "1h30m") };
    assert_eq!(env::get_duration("PKGDIFF_ENV_D", std::time::Duration::from_secs(1)).unwrap(), std::time::Duration::from_secs(5400));
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("PKGDIFF_ENV_D", "1d") };
    assert_eq!(env::get_duration("PKGDIFF_ENV_D", std::time::Duration::from_secs(1)).unwrap_err().to_string(), "time: unknown unit \"d\" in duration \"1d\"");
    assert_eq!(env::get_duration("PKGDIFF_ENV_UNSET", std::time::Duration::from_secs(3)).unwrap(), std::time::Duration::from_secs(3));
    // List: names with the prefix (value must contain '=' split, empty values are listed too)
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("PKGDIFF_ENV_LIST_1", "") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("PKGDIFF_ENV_LIST_2", "v") };
    let mut l = env::list_all("PKGDIFF_ENV_LIST_");
    l.sort();
    assert_eq!(l, vec!["PKGDIFF_ENV_LIST_1".to_string(), "PKGDIFF_ENV_LIST_2".to_string()]);

    // env://user:pass@host/path is fetched from the web (JWT HS512 signed with the password), cached in _KEY.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut buffer = vec![0u8; 8192];
        let n = s.read(&mut buffer).unwrap();
        let request = String::from_utf8_lossy(&buffer[..n]).to_string();
        let body = "http://127.0.0.{1..4}:9000/data{1...4}";
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
        request
    });
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("PKGDIFF_ENV_WEB", format!("env://s3.lite:srv123@127.0.0.1:{}/webhook/v1/getenv/default/s3.lite", port)) };
    let (v, user, pwd) = env::lookup_env("PKGDIFF_ENV_WEB").unwrap();
    assert_eq!((v.as_str(), user.as_str(), pwd.as_str()), ("http://127.0.0.{1..4}:9000/data{1...4}", "s3.lite", "srv123"));
    let request = server.join().unwrap();
    assert!(request.starts_with("GET /webhook/v1/getenv/default/s3.lite?key=PKGDIFF_ENV_WEB HTTP/1.1"), "{}", request);
    let token = request.lines().find_map(|l| l.strip_prefix("authorization: Bearer ").or_else(|| l.strip_prefix("Authorization: Bearer "))).expect("bearer token").trim().to_string();
    let parts: Vec<&str> = token.split('.').collect();
    use base64::Engine;
    let dec = |s: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s).unwrap();
    let hdr: Value = serde_json::from_slice(&dec(parts[0])).unwrap();
    let claims: Value = serde_json::from_slice(&dec(parts[1])).unwrap();
    assert_eq!(hdr["alg"], "HS512");
    assert_eq!(claims["iss"], "s3.lite");
    assert_eq!(claims["sub"], "PKGDIFF_ENV_WEB");
    // the value is cached in _KEY for when the server is down
    assert_eq!(std::env::var("_PKGDIFF_ENV_WEB").unwrap(), "http://127.0.0.{1..4}:9000/data{1...4}");
    let (v, user, pwd) = env::lookup_env("PKGDIFF_ENV_WEB").unwrap(); // server is gone now
    assert_eq!((v.as_str(), user.as_str(), pwd.as_str()), ("http://127.0.0.{1..4}:9000/data{1...4}", "", ""));
    // no cache and no server: error
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("PKGDIFF_ENV_WEB2", format!("env://s3.lite:srv123@127.0.0.1:{}/x", port)) };
    assert!(env::lookup_env("PKGDIFF_ENV_WEB2").is_err());
}
