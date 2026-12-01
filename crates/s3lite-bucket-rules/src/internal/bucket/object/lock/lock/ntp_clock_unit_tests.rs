use super::{NTP_EPOCH_OFFSET, NtpClock, SntpOps, from_ntp_timestamp, ntp_timestamp, unix_nanos};
use s3lite_time::Timestamp;
use std::cell::{Cell, RefCell};
use std::io::{self, ErrorKind};
use std::net::SocketAddr;
use std::time::{Duration, UNIX_EPOCH};

#[test]
fn unix_epoch_and_whole_seconds_round_trip_through_ntp_time() {
    for seconds in [0, 1, 1_700_000_000] {
        let time = UNIX_EPOCH + Duration::from_secs(seconds);
        let encoded = ntp_timestamp(time);
        assert_eq!(
            u32::from_be_bytes(encoded[..4].try_into().unwrap()),
            seconds as u32 + NTP_EPOCH_OFFSET as u32
        );
        assert_eq!(from_ntp_timestamp(&encoded), i128::from(seconds) * 1_000_000_000);
        assert_eq!(unix_nanos(time), i128::from(seconds) * 1_000_000_000);
    }
}

#[test]
fn fractional_ntp_time_preserves_subsecond_precision() {
    let time = UNIX_EPOCH + Duration::new(23, 500_000_000);
    let encoded = ntp_timestamp(time);
    assert_eq!(u32::from_be_bytes(encoded[4..].try_into().unwrap()), 1 << 31);
    assert_eq!(from_ntp_timestamp(&encoded), 23_500_000_000);
    assert_eq!(unix_nanos(time), 23_500_000_000);
}

#[test]
fn pre_epoch_system_time_uses_the_existing_zero_elapsed_fallback() {
    let time = UNIX_EPOCH.checked_sub(Duration::from_secs(1)).unwrap();
    let encoded = ntp_timestamp(time);
    assert_eq!(
        u32::from_be_bytes(encoded[..4].try_into().unwrap()),
        NTP_EPOCH_OFFSET as u32
    );
    assert_eq!(from_ntp_timestamp(&encoded), 0);
    assert_eq!(unix_nanos(time), 0);
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Call {
    Resolve(String),
    Bind(&'static str),
    ReadTimeout(Option<Duration>),
    WriteTimeout(Option<Duration>),
    SampleTime,
    Send(SocketAddr),
    Receive,
}

#[derive(Default)]
struct Exchange<'a> {
    addresses: Vec<SocketAddr>,
    reply: Vec<u8>,
    failures: &'a [(Call, ErrorKind)],
    calls: RefCell<Vec<Call>>,
    request: RefCell<Vec<u8>>,
}

impl Exchange<'_> {
    fn record(&self, call: Call) -> io::Result<()> {
        let failure = self.failures.iter().find(|(expected, _)| *expected == call);
        self.calls.borrow_mut().push(call);
        failure.map_or(Ok(()), |(_, kind)| Err(io::Error::from(*kind)))
    }

    fn run(&self, clock: &NtpClock) -> anyhow::Result<Timestamp> {
        let seconds = Cell::new(100);
        clock.now_with(&SntpOps {
            resolve: &|address| {
                self.record(Call::Resolve(address.to_owned()))?;
                Ok(self.addresses.clone().into_iter())
            },
            bind: &|address| {
                self.record(Call::Bind(address))?;
                Ok(self)
            },
            set_read_timeout: |socket, timeout| socket.record(Call::ReadTimeout(timeout)),
            set_write_timeout: |socket, timeout| socket.record(Call::WriteTimeout(timeout)),
            send_to: |socket, request, remote| {
                socket.record(Call::Send(remote))?;
                socket.request.borrow_mut().extend_from_slice(request);
                Ok(request.len())
            },
            recv_from: |socket, response| {
                socket.record(Call::Receive)?;
                response[..socket.reply.len()].copy_from_slice(&socket.reply);
                Ok((socket.reply.len(), socket.addresses[0]))
            },
            system_now: &|| {
                self.record(Call::SampleTime).unwrap();
                let sampled = seconds.replace(seconds.get() + 4);
                UNIX_EPOCH + Duration::new(sampled, 500_000_000)
            },
            timestamp_now: || Timestamp::from_unix(200, 250_000_000).unwrap(),
        })
    }
}

fn response(header: u8, stratum: u8, server_received: u32) -> Vec<u8> {
    let mut packet = vec![0; 48];
    packet[0] = header;
    packet[1] = stratum;
    packet[32..36].copy_from_slice(&(2_208_988_800 + server_received).to_be_bytes());
    packet[40..44].copy_from_slice(&(2_208_988_801 + server_received).to_be_bytes());
    packet
}

#[test]
fn an_unconfigured_clock_uses_the_local_timestamp_without_network_calls() {
    let exchange = Exchange::default();
    let clock = NtpClock::new("").with_timeout(Duration::ZERO);
    assert_eq!(
        exchange.run(&clock).unwrap(),
        Timestamp::from_unix(200, 250_000_000).unwrap()
    );
    assert!(exchange.calls.borrow().is_empty());
}

#[test]
fn server_response_corrects_the_clock_and_uses_the_first_resolved_address() {
    let remote = "192.0.2.1:123".parse().unwrap();
    let exchange = Exchange {
        addresses: vec![remote, "192.0.2.2:123".parse().unwrap()],
        reply: response(0x24, 2, 110),
        ..Default::default()
    };
    let now = exchange.run(&NtpClock::new("clock.example")).unwrap();
    assert_eq!(now, Timestamp::from_unix(208, 250_000_000).unwrap());
    let timeout = Some(Duration::from_secs(5));
    assert_eq!(
        *exchange.calls.borrow(),
        [
            Call::Resolve("clock.example:123".into()),
            Call::Bind("0.0.0.0:0"),
            Call::ReadTimeout(timeout),
            Call::WriteTimeout(timeout),
            Call::SampleTime,
            Call::Send(remote),
            Call::Receive,
            Call::SampleTime,
        ]
    );
    let mut expected_request = [0; 48];
    expected_request[0] = 0x23;
    expected_request[40..].copy_from_slice(&[0x83, 0xaa, 0x7e, 0xe4, 0x80, 0, 0, 0]);
    assert_eq!(*exchange.request.borrow(), expected_request);
}

#[test]
fn ipv6_broadcast_response_can_move_the_clock_backward() {
    let address = "[2001:db8::1]:9123";
    let remote = address.parse().unwrap();
    let exchange = Exchange {
        addresses: vec![remote],
        reply: response(0x25, 1, 90),
        ..Default::default()
    };
    let timeout = Duration::from_millis(350);
    let now = exchange.run(&NtpClock::new(address).with_timeout(timeout)).unwrap();
    assert_eq!(now, Timestamp::from_unix(188, 250_000_000).unwrap());
    assert_eq!(
        *exchange.calls.borrow(),
        [
            Call::Resolve(address.into()),
            Call::Bind("[::]:0"),
            Call::ReadTimeout(Some(timeout)),
            Call::WriteTimeout(Some(timeout)),
            Call::SampleTime,
            Call::Send(remote),
            Call::Receive,
            Call::SampleTime,
        ]
    );
}

#[test]
fn a_successful_resolution_without_addresses_stops_before_socket_creation() {
    let exchange = Exchange::default();
    let error = exchange.run(&NtpClock::new("empty.example:9123")).unwrap_err();
    assert_eq!(error.to_string(), "ntp: cannot resolve empty.example:9123");
    assert_eq!(*exchange.calls.borrow(), [Call::Resolve("empty.example:9123".into())]);
}

#[test]
fn udp_errors_keep_their_kind_and_stop_the_exchange() {
    let remote = "192.0.2.1:9123".parse().unwrap();
    let timeout = Some(Duration::from_millis(350));
    let calls = [
        Call::Resolve("clock.example:9123".into()),
        Call::Bind("0.0.0.0:0"),
        Call::ReadTimeout(timeout),
        Call::WriteTimeout(timeout),
        Call::SampleTime,
        Call::Send(remote),
        Call::Receive,
    ];
    let errors = [
        (0, 1, ErrorKind::InvalidInput),
        (1, 2, ErrorKind::AddrNotAvailable),
        (2, 4, ErrorKind::Unsupported),
        (3, 4, ErrorKind::InvalidInput),
        (5, 6, ErrorKind::NetworkUnreachable),
        (6, 7, ErrorKind::TimedOut),
    ];
    for (failing_call, completed_calls, kind) in errors {
        let failures = [(calls[failing_call].clone(), kind)];
        let exchange = Exchange {
            addresses: vec![remote],
            failures: &failures,
            ..Default::default()
        };
        let clock = NtpClock::new("clock.example:9123").with_timeout(timeout.unwrap());
        let error = exchange.run(&clock).unwrap_err();
        assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), kind);
        assert_eq!(*exchange.calls.borrow(), calls[..completed_calls]);
    }
}

#[test]
fn both_timeouts_are_attempted_and_the_read_error_takes_precedence() {
    let timeout = Some(Duration::ZERO);
    let failures = [
        (Call::ReadTimeout(timeout), ErrorKind::Unsupported),
        (Call::WriteTimeout(timeout), ErrorKind::InvalidInput),
    ];
    let exchange = Exchange {
        addresses: vec!["192.0.2.1:123".parse().unwrap()],
        failures: &failures,
        ..Default::default()
    };
    let error = exchange
        .run(&NtpClock::new("clock.example").with_timeout(Duration::ZERO))
        .unwrap_err();
    assert_eq!(
        error.downcast_ref::<io::Error>().unwrap().kind(),
        ErrorKind::Unsupported
    );
    assert_eq!(
        &exchange.calls.borrow()[2..],
        [Call::ReadTimeout(timeout), Call::WriteTimeout(timeout)]
    );
}

#[test]
fn short_client_mode_and_zero_stratum_responses_are_rejected() {
    let remote = "192.0.2.1:123".parse().unwrap();
    for (header, stratum, length) in [(0x24, 2, 47), (0x23, 2, 48), (0x24, 0, 48)] {
        let mut reply = response(header, stratum, 110);
        reply.truncate(length);
        let exchange = Exchange {
            addresses: vec![remote],
            reply,
            ..Default::default()
        };
        let error = exchange.run(&NtpClock::new("clock.example")).unwrap_err();
        assert_eq!(error.to_string(), "ntp: invalid response from clock.example");
    }
}
