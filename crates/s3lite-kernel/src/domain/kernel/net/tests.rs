use crate::domain::kernel::net::port_host::free_port_on;

#[test]
fn free_port_lookup_reports_a_bind_failure() {
    assert!(free_port_on("256.256.256.256:1").is_err());
    let port = free_port_on("127.0.0.1:0").unwrap();
    assert!(port.0 > 0);
}
