//! Bootstrap verification (cmd/bootstrap-peer-server.go): identical binaries match, mixed ones are refused. Split from
//! grid_transport.rs when the transport moved into s3lite-grid: `ServerSystemConfig` is a type of the root crate.

#[test]
fn bootstrap_diff_accepts_identical_and_rejects_mixed_binaries() {
    use s3lite_api::cmd::ServerSystemConfig;
    let a = ServerSystemConfig { n_endpoints: 4, cmd_lines: vec!["http://node{1...2}/data{1...2}".to_string()], srv_env: Default::default(), checksum: "d41d8cd98f00b204e9800998ecf8427e".to_string() };
    assert!(a.diff(&a.clone()).is_ok());

    // another binary (another MD5): the message names both checksums
    let mut other = a.clone();
    other.checksum = "0cc175b9c0f1b6a831c399e269772661".to_string();
    assert_eq!(a.diff(&other).unwrap_err().to_string(), "Expected s3.lite binary checksum: d41d8cd98f00b204e9800998ecf8427e, seen: 0cc175b9c0f1b6a831c399e269772661");

    // other differences keep their own messages
    let mut other = a.clone();
    other.n_endpoints = 6;
    assert_eq!(a.diff(&other).unwrap_err().to_string(), "Expected number of endpoints 4, seen 6");
    let mut other = a.clone();
    other.cmd_lines = vec!["http://node{1...3}/data{1...2}".to_string()];
    assert!(a.diff(&other).unwrap_err().to_string().starts_with("Expected command line argument"));
    let mut other = a.clone();
    other.srv_env.insert(s3lite_kernel::pkg::envname::wire_name("S3LITE_STORAGE_CLASS_STANDARD"), "x".to_string());
    assert!(a.diff(&other).unwrap_err().to_string().contains("Extra environment values"));
}