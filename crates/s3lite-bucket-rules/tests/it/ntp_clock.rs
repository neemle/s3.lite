//! The NTP clock against scripted UDP servers on loopback.
use s3lite_bucket_rules::internal::bucket::object::lock::{utc_now_ntp, NtpClock};
use std::net::UdpSocket;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const NTP_EPOCH_OFFSET: u64 = 2_208_988_800;
const HEADER_SERVER_MODE: u8 = 0x24;
const HEADER_BROADCAST_MODE: u8 = 0x25;
const HEADER_CLIENT_MODE: u8 = 0x23;

/// A UDP server on loopback that answers every datagram with the same bytes.
pub struct ScriptedServer {
    pub address: String,
}

fn answer_every_datagram(socket: &UdpSocket, reply: &[u8]) {
    let mut request = [0u8; 48];
    while let Ok((_, client)) = socket.recv_from(&mut request) {
        if socket.send_to(reply, client).is_err() {
            break;
        }
    }
}

impl ScriptedServer {
    pub fn answering(reply: Vec<u8>) -> ScriptedServer {
        let socket = UdpSocket::bind("127.0.0.1:0").expect("bind");
        let address = socket.local_addr().expect("address").to_string();
        std::thread::spawn(move || answer_every_datagram(&socket, &reply));
        ScriptedServer { address }
    }

    /// A server whose clock is `offset_seconds` ahead of (or, when negative, behind) the local one.
    pub fn with_clock_offset(offset_seconds: i64) -> ScriptedServer {
        ScriptedServer::answering(response(HEADER_SERVER_MODE, 2, offset_seconds))
    }
}

/// An SNTP response whose receive and transmit timestamps are the local time plus `offset_seconds`.
pub fn response(header: u8, stratum: u8, offset_seconds: i64) -> Vec<u8> {
    let local = SystemTime::now().duration_since(UNIX_EPOCH).expect("after the epoch").as_secs() as i64;
    let seconds = (local + offset_seconds + NTP_EPOCH_OFFSET as i64) as u32;
    let mut bytes = vec![0u8; 48];
    bytes[0] = header;
    bytes[1] = stratum;
    bytes[32..36].copy_from_slice(&seconds.to_be_bytes());
    bytes[40..44].copy_from_slice(&seconds.to_be_bytes());
    bytes
}

fn seconds_ahead(clock: &NtpClock) -> i64 {
    let local = SystemTime::now().duration_since(UNIX_EPOCH).expect("after the epoch").as_secs() as i64;
    clock.now().expect("the server answers").0.timestamp() - local
}

#[test]
fn a_server_ahead_of_the_local_clock_moves_the_time_forward() {
    let server = ScriptedServer::with_clock_offset(3600);
    let ahead = seconds_ahead(&NtpClock::new(&server.address).with_timeout(Duration::from_secs(2)));
    assert!((3598..=3602).contains(&ahead), "{ahead}");
}

#[test]
fn a_server_behind_the_local_clock_moves_the_time_back() {
    let server = ScriptedServer::with_clock_offset(-1800);
    let ahead = seconds_ahead(&NtpClock::new(&server.address).with_timeout(Duration::from_secs(2)));
    assert!((-1802..=-1798).contains(&ahead), "{ahead}");
}

#[test]
fn a_broadcast_mode_answer_is_as_good_as_a_server_mode_one() {
    let server = ScriptedServer::answering(response(HEADER_BROADCAST_MODE, 1, 60));
    let ahead = seconds_ahead(&NtpClock::new(&server.address).with_timeout(Duration::from_secs(2)));
    assert!((58..=62).contains(&ahead), "{ahead}");
}

#[test]
fn nonsense_answers_are_refused() {
    let mut truncated = response(HEADER_SERVER_MODE, 2, 0);
    truncated.truncate(47);
    let answers = [
        ("truncated", truncated),
        ("a request echoed back", response(HEADER_CLIENT_MODE, 2, 0)),
        ("a kiss-of-death stratum", response(HEADER_SERVER_MODE, 0, 0)),
    ];
    for (name, answer) in answers {
        let server = ScriptedServer::answering(answer);
        let error = NtpClock::new(&server.address).with_timeout(Duration::from_secs(2)).now().expect_err(name);
        assert!(error.to_string().contains("invalid response"), "{name}: {error}");
    }
}

#[test]
fn a_silent_server_times_out() {
    let silent = UdpSocket::bind("127.0.0.1:0").expect("bind");
    let address = silent.local_addr().expect("address").to_string();
    let started = std::time::Instant::now();
    assert!(NtpClock::new(&address).with_timeout(Duration::from_millis(100)).now().is_err());
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn unusable_server_names_are_errors() {
    let short = Duration::from_millis(50);
    // a zero timeout is refused by the socket
    assert!(NtpClock::new("127.0.0.1:9").with_timeout(Duration::ZERO).now().is_err());
    // no port: 123 is appended, and nothing answers there
    assert!(NtpClock::new("127.0.0.1").with_timeout(short).now().is_err());
    // a bracketed IPv6 address with a port is taken as it is
    assert!(NtpClock::new("[::1]:9").with_timeout(short).now().is_err());
    // port 0 cannot be written to
    assert!(NtpClock::new("127.0.0.1:0").with_timeout(short).now().is_err());
    // an invalid port never reaches the network
    assert!(NtpClock::new("localhost:notaport").with_timeout(short).now().is_err());
}

#[test]
fn without_a_server_the_clock_is_the_local_one() {
    let local = SystemTime::now().duration_since(UNIX_EPOCH).expect("after the epoch").as_secs() as i64;
    for clock in [NtpClock::new(""), NtpClock::new("").with_timeout(Duration::ZERO)] {
        assert!((clock.now().expect("local clock").0.timestamp() - local).abs() <= 2);
    }
    assert!((utc_now_ntp().expect("no server configured").0.timestamp() - local).abs() <= 2);
}
