//! PORT OF go-src/internal/http/dial_linux.go (134 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
//go:build linux

use futures::future::BoxFuture;
use futures::FutureExt;
use tokio_util::sync::CancellationToken;


// unix.TCP_FASTOPEN_CONNECT (not exported by every libc version)
const TCP_FASTOPEN_CONNECT: i32 = 30;

// syscall.SetsockoptInt / unix.SetsockoptInt
pub(crate) fn syscall_setsockopt_int(fd: i32, level: i32, opt: i32, value: i32) -> Result<()> {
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
pub(crate) fn syscall_setsockopt_string(fd: i32, level: i32, opt: i32, text: &str) -> Result<()> {
    let rc = unsafe {
        libc::setsockopt(
            fd,
            level,
            opt,
            text.as_ptr() as *const libc::c_void,
            text.len() as libc::socklen_t,
        )
    };
    if rc != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

pub(crate) fn set_tcp_parameters_fn(options: TCPOptions) -> ControlFn {
    Arc::new(move |_network: &str, address: &str, raw_connection: RawConn| -> Result<()> {
        let mut address = address.to_string();
        // c.Control(func(fdPtr uintptr) {
        {
            // got socket file descriptor to set parameters.
            let fd = raw_connection as i32;

            let _ = syscall_setsockopt_int(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR, 1);

            let _ = syscall_setsockopt_int(fd, libc::SOL_SOCKET, libc::SO_REUSEPORT, 1);

            // Enable custom socket send/recv buffers.
            if options.send_buf_size > 0 {
                let _ = syscall_setsockopt_int(fd, libc::SOL_SOCKET, libc::SO_SNDBUF, options.send_buf_size as i32);
            }

            if options.recv_buf_size > 0 {
                let _ = syscall_setsockopt_int(fd, libc::SOL_SOCKET, libc::SO_RCVBUF, options.recv_buf_size as i32);
            }

            if options.no_delay {
                let _ = syscall_setsockopt_int(fd, libc::IPPROTO_TCP, libc::TCP_NODELAY, 1);
                let _ = syscall_setsockopt_int(fd, libc::SOL_TCP, libc::TCP_CORK, 0);
            }

            // Enable TCP open
            // https://lwn.net/Articles/508865/ - 32k queue size.
            let _ = syscall_setsockopt_int(fd, libc::SOL_TCP, libc::TCP_FASTOPEN, 32 * 1024);

            // Enable TCP fast connect
            // TCPFastOpenConnect sets the underlying socket to use
            // the TCP fast open connect. This feature is supported
            // since Linux 4.11.
            let _ = syscall_setsockopt_int(fd, libc::IPPROTO_TCP, TCP_FASTOPEN_CONNECT, 1);

            // Enable TCP quick ACK, John Nagle says
            // "Set TCP_QUICKACK. If you find a case where that makes things worse, let me know."
            let _ = syscall_setsockopt_int(fd, libc::IPPROTO_TCP, libc::TCP_QUICKACK, 1);

            // Enable keep-alive
            {
                let _ = syscall_setsockopt_int(fd, libc::SOL_SOCKET, libc::SO_KEEPALIVE, 1);

                // The time (in seconds) the connection needs to remain idle before
                // TCP starts sending keepalive probes
                let _ = syscall_setsockopt_int(fd, libc::IPPROTO_TCP, libc::TCP_KEEPIDLE, 15);

                // Number of probes.
                // ~ cat /proc/sys/net/ipv4/tcp_keepalive_probes (defaults to 9, we reduce it to 5)
                let _ = syscall_setsockopt_int(fd, libc::IPPROTO_TCP, libc::TCP_KEEPCNT, 5);

                // Wait time after successful probe in seconds.
                // ~ cat /proc/sys/net/ipv4/tcp_keepalive_intvl (defaults to 75 secs, we reduce it to 15 secs)
                let _ = syscall_setsockopt_int(fd, libc::IPPROTO_TCP, libc::TCP_KEEPINTVL, 15);
            }

            // Set tcp user timeout in addition to the keep-alive - tcp-keepalive is not enough to close a socket
            // with dead end because tcp-keepalive is not fired when there is data in the socket buffer.
            //    https://blog.cloudflare.com/when-tcp-sockets-refuse-to-die/
            // This is a sensitive configuration, it is better to set it to high values, > 60 secs since it can
            // affect clients reading data with a very slow pace  (disappropriate with socket buffer sizes)
            if options.user_timeout > 0 {
                let _ = syscall_setsockopt_int(fd, libc::IPPROTO_TCP, libc::TCP_USER_TIMEOUT, options.user_timeout as i32);
            }

            if options.interface != "" {
                if let Ok((host, _)) = net_split_host_port(&address) {
                    address = host;
                }
                // Create socket on specific vrf device.
                // To catch all kinds of special cases this filters specifically for loopback networks.
                if let Ok(ip) = address.parse::<std::net::IpAddr>()
                    && !ip.is_loopback() {
                        let _ = syscall_setsockopt_string(fd, libc::SOL_SOCKET, libc::SO_BINDTODEVICE, &options.interface);
                    }
            }
        }
        // })
        Ok(())
    })
}

// DialContext is a function to make custom Dial for internode communications
pub type DialContext = Arc<dyn Fn(CancellationToken, String, String) -> BoxFuture<'static, Result<Conn>> + Send + Sync>;

// NewInternodeDialContext setups a custom dialer for internode communication
pub fn new_internode_dial_context(dial_timeout: Duration, options: TCPOptions) -> DialContext {
    Arc::new(move |ctx: CancellationToken, network: String, address: String| {
        let options = options.clone();
        async move {
            let dialer = NetDialer {
                timeout: dial_timeout,
                keep_alive: Duration::ZERO,
                control: Some(set_tcp_parameters_fn(options.clone())),
            };
            let connection = dialer.dial_context(ctx, &network, &address).await?;
            if let Some(drive_op_timeout) = &options.drive_op_timeout {
                // Read deadlines are sufficient for now as per various
                // scenarios of hung node detection, we may add Write deadlines
                // if needed later on. (IdleConn is the async stand-in for deadlineconn.DeadlineConn.)
                return Ok(Box::new(IdleConn::new(connection, drive_op_timeout(), Duration::ZERO)) as Conn);
            }
            Ok(connection)
        }
        .boxed()
    })
}
