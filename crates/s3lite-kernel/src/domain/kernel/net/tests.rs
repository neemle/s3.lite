use super::*;

#[test]
fn free_port_lookup_reports_a_bind_failure() {
    assert!(freePortOn("256.256.256.256:1").is_err());
    let p = freePortOn("127.0.0.1:0").unwrap();
    assert!(p.0 > 0);
}
