use super::domain_host;

#[test]
fn an_ipv6_address_without_a_port_remains_a_coredns_host() {
    assert_eq!(domain_host("2001:db8::42"), "2001:db8::42");
    assert_eq!(domain_host("[2001:db8::42]:443"), "2001:db8::42");
}

#[test]
fn a_domain_address_that_is_no_host_and_port_pair_keeps_no_host() {
    for address in ["[2001:db8::42:443", "1:2:3", "", ":443"] {
        assert_eq!(domain_host(address), "", "{address:?}");
    }
}
