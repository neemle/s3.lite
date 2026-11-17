//! Bootstrap verification (cmd/bootstrap-peer-server.go): identical binaries match, mixed ones are refused. Split from
//! grid_transport.rs when the transport moved into s3lite-grid: `ServerSystemConfig` is a type of the root crate.

#[test]
fn bootstrap_diff_accepts_identical_and_rejects_mixed_binaries() {
    use s3lite_api::cmd::ServerSystemConfig;
    let a = ServerSystemConfig { NEndpoints: 4, CmdLines: vec!["http://node{1...2}/data{1...2}".to_string()], SrvEnv: Default::default(), Checksum: "d41d8cd98f00b204e9800998ecf8427e".to_string() };
    assert!(a.Diff(&a.clone()).is_ok());

    // another binary (another MD5): the message names both checksums
    let mut other = a.clone();
    other.Checksum = "0cc175b9c0f1b6a831c399e269772661".to_string();
    assert_eq!(a.Diff(&other).unwrap_err().to_string(), "Expected s3.lite binary checksum: d41d8cd98f00b204e9800998ecf8427e, seen: 0cc175b9c0f1b6a831c399e269772661");

    // other differences keep their own messages
    let mut other = a.clone();
    other.NEndpoints = 6;
    assert_eq!(a.Diff(&other).unwrap_err().to_string(), "Expected number of endpoints 4, seen 6");
    let mut other = a.clone();
    other.CmdLines = vec!["http://node{1...3}/data{1...2}".to_string()];
    assert!(a.Diff(&other).unwrap_err().to_string().starts_with("Expected command line argument"));
    let mut other = a.clone();
    other.SrvEnv.insert(s3lite_kernel::pkg::envname::wire_name("S3LITE_STORAGE_CLASS_STANDARD"), "x".to_string());
    assert!(a.Diff(&other).unwrap_err().to_string().contains("Extra environment values"));
}