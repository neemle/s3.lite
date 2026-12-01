use super::*;

#[test]
fn the_system_clock_rejects_an_invalid_ntp_port_before_opening_a_socket() {
    let clock = NtpClock::new("127.0.0.1:invalid-port");
    let error = clock.now().unwrap_err();
    assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::InvalidInput);
}
