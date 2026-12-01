use super::{check_port_availability, first_address};
use crate::internal::http::listener::TCPOptions;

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

#[test]
fn availability_detects_a_bound_port_and_can_probe_an_ephemeral_wildcard_port() {
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
    let address: std::net::SocketAddr = "127.0.0.1:0".parse().unwrap();
    socket.bind(&address.into()).unwrap();
    let port = socket.local_addr().unwrap().as_socket().unwrap().port().to_string();
    let error = check_port_availability("127.0.0.1", &port, TCPOptions::default()).unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::AddrInUse);

    let options = TCPOptions { interface: "lo".into(), ..Default::default() };
    check_port_availability("", "0", options).unwrap();
    assert!(check_port_availability("127.0.0.1", "invalid-port", TCPOptions::default()).is_err());
}
