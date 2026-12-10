//! The drive order that format.json records and the order in which two nodes compare their settings.
use s3lite_api::cmd::*;
use s3lite_api::pkg::ellipses;

fn expand(arg: &str) -> Vec<String> {
    ellipses::find_ellipses_patterns(arg).unwrap().expand().into_iter().map(|test_expand| test_expand.join("")).collect()
}

/// `http://node{1...2}/data{1...2}`: the LEFT-most pattern varies fastest (pkg ellipses.argExpander appends the outer label
/// last). The order is the drive order of the erasure set, i.e. the `sets` / `this` indexes of format.json: observed in a
/// format.json written by the reference binary on a 2 node x 2 drive cluster (node1/data1, node2/data1, node1/data2,
/// node2/data2). With the opposite order a node refuses its drives ("unexpected drive ordering").
#[test]
fn ellipses_expand_order_is_reference_order() {
    assert_eq!(
        expand("http://node{1...2}/data{1...2}"),
        vec!["http://node1/data1", "http://node2/data1", "http://node1/data2", "http://node2/data2"]
    );
    // a single pattern is unaffected
    assert_eq!(expand("/data/d{1...3}"), vec!["/data/d1", "/data/d2", "/data/d3"]);
    // three patterns: the left-most is the fastest, the right-most the slowest
    assert_eq!(
        expand("http://h{1...2}/p{1...2}/d{1...2}"),
        vec![
            "http://h1/p1/d1", "http://h2/p1/d1", "http://h1/p2/d1", "http://h2/p2/d1",
            "http://h1/p1/d2", "http://h2/p1/d2", "http://h1/p2/d2", "http://h2/p2/d2",
        ]
    );
}

/// The reference compares the checksum first, then the endpoint count, the command lines and the
/// environment.
#[test]
fn bootstrap_diff_order_and_messages() {
    let server_system_config = ServerSystemConfig { n_endpoints: 4, cmd_lines: vec!["http://node{1...2}/data{1...2}".into()], srv_env: Default::default(), checksum: "aa".into() };
    let mut changed = server_system_config.clone();
    assert!(server_system_config.diff(&changed).is_ok());
    changed.checksum = "bb".into();
    assert_eq!(server_system_config.diff(&changed).unwrap_err().to_string(), "Expected s3.lite binary checksum: aa, seen: bb");
    changed.checksum = "aa".into();
    changed.n_endpoints = 3;
    assert_eq!(server_system_config.diff(&changed).unwrap_err().to_string(), "Expected number of endpoints 4, seen 3");
}
