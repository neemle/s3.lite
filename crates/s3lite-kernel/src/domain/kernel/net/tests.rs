use crate::domain::kernel::net::port_host::port_from_bound_socket;
use crate::domain::kernel::net::{get_free_port, parse_port};

#[test]
fn free_port_lookup_reports_a_bind_failure() {
    let bind_error = std::io::Error::from(std::io::ErrorKind::AddrNotAvailable);
    let error = port_from_bound_socket(Err(bind_error), |_: &std::net::SocketAddr| panic!("the bind did not return a socket")).unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::AddrNotAvailable);

    let address = std::net::SocketAddr::from(([127, 0, 0, 1], 49152));
    let port = port_from_bound_socket(Ok(address), |address| Ok(*address)).unwrap();
    assert_eq!(port.0, 49152);
}

#[test]
fn a_bound_socket_that_stops_answering_the_address_query_refuses_the_free_port() {
    // The address query is the second adapter call of the lookup: a bound socket that no longer
    // answers it makes the lookup report that error instead of a port.
    fn address_is_lost(_: &std::net::SocketAddr) -> std::io::Result<std::net::SocketAddr> {
        Err(std::io::Error::from(std::io::ErrorKind::NotConnected))
    }

    let bound = std::net::SocketAddr::from(([127, 0, 0, 1], 49153));
    let error = port_from_bound_socket(Ok(bound), address_is_lost).unwrap_err();

    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotConnected);
}

#[test]
fn the_free_port_of_the_operating_system_is_a_port_the_caller_can_use() {
    let port = get_free_port().unwrap();

    assert_ne!(port.0, 0, "the operating system never hands out port 0");
    assert_eq!(parse_port(&port.to_string()).unwrap(), port);
}