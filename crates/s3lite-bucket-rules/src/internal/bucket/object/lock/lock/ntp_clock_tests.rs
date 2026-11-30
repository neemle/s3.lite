use super::*;
use std::cell::Cell;

#[test]
fn ntp_clock_selects_the_local_clock_or_applies_a_measured_offset() {
    let local = Timestamp::zero();
    let system = NtpClock::new("").now().unwrap();
    assert!((Timestamp::now() - system).num_seconds().abs() < 5);
    let clock = NtpClock::new("ntp.example.com");
    let corrected = clock.now_with(&|| local, &|| Ok(chrono::Duration::seconds(2))).unwrap();
    assert_eq!(corrected, local + chrono::Duration::seconds(2));
    assert_eq!(
        clock
            .now_with(&|| local, &|| Err(anyhow!("server unavailable")))
            .unwrap_err()
            .to_string(),
        "server unavailable"
    );
    assert!(NtpClock::new("127.0.0.1:invalid-port").now().is_err());
}

#[test]
fn ntp_connection_uses_the_resolved_family_and_timeout_and_reports_setup_errors() {
    let timeout = Duration::from_millis(200);
    let names = [
        ("ntp.example.com", "ntp.example.com:123", "192.0.2.10:123", "0.0.0.0:0"),
        ("192.0.2.10:234", "192.0.2.10:234", "192.0.2.10:234", "0.0.0.0:0"),
        (
            "[2001:db8::10]:234",
            "[2001:db8::10]:234",
            "[2001:db8::10]:234",
            "[::]:0",
        ),
    ];
    for (server, expected, remote, any) in names {
        let remote: SocketAddr = remote.parse().unwrap();
        let any: SocketAddr = any.parse().unwrap();
        let clock = NtpClock::new(server).with_timeout(timeout);
        let resolve = |name: &str| {
            assert_eq!(name, expected);
            Ok(vec![remote].into_iter())
        };
        let bind = |address| {
            assert_eq!(address, any);
            Ok(())
        };
        let set_timeout = |_: &(), value| {
            assert_eq!(value, Some(timeout));
            Ok(())
        };
        assert_eq!(
            clock.connect_with(&resolve, &bind, &set_timeout, &set_timeout).unwrap(),
            ((), remote)
        );
        assert_eq!(
            clock
                .connect_with(
                    &resolve,
                    &|_| Err(io::Error::other("UDP bind failed")),
                    &set_timeout,
                    &set_timeout
                )
                .unwrap_err()
                .to_string(),
            "UDP bind failed"
        );
        assert_eq!(
            clock
                .connect_with(&resolve, &bind, &set_timeout, &|_, _| Err(io::Error::other(
                    "write timeout unavailable"
                )))
                .unwrap_err()
                .to_string(),
            "write timeout unavailable"
        );
    }
    let clock = NtpClock::new("unavailable.example.com");
    let error = clock
        .connect_with(&|_| Ok(Vec::new().into_iter()), &|_| Ok(()), &|_, _| Ok(()), &|_, _| {
            Ok(())
        })
        .unwrap_err();
    assert_eq!(error.to_string(), "ntp: cannot resolve unavailable.example.com");
    let error = clock
        .connect_with(
            &|_| Err(io::Error::other("resolver unavailable")),
            &|_| Ok(()),
            &|_, _| Ok(()),
            &|_, _| Ok(()),
        )
        .unwrap_err();
    assert_eq!(error.to_string(), "resolver unavailable");
}

#[test]
fn ntp_exchange_validates_packet_shape_and_uses_the_round_trip_timestamps() {
    let clock = NtpClock::new("ntp.example.com");
    let remote = "192.0.2.10:123".parse().unwrap();
    let start = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    let inside = start + Duration::from_millis(2_250);
    let finish = start + Duration::from_millis(500);
    let connect = || Ok(((), remote));
    let send = |_: &(), request: &[u8], target| {
        assert_eq!(target, remote);
        assert_eq!(request.len(), PACKET_LEN);
        assert_eq!(request[0], CLIENT_REQUEST_HEADER);
        assert_eq!(&request[40..], &ntp_timestamp(start));
        Ok(request.len())
    };
    for (length, mode, stratum, accepted) in [
        (48, 4, 1, true),
        (48, 5, 2, true),
        (47, 4, 1, false),
        (48, 3, 1, false),
        (48, 4, 0, false),
    ] {
        let first = Cell::new(true);
        let time = || if first.replace(false) { start } else { finish };
        let receive = |_: &(), response: &mut [u8]| {
            response[0] = 0x20 | mode;
            response[1] = stratum;
            response[32..40].copy_from_slice(&ntp_timestamp(inside));
            response[40..48].copy_from_slice(&ntp_timestamp(inside));
            Ok((length, remote))
        };
        let result = clock.offset_with(&connect, &send, &receive, &time);
        if accepted {
            assert_eq!(result.unwrap(), chrono::Duration::seconds(2));
        } else {
            assert_eq!(
                result.unwrap_err().to_string(),
                "ntp: invalid response from ntp.example.com"
            );
        }
    }
    let cannot_send = |_: &(), _: &[u8], _| Err(io::Error::other("cannot send request"));
    let cannot_receive = |_: &(), _: &mut [u8]| Err(io::Error::new(io::ErrorKind::TimedOut, "no clock response"));
    let cannot_connect = || Err(anyhow!("clock socket unavailable"));
    assert_eq!(
        clock
            .offset_with(&cannot_connect, &send, &cannot_receive, &|| start)
            .unwrap_err()
            .to_string(),
        "clock socket unavailable"
    );
    assert_eq!(
        clock
            .offset_with(&connect, &cannot_send, &cannot_receive, &|| start)
            .unwrap_err()
            .to_string(),
        "cannot send request"
    );
    assert_eq!(
        clock
            .offset_with(&connect, &send, &cannot_receive, &|| start)
            .unwrap_err()
            .to_string(),
        "no clock response"
    );
}
