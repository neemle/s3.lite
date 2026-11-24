use super::first_address;

#[test]
fn a_name_that_resolves_to_no_address_has_no_suitable_one() {
    let error = first_address(&|| Ok(Vec::new())).unwrap_err();
    assert_eq!(error.to_string(), "no suitable address found");
}

#[test]
fn the_first_of_several_addresses_is_taken_and_a_resolver_failure_is_passed_on() {
    let first: std::net::SocketAddr = "127.0.0.1:9".parse().unwrap();
    let second: std::net::SocketAddr = "127.0.0.2:9".parse().unwrap();
    assert_eq!(first_address(&|| Ok(vec![first, second])).unwrap(), first);
    assert!(first_address(&|| Err(std::io::Error::other("no such host"))).is_err());
}
