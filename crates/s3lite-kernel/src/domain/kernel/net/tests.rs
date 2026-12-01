use crate::domain::kernel::net::port_host::port_from_bound_socket;

#[test]
fn free_port_lookup_reports_a_bind_failure() {
    let bind_error = std::io::Error::from(std::io::ErrorKind::AddrNotAvailable);
    let error = port_from_bound_socket(Err(bind_error), |_: &std::net::SocketAddr| panic!("the bind did not return a socket")).unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::AddrNotAvailable);

    let address = std::net::SocketAddr::from(([127, 0, 0, 1], 49152));
    let port = port_from_bound_socket(Ok(address), |address| Ok(*address)).unwrap();
    assert_eq!(port.0, 49152);
}
