//! Differential tests of the pkg shims (DOS-83 shim fidelity audit). The kernel parts (wildcard, net, ellipses,
//! mimedb, xtime, env) moved to crates/s3lite-kernel/tests/it/go_diff.rs, the LDAP ones to crates/s3lite-ldap/tests/it/go_diff.rs.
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
fn reedsolomon_parity_matches_klauspost() {
    use sha2::{Digest, Sha256};
    use s3lite_erasure::cmd::ShardCoder;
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
        let enc = ShardCoder::new(k, m).unwrap();
        let mut shards = enc.split(&data).unwrap();
        if shards[0].len() as u64 != r["shard"].as_u64().unwrap() {
            bad.push(format!("k={} m={} n={}: shard size rust {} go {}", k, m, n, shards[0].len(), r["shard"]));
            continue;
        }
        enc.encode(&mut shards).unwrap();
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
        enc.reconstruct(&mut shards).unwrap();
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
    use s3lite_api::vendor::httptest;
    use s3lite_api::vendor::mux;
    use s3lite_api::vendor::net_http::{Handler, HandlerFunc, Request, ResponseWriter};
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

