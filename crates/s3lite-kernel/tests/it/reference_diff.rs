//! Differential tests of the kernel shims (DOS-83 shim fidelity audit).
#![allow(clippy::too_many_lines, clippy::cognitive_complexity)] // moved as is (original names)
//!
//! The fixtures under tests/fixtures/reference_pkgdiff/ are produced by small Go programs that import the REAL module
//! (pkg/ v3.16.1, the version pinned by go-src/go.mod) and print the results for a fixed
//! (seeded) set of inputs. The assertions use those answers and the recorded URL rendering differences.
use s3lite_kernel::domain::kernel::{ellipses, net, wildcard};
use serde_json::Value;
use std::collections::BTreeMap;

fn fixture(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn report(what: &str, bad: Vec<String>) {
    assert!(bad.is_empty(), "{}: {} mismatches vs Go, first ones:
{}", what, bad.len(), bad.iter().take(25).cloned().collect::<Vec<_>>().join("
"));
}

#[test]
fn wildcard_matches_the_reference() {
    // [pattern, text, Match, MatchSimple, MatchAsPatternPrefix, Has]
    let rows = fixture(include_str!("../fixtures/reference_pkgdiff/wildcard.json"));
    let mut bad = Vec::new();
    for row in rows.as_array().unwrap() {
        let (pattern, subject) = (row[0].as_str().unwrap(), row[1].as_str().unwrap());
        let want = (row[2].as_bool().unwrap(), row[3].as_bool().unwrap(), row[4].as_bool().unwrap(), row[5].as_bool().unwrap());
        let got = (wildcard::match_(pattern, subject), wildcard::match_simple(pattern, subject), wildcard::match_as_pattern_prefix(pattern, subject), wildcard::has(pattern));
        if got != want {
            bad.push(format!("pattern {:?} text {:?}: rust {:?} go {:?}", pattern, subject, got, want));
        }
    }
    report("wildcard", bad);
}

#[test]
fn wildcard_reference_table_cases() {
    // From match_test.go of pkg (a selection that exercises '?' and the trailing '*?' forms).
    let check_match = |pattern: &str, subject: &str, want: bool| assert_eq!(wildcard::match_(pattern, subject), want, "Match({:?},{:?})", pattern, subject);
    check_match("a?", "a", false);
    check_match("my-bucket/mnop*?", "my-bucket/mnop", false);
    check_match("my-bucket/mnop*?and", "my-bucket/mnopqand", true);
    check_match("my-bucket/mnop*?and?", "my-bucket/mnopqanda", true);
    check_match("my-bucket/abc????", "my-bucket/abcde", false);
    check_match("my-bucket/In*/Ka*/Ban", "my-bucket/India/State1/State2/Karnataka/Area1/Area2/Area3/Ban", true);
    // MatchSimple supports '?' too and accepts the rest of the pattern once the name is exhausted.
    assert!(wildcard::match_simple("a?", "a"));
    assert!(wildcard::match_simple("a?b", "a"));
    // '?' consumes one byte, not one character.
    assert!(!wildcard::match_("?", "é"));
    assert!(wildcard::match_("??", "é"));
}

fn host_row(parsed: &Result<net::Host, anyhow::Error>) -> Value {
    match parsed {
        Err(error) => serde_json::json!(["err", error.to_string()]),
        Ok(parsed) => serde_json::json!(["ok", parsed.name, parsed.port.0, parsed.is_port_set, parsed.string()]),
    }
}

fn url_row(parsed: &Result<net::URL, anyhow::Error>) -> Value {
    match parsed {
        Err(error) => serde_json::json!(["err", error.to_string()]),
        Ok(parsed) => serde_json::json!(["ok", parsed.scheme, parsed.host, parsed.path, parsed.raw_path, parsed.raw_query, parsed.opaque, parsed.hostname(), parsed.port(), parsed.string()]),
    }
}

#[derive(serde::Deserialize)]
struct UrlRenderingDifference {
    reference: String,
    rust: String,
    reason: String,
}

#[test]
fn net_parse_host_and_url_match_the_reference() {
    let rows = fixture(include_str!("../fixtures/reference_pkgdiff/net.json"));
    let mut differences: BTreeMap<String, UrlRenderingDifference> =
        serde_json::from_str(include_str!("../fixtures/net_url_divergences.json")).unwrap();
    let (mut bad_host, mut bad_url, mut bad_http) = (Vec::new(), Vec::new(), Vec::new());
    for row in rows.as_array().unwrap() {
        let input = row["in"].as_str().unwrap();
        let mut want_url = row["url"].clone();
        let mut want_http = row["http"].clone();
        if let Some(difference) = differences.remove(input) {
            let reference = Value::String(difference.reference);
            assert_eq!(want_url[9], reference, "Go ParseURL changed for {input}: {}", difference.reason);
            assert_eq!(want_http[1], reference, "Go ParseHTTPURL changed for {input}: {}", difference.reason);
            want_url[9] = Value::String(difference.rust.clone());
            want_http[1] = Value::String(difference.rust);
        }
        let got = host_row(&net::parse_host(input));
        if got != row["host"] {
            bad_host.push(format!("ParseHost({:?}): rust {} go {}", input, got, row["host"]));
        }
        if want_url[0] != "panic" {
            let got = url_row(&net::parse_url(input));
            if got != want_url {
                bad_url.push(format!("ParseURL({input:?}): rust {got} expected {want_url}"));
            }
        }
        if want_http[0] != "panic" {
            let got = match net::parse_httpurl(input) {
                Err(error) => serde_json::json!(["err", error.to_string()]),
                Ok(url) => serde_json::json!(["ok", url.string()]),
            };
            if got != want_http {
                bad_http.push(format!("ParseHTTPURL({input:?}): rust {got} expected {want_http}"));
            }
        }
    }
    assert!(differences.is_empty(), "Missing Go fixture inputs: {:?}", differences.keys().collect::<Vec<_>>());
    report("net.ParseHost", bad_host);
    report("net.ParseURL", bad_url);
    report("net.ParseHTTPURL", bad_http);
}

fn patterns_row(parsed: Result<ellipses::ArgPattern, anyhow::Error>) -> Value {
    match parsed {
        Err(error) => serde_json::json!(["err", error.to_string()]),
        Ok(parsed) => {
            let ps: Vec<Value> = parsed.iter().map(|x| serde_json::json!([x.prefix, x.suffix, x.seq])).collect();
            let exp: Vec<Vec<String>> = parsed.expand().into_iter().take(40).collect();
            serde_json::json!(["ok", ps, exp])
        }
    }
}

#[test]
fn ellipses_match_the_reference() {
    let rows = fixture(include_str!("../fixtures/reference_pkgdiff/ellipses.json"));
    let mut bad = Vec::new();
    for row in rows.as_array().unwrap() {
        let input = row["in"].as_str().unwrap();
        if ellipses::has_ellipses(&[input]) != row["hasE"].as_bool().unwrap() {
            bad.push(format!("HasEllipses({:?})", input));
        }
        if ellipses::has_list(input) != row["hasL"].as_bool().unwrap() {
            bad.push(format!("HasList({:?})", input));
        }
        let test_patterns_row = patterns_row(ellipses::find_ellipses_patterns(input));
        if test_patterns_row != row["e"] {
            bad.push(format!("FindEllipsesPatterns({:?}): rust {} go {}", input, test_patterns_row, row["e"]));
        }
        let patterns = patterns_row(ellipses::find_list_patterns(input));
        if patterns != row["l"] {
            bad.push(format!("FindListPatterns({:?}): rust {} go {}", input, patterns, row["l"]));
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
fn durations_match_the_reference() {
    use s3lite_kernel::domain::kernel::xtime;
    let fx = fixture(include_str!("../fixtures/reference_pkgdiff/duration.json"));
    let mut bad = Vec::new();
    for row in fx["parse"].as_array().unwrap() {
        let text = row["in"].as_str().unwrap();
        // std::time::Duration is unsigned: negative Go results are errors in Rust.
        let norm = |res: Result<std::time::Duration, anyhow::Error>, want: &Value| -> Option<String> {
            let want_neg = want[0] == "ok" && want[1].as_i64().unwrap() < 0;
            match res {
                Ok(duration) => {
                    let got = serde_json::json!(["ok", duration.as_nanos() as i64]);
                    (got != *want).then(|| format!("rust {} go {}", got, want))
                }
                Err(error) if want_neg => (!error.to_string().contains("negative")).then(|| format!("rust err {} go {}", error, want)),
                Err(error) => {
                    let got = serde_json::json!(["err", error.to_string()]);
                    (got != *want).then(|| format!("rust {} go {}", got, want))
                }
            }
        };
        if let Some(test_norm) = norm(s3lite_time::parse_duration(text), &row["std"]) {
            bad.push(format!("time.ParseDuration({:?}): {}", text, test_norm));
        }
        if let Some(test_norm) = norm(xtime::parse_duration(text).map(|duration| duration.std_duration()), &row["xt"]) {
            bad.push(format!("xtime.ParseDuration({:?}): {}", text, test_norm));
        }
    }
    for row in fx["string"].as_array().unwrap() {
        let n = row[0].as_i64().unwrap() as u64;
        let duration = std::time::Duration::from_nanos(n);
        let got = s3lite_time::duration_string(duration);
        if got != row[1].as_str().unwrap() {
            bad.push(format!("Duration({}).String(): rust {} go {}", n, got, row[1]));
        }
        let j = String::from_utf8(xtime::Duration(duration).marshal_json().unwrap()).unwrap();
        if j != row[2].as_str().unwrap() {
            bad.push(format!("xtime.Duration({}).MarshalJSON(): rust {} go {}", n, j, row[2]));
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
    // List: names with the prefix (value must contain '=' split, empty values are listed too)
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("PKGDIFF_ENV_LIST_1", "") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("PKGDIFF_ENV_LIST_2", "v") };
    let mut names = env::list_all("PKGDIFF_ENV_LIST_");
    names.sort();
    assert_eq!(names, vec!["PKGDIFF_ENV_LIST_1".to_string(), "PKGDIFF_ENV_LIST_2".to_string()]);

    // env://user:pass@host/path is fetched from the web (JWT HS512 signed with the password), cached in _KEY.
    let names = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = names.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = names.accept().unwrap();
        let mut buffer = vec![0u8; 8192];
        let n = stream.read(&mut buffer).unwrap();
        let request = String::from_utf8_lossy(&buffer[..n]).to_string();
        let body = "http://127.0.0.{1..4}:9000/data{1...4}";
        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
        request
    });
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("PKGDIFF_ENV_WEB", format!("env://s3.lite:srv123@127.0.0.1:{}/webhook/v1/getenv/default/s3.lite", port)) };
    let (remote_value, user, pwd) = env::lookup_env("PKGDIFF_ENV_WEB").unwrap();
    assert_eq!((remote_value.as_str(), user.as_str(), pwd.as_str()), ("http://127.0.0.{1..4}:9000/data{1...4}", "s3.lite", "srv123"));
    let request = server.join().unwrap();
    assert!(request.starts_with("GET /webhook/v1/getenv/default/s3.lite?key=PKGDIFF_ENV_WEB HTTP/1.1"), "{}", request);
    let token = request.lines().find_map(|names| names.strip_prefix("authorization: Bearer ").or_else(|| names.strip_prefix("Authorization: Bearer "))).expect("bearer token").trim().to_string();
    let parts: Vec<&str> = token.split('.').collect();
    use base64::Engine;
    let dec = |stream: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(stream).unwrap();
    let hdr: Value = serde_json::from_slice(&dec(parts[0])).unwrap();
    let claims: Value = serde_json::from_slice(&dec(parts[1])).unwrap();
    assert_eq!(hdr["alg"], "HS512");
    assert_eq!(claims["iss"], "s3.lite");
    assert_eq!(claims["sub"], "PKGDIFF_ENV_WEB");
    // the value is cached in _KEY for when the server is down
    assert_eq!(std::env::var("_PKGDIFF_ENV_WEB").unwrap(), "http://127.0.0.{1..4}:9000/data{1...4}");
    let (remote_value, user, pwd) = env::lookup_env("PKGDIFF_ENV_WEB").unwrap(); // server is gone now
    assert_eq!((remote_value.as_str(), user.as_str(), pwd.as_str()), ("http://127.0.0.{1..4}:9000/data{1...4}", "", ""));
    // no cache and no server: error
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("PKGDIFF_ENV_WEB2", format!("env://s3.lite:srv123@127.0.0.1:{}/x", port)) };
    assert!(env::lookup_env("PKGDIFF_ENV_WEB2").is_err());
}
