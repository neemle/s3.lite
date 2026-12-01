use crate::domain::kernel::net::port_host::{get_free_port, port_from_bound_socket};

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
fn the_free_port_the_system_offers_skips_a_port_another_socket_holds() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let taken_port = taken.local_addr().unwrap().port();

    let free = get_free_port().unwrap();

    assert_ne!(free.0, 0, "the system reports the port it bound, not the placeholder");
    assert_ne!(free.0, taken_port, "a port another socket already holds is never offered as free");
}

#[test]
fn a_bound_socket_that_cannot_report_its_address_is_a_port_lookup_failure() {
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], 49153));
    let no_address: fn(&std::net::SocketAddr) -> std::io::Result<std::net::SocketAddr> = |_| {
        Err(std::io::Error::new(std::io::ErrorKind::AddrNotAvailable, "the bound socket lost its address"))
    };

    let error = port_from_bound_socket(Ok(address), no_address).unwrap_err();

    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::AddrNotAvailable);
}
