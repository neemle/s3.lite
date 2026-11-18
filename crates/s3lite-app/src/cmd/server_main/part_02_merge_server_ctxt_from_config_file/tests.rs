use super::*;

fn config_file(name: &str, content: &str) -> String {
    let path = std::env::temp_dir().join(format!("s3lite-app-{name}-{}.yaml", std::process::id()));
    std::fs::write(&path, content).unwrap();
    path.to_string_lossy().to_string()
}

#[test]
fn a_version_one_file_lists_the_arguments_of_each_pool() {
    let path = config_file("v1", "version: v1\naddress: ':9100'\nrootUser: root\nrootPassword: secret-pass\ncerts-dir: /etc/certs\npools:\n  - - /tmp/d1\n    - /tmp/d2\n    - /tmp/d3\n    - /tmp/d4\n");
    let mut ctxt = ServerCtxt::default();
    merge_server_ctxt_from_config_file(&path, &mut ctxt).unwrap();
    assert_eq!((ctxt.addr.as_str(), ctxt.root_user.as_str(), ctxt.root_pwd.as_str(), ctxt.certs_dir.as_str(), ctxt.certs_dir_set), (":9100", "root", "secret-pass", "/etc/certs", true));
    assert_eq!(ctxt.layout.pools.len(), 1);
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn a_version_two_file_carries_the_set_drive_count_of_each_pool() {
    let path = config_file("v2", "version: v2\npools:\n  - args: ['/tmp/d1', '/tmp/d2', '/tmp/d3', '/tmp/d4']\n    set-drive-count: 4\n");
    let mut ctxt = ServerCtxt::default();
    merge_server_ctxt_from_config_file(&path, &mut ctxt).unwrap();
    assert_eq!(ctxt.layout.pools.len(), 1);
    assert_eq!(ctxt.addr, "", "an address the file does not have is not set");
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn the_set_drive_count_of_the_environment_wins_over_the_one_of_the_file() {
    let pools = pools_of_config_v2(b"version: v2\npools:\n  - args: [a, b]\n    set-drive-count: 2\n  - args: [c]\n", 8).unwrap();
    assert_eq!(pools.iter().map(|pool| pool.set_drive_count).collect::<Vec<_>>(), vec![8, 8]);
    let pools = pools_of_config_v2(b"version: v2\npools:\n  - args: [a, b]\n    set-drive-count: 2\n  - args: [c]\n", 0).unwrap();
    assert_eq!(pools.iter().map(|pool| pool.set_drive_count).collect::<Vec<_>>(), vec![2, 0]);
    let pools = pools_of_config_v1(b"version: v1\npools:\n  - [a, b]\n", 4).unwrap();
    assert_eq!((pools[0].args.clone(), pools[0].set_drive_count), (vec!["a".to_string(), "b".to_string()], 4));
}

#[test]
fn a_file_that_cannot_be_used_is_an_error() {
    let mut ctxt = ServerCtxt::default();
    assert!(merge_server_ctxt_from_config_file("/no/such/config.yaml", &mut ctxt).is_err());
    let unknown = config_file("v9", "version: v9\n");
    assert!(merge_server_ctxt_from_config_file(&unknown, &mut ctxt).unwrap_err().to_string().contains("unexpected version: v9"));
    let garbage = config_file("garbage", "version: [unterminated\n");
    assert!(merge_server_ctxt_from_config_file(&garbage, &mut ctxt).is_err());
    let no_pools = config_file("empty", "version: v1\n");
    assert!(merge_server_ctxt_from_config_file(&no_pools, &mut ctxt).is_err(), "a layout needs at least one pool");
    for path in [unknown, garbage, no_pools] {
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn only_the_errors_of_the_configuration_itself_are_fatal() {
    assert!(!fatal_server_config_error(&anyhow!("storage offline")));
}
