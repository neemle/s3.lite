//! The clock retention dates are compared with: the local clock, or the local clock corrected by the offset measured
//! against an SNTP (RFC 4330) server.
use crate::pkg::env;
use crate::prelude::Result;
use anyhow::Context;
use anyhow::anyhow;
use s3lite_time::Timestamp;
use std::io;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::LazyLock;
use std::time::UNIX_EPOCH;
use std::time::{Duration, SystemTime};

/// Name of the environment variable that names the NTP server; unset means the local clock.
pub(crate) const NTP_SERVER_ENV: &str = "S3LITE_NTP_SERVER";

/// NTP era 0 starts at 1900-01-01: 2208988800 s before the Unix epoch.
const NTP_EPOCH_OFFSET: i128 = 2_208_988_800;

/// Length of an SNTP packet without extension fields.
const PACKET_LEN: usize = 48;

/// First request byte: leap indicator 0, version 4, mode 3 (client).
const CLIENT_REQUEST_HEADER: u8 = 0x23;

/// The clock named by `S3LITE_NTP_SERVER`, read once.
static ENVIRONMENT_CLOCK: LazyLock<NtpClock> = LazyLock::new(|| NtpClock::new(&env::get_value(NTP_SERVER_ENV, "")));

/// UTCNowNTP - is similar in functionality to UTCNow()
/// but only used when we do not wish to rely on system
/// time.
pub fn utc_now_ntp() -> Result<Timestamp> {
    #[cfg(test)]
    if let Some(clock) = clock_failure_tests::CLOCK.get() {
        return clock();
    }

    ENVIRONMENT_CLOCK.now()
}

/// A clock that is either the local clock (no server named) or the local clock corrected by the offset one SNTP
/// exchange with the named server measures.
#[derive(Debug, Clone)]
pub struct NtpClock {
    server: String,
    timeout: Duration,
}

type ResolvedAddrs = <str as ToSocketAddrs>::Iter;
type ReceivedDatagram = (usize, SocketAddr);

struct SntpOps<'a, S> {
    resolve: &'a dyn Fn(&str) -> io::Result<ResolvedAddrs>,
    bind: &'a dyn Fn(&'static str) -> io::Result<S>,
    set_read_timeout: fn(&S, Option<Duration>) -> io::Result<()>,
    set_write_timeout: fn(&S, Option<Duration>) -> io::Result<()>,
    send_to: fn(&S, &[u8], SocketAddr) -> io::Result<usize>,
    recv_from: fn(&S, &mut [u8]) -> io::Result<ReceivedDatagram>,
    system_now: &'a dyn Fn() -> SystemTime,
    timestamp_now: fn() -> Timestamp,
}

const SYSTEM_SNTP_OPS: SntpOps<'_, UdpSocket> = SntpOps {
    resolve: &str::to_socket_addrs,
    bind: &UdpSocket::bind::<&'static str>,
    set_read_timeout: UdpSocket::set_read_timeout,
    set_write_timeout: UdpSocket::set_write_timeout,
    send_to: UdpSocket::send_to::<SocketAddr>,
    recv_from: UdpSocket::recv_from,
    system_now: &SystemTime::now,
    timestamp_now: Timestamp::now,
};

impl NtpClock {
    /// A clock for `server` (`host`, `host:port` or `[ipv6]:port`; the port defaults to 123); the empty name is the
    /// local clock.
    pub fn new(server: &str) -> NtpClock {
        NtpClock {
            server: server.to_string(),
            timeout: Duration::from_secs(5),
        }
    }

    /// The same clock with `timeout` as the limit of one exchange with the server.
    pub fn with_timeout(self, timeout: Duration) -> NtpClock {
        NtpClock { timeout, ..self }
    }

    /// The current time; fails when the server cannot be reached or answers nonsense.
    pub fn now(&self) -> Result<Timestamp> {
        self.now_with(&SYSTEM_SNTP_OPS)
    }

    fn now_with<S>(&self, ops: &SntpOps<'_, S>) -> Result<Timestamp> {
        if self.server.is_empty() {
            return Ok((ops.timestamp_now)());
        }
        Ok((ops.timestamp_now)() + self.offset(ops)?)
    }

    /// A UDP socket with the exchange timeout and the resolved address of the server.
    fn connect<S>(&self, ops: &SntpOps<'_, S>) -> Result<(S, SocketAddr)> {
        let address = if self.server.starts_with('[') || self.server.matches(':').count() == 1 {
            self.server.clone()
        } else {
            format!("{}:123", self.server)
        };
        let remote = (ops.resolve)(&address)?
            .next()
            .context(format!("ntp: cannot resolve {}", self.server))?;
        let socket = (ops.bind)(if remote.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" })?;
        (ops.set_read_timeout)(&socket, Some(self.timeout))
            .and((ops.set_write_timeout)(&socket, Some(self.timeout)))?;
        Ok((socket, remote))
    }

    /// One SNTP exchange; the server clock minus the local clock.
    fn offset<S>(&self, ops: &SntpOps<'_, S>) -> Result<chrono::Duration> {
        let (socket, remote) = self.connect(ops)?;
        let mut request = [0u8; PACKET_LEN];
        request[0] = CLIENT_REQUEST_HEADER;
        let sent = (ops.system_now)();
        request[40..PACKET_LEN].copy_from_slice(&ntp_timestamp(sent));
        (ops.send_to)(&socket, &request, remote)?;
        let mut response = [0u8; PACKET_LEN];
        let (length, _) = (ops.recv_from)(&socket, &mut response)?;
        let received = (ops.system_now)();
        let mode = response[0] & 7;
        let stratum = response[1];
        if length < PACKET_LEN || (mode != 4 && mode != 5) || stratum == 0 {
            return Err(anyhow!("ntp: invalid response from {}", self.server));
        }
        let (sent, received) = (unix_nanos(sent), unix_nanos(received));
        let server_received = from_ntp_timestamp(&response[32..40]);
        let server_sent = from_ntp_timestamp(&response[40..PACKET_LEN]);
        // offset = ((T2 - T1) + (T3 - T4)) / 2
        let offset = i128::midpoint(server_received - sent, server_sent - received);
        Ok(chrono::Duration::nanoseconds(
            offset.clamp(i64::MIN.into(), i64::MAX.into()) as i64,
        ))
    }
}

/// The 8 byte NTP timestamp (seconds since 1900, 32 bit fraction) of `time`.
fn ntp_timestamp(time: SystemTime) -> [u8; 8] {
    let elapsed = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = (elapsed.as_secs() as u128 + NTP_EPOCH_OFFSET as u128) as u32;
    let fraction = ((elapsed.subsec_nanos() as u64) << 32) / 1_000_000_000;
    let mut bytes = [0u8; 8];
    bytes[..4].copy_from_slice(&seconds.to_be_bytes());
    bytes[4..].copy_from_slice(&(fraction as u32).to_be_bytes());
    bytes
}

/// Nanoseconds since the Unix epoch of the 8 byte NTP timestamp `bytes`.
fn from_ntp_timestamp(bytes: &[u8]) -> i128 {
    let seconds = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as i128 - NTP_EPOCH_OFFSET;
    let fraction = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as i128;
    seconds * 1_000_000_000 + ((fraction * 1_000_000_000) >> 32)
}

fn unix_nanos(time: SystemTime) -> i128 {
    time.duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as i128
}

#[cfg(test)]
#[path = "ntp_clock_unit_tests.rs"]
mod strict_unit_tests;

#[cfg(test)]
#[path = "clock_failure_tests.rs"]
mod clock_failure_tests;

#[cfg(test)]
#[path = "ntp_clock_tests.rs"]
mod ntp_clock_tests;
