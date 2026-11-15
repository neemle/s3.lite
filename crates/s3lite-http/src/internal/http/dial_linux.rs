//! PORT OF go-src/internal/http/dial_linux.go (134 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
//go:build linux

use futures::future::BoxFuture;
use futures::FutureExt;
use tokio_util::sync::CancellationToken;

use crate::internal::deadlineconn;

// unix.TCP_FASTOPEN_CONNECT (not exported by every libc version)
#[cfg(target_os = "linux")]
const TCP_FASTOPEN_CONNECT: i32 = 30;

// syscall.SetsockoptInt / unix.SetsockoptInt
#[cfg(target_os = "linux")]
pub fn syscall_SetsockoptInt(fd: i32, level: i32, opt: i32, value: i32) -> Result<()> {
    let rc = unsafe {
        libc::setsockopt(
            fd,
            level,
            opt,
            &value as *const i32 as *const libc::c_void,
            std::mem::size_of::<i32>() as libc::socklen_t,
        )
    };
    if rc != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

// syscall.SetsockoptString
#[cfg(target_os = "linux")]
pub fn syscall_SetsockoptString(fd: i32, level: i32, opt: i32, s: &str) -> Result<()> {
    let rc = unsafe {
        libc::setsockopt(
            fd,
            level,
            opt,
            s.as_ptr() as *const libc::c_void,
            s.len() as libc::socklen_t,
        )
    };
    if rc != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn setTCPParametersFn(opts: TCPOptions) -> ControlFn {
    Arc::new(move |network: &str, address: &str, c: RawConn| -> Result<()> {
        let mut address = address.to_string();
        // c.Control(func(fdPtr uintptr) {
        {
            // got socket file descriptor to set parameters.
            let fd = c as i32;

            let _ = syscall_SetsockoptInt(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR, 1);

            let _ = syscall_SetsockoptInt(fd, libc::SOL_SOCKET, libc::SO_REUSEPORT, 1);

            // Enable custom socket send/recv buffers.
            if opts.SendBufSize > 0 {
                let _ = syscall_SetsockoptInt(fd, libc::SOL_SOCKET, libc::SO_SNDBUF, opts.SendBufSize as i32);
            }

            if opts.RecvBufSize > 0 {
                let _ = syscall_SetsockoptInt(fd, libc::SOL_SOCKET, libc::SO_RCVBUF, opts.RecvBufSize as i32);
            }

            if opts.NoDelay {
                let _ = syscall_SetsockoptInt(fd, libc::IPPROTO_TCP, libc::TCP_NODELAY, 1);
                let _ = syscall_SetsockoptInt(fd, libc::SOL_TCP, libc::TCP_CORK, 0);
            }

            // Enable TCP open
            // https://lwn.net/Articles/508865/ - 32k queue size.
            let _ = syscall_SetsockoptInt(fd, libc::SOL_TCP, libc::TCP_FASTOPEN, 32 * 1024);

            // Enable TCP fast connect
            // TCPFastOpenConnect sets the underlying socket to use
            // the TCP fast open connect. This feature is supported
            // since Linux 4.11.
            let _ = syscall_SetsockoptInt(fd, libc::IPPROTO_TCP, TCP_FASTOPEN_CONNECT, 1);

            // Enable TCP quick ACK, John Nagle says
            // "Set TCP_QUICKACK. If you find a case where that makes things worse, let me know."
            let _ = syscall_SetsockoptInt(fd, libc::IPPROTO_TCP, libc::TCP_QUICKACK, 1);

            // Enable keep-alive
            {
                let _ = syscall_SetsockoptInt(fd, libc::SOL_SOCKET, libc::SO_KEEPALIVE, 1);

                // The time (in seconds) the connection needs to remain idle before
                // TCP starts sending keepalive probes
                let _ = syscall_SetsockoptInt(fd, libc::IPPROTO_TCP, libc::TCP_KEEPIDLE, 15);

                // Number of probes.
                // ~ cat /proc/sys/net/ipv4/tcp_keepalive_probes (defaults to 9, we reduce it to 5)
                let _ = syscall_SetsockoptInt(fd, libc::IPPROTO_TCP, libc::TCP_KEEPCNT, 5);

                // Wait time after successful probe in seconds.
                // ~ cat /proc/sys/net/ipv4/tcp_keepalive_intvl (defaults to 75 secs, we reduce it to 15 secs)
                let _ = syscall_SetsockoptInt(fd, libc::IPPROTO_TCP, libc::TCP_KEEPINTVL, 15);
            }

            // Set tcp user timeout in addition to the keep-alive - tcp-keepalive is not enough to close a socket
            // with dead end because tcp-keepalive is not fired when there is data in the socket buffer.
            //    https://blog.cloudflare.com/when-tcp-sockets-refuse-to-die/
            // This is a sensitive configuration, it is better to set it to high values, > 60 secs since it can
            // affect clients reading data with a very slow pace  (disappropriate with socket buffer sizes)
            if opts.UserTimeout > 0 {
                let _ = syscall_SetsockoptInt(fd, libc::IPPROTO_TCP, libc::TCP_USER_TIMEOUT, opts.UserTimeout as i32);
            }

            if opts.Interface != "" {
                if let Ok((h, _)) = net_SplitHostPort(&address) {
                    address = h;
                }
                // Create socket on specific vrf device.
                // To catch all kinds of special cases this filters specifically for loopback networks.
                if let Ok(ip) = address.parse::<std::net::IpAddr>() {
                    if !ip.is_loopback() {
                        let _ = syscall_SetsockoptString(fd, libc::SOL_SOCKET, libc::SO_BINDTODEVICE, &opts.Interface);
                    }
                }
            }
        }
        // })
        Ok(())
    })
}

// DialContext is a function to make custom Dial for internode communications
#[cfg(target_os = "linux")]
pub type DialContext = Arc<dyn Fn(CancellationToken, String, String) -> BoxFuture<'static, Result<Conn>> + Send + Sync>;

// NewInternodeDialContext setups a custom dialer for internode communication
#[cfg(target_os = "linux")]
pub fn NewInternodeDialContext(dialTimeout: Duration, opts: TCPOptions) -> DialContext {
    Arc::new(move |ctx: CancellationToken, network: String, addr: String| {
        let opts = opts.clone();
        async move {
            let dialer = net_Dialer {
                Timeout: dialTimeout,
                KeepAlive: Duration::ZERO,
                Control: Some(setTCPParametersFn(opts.clone())),
            };
            let conn = dialer.DialContext(ctx, &network, &addr).await?;
            if let Some(DriveOPTimeout) = &opts.DriveOPTimeout {
                // Read deadlines are sufficient for now as per various
                // scenarios of hung node detection, we may add Write deadlines
                // if needed later on. (IdleConn is the async stand-in for deadlineconn.DeadlineConn.)
                return Ok(Box::new(IdleConn::new(conn, DriveOPTimeout(), Duration::ZERO)) as Conn);
            }
            Ok(conn)
        }
        .boxed()
    })
}
