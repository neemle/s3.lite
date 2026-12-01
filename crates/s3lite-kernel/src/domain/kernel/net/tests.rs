use crate::domain::kernel::net::port_host::free_port_on;

#[test]
fn free_port_lookup_reports_a_bind_failure() {
    let error = free_port_on(|_| Err(std::io::Error::from(std::io::ErrorKind::AddrNotAvailable))).unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::AddrNotAvailable);

    let port = free_port_on(|address| {
        assert_eq!(address, "127.0.0.1:0");
        Ok(std::net::SocketAddr::from(([127, 0, 0, 1], 49152)))
    }).unwrap();
    assert_eq!(port.0, 49152);
}
