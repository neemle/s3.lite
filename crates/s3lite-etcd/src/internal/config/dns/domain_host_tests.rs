use super::domain_host;

#[test]
fn an_ipv6_address_without_a_port_remains_a_coredns_host() {
    assert_eq!(domain_host("2001:db8::42").unwrap(), "2001:db8::42");
    assert_eq!(domain_host("[2001:db8::42]:443").unwrap(), "2001:db8::42");
}

#[test]
fn a_malformed_domain_address_cannot_become_an_empty_coredns_host() {
    let error = domain_host("[2001:db8::42:443").unwrap_err();
    assert!(error.to_string().contains("missing ']' in address"));
    for address in ["", ":443"] {
        assert!(domain_host(address).unwrap_err().to_string().contains("empty CoreDNS host"));
    }
}
