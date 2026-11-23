use crate::internal::http::dial_dnscache::Conn;
use crate::internal::http::dial_linux::set_tcp_parameters_fn;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use crate::internal::http::listener::idle_conn::IdleConn;
use crate::internal::http::listener::accepted_conn::AcceptedConn;
use crate::internal::http::listener::accept_result::AcceptResult;
use crate::internal::http::listener::tcp_options::TCPOptions;

// httpListener - HTTP listener capable of handling multiple server addresses.
pub struct HttpListener {
    pub opts: TCPOptions,
    pub listeners: parking_lot::Mutex<Vec<Arc<tokio::net::TcpListener>>>, // underlying TCP listeners (released by Close).
    pub addrs: Vec<std::net::SocketAddr>, // local addresses of `listeners`, kept for Addr/Addrs after Close.
    pub(crate) accept_ch_tx: mpsc::Sender<AcceptResult>,       // channel where all TCP listeners write accepted connection.
    pub(crate) accept_ch: tokio::sync::Mutex<mpsc::Receiver<AcceptResult>>,
    pub ctx_done_ch: CancellationToken,
    pub ctx_canceler: CancellationToken,
}

impl HttpListener {
// start - starts separate goroutine for each TCP listener.  A valid new connection is passed to httpListener.acceptCh.
    pub fn start(&self) {
        // Start separate goroutine for each listener to handle connection.
        let listeners: Vec<Arc<tokio::net::TcpListener>> = self.listeners.lock().clone();
        for listener in listeners {
            tokio::spawn(Self::accept_loop(listener, self.accept_ch_tx.clone(), self.ctx_done_ch.clone()));
        }
    }

// Handles one listener until httpListener.ctxDoneCh channel is closed.
    async fn accept_loop(listener: Arc<tokio::net::TcpListener>, accept_ch: mpsc::Sender<AcceptResult>, ctx_done_ch: CancellationToken) {
        loop {
            // conn, err := ln.Accept()
            // NOTE: Go unblocks Accept() by closing the listener; here we also select on ctx done.
            let accepted = tokio::select! {
                result = listener.accept() => result,
                _ = ctx_done_ch.cancelled() => return,
            };
            tokio::select! {
                _ = accept_ch.send(AcceptResult::of(accepted)) => {}
                _ = ctx_done_ch.cancelled() => return,
            }
        }
    }

// Accept - reads from httpListener.acceptCh for one of previously accepted TCP connection and returns the same.
    // AcceptConn - Accept plus the connection's addresses and its deadline handle (net.Conn.RemoteAddr/LocalAddr and
    // the *DeadlineConn the server's ConnState callback receives).
    pub async fn accept_conn(&self) -> Result<AcceptedConn> {
        let mut receiver = self.accept_ch.lock().await;
        tokio::select! {
            result = receiver.recv() => {
                let result = match result {
                    Some(result) => result,
                    None => return Err(anyhow!("invalid argument")),
                };
                if let Some(error) = result.err {
                    return Err(error);
                }
                let connection = IdleConn::new(result.conn.unwrap(), self.opts.idle_timeout, self.opts.idle_timeout);
                // Server.Init switches to rolling reads only after HTTP/1 headers are read.
                connection.set_read_deadline_strict(true);
                let idle = connection.handle();
                return Ok(AcceptedConn { conn: Box::new(connection) as Conn, remote: result.remote, local: result.local, idle });
            }
            _ = self.ctx_done_ch.cancelled() => {}
        }
        Err(anyhow!("invalid argument")) // syscall.EINVAL
    }

// Close - closes underneath all TCP listeners.
    pub fn close(&self) -> Result<()> {
        self.ctx_canceler.cancel();

        // for i := range listener.listeners { listener.listeners[i].Close() }
        // tokio TcpListener has no explicit Close: the accept tasks exit on ctx cancel and drop their Arc, and the
        // Arcs held here go now, so the sockets are really closed and new connections are refused.
        self.listeners.lock().clear();

        Ok(())
    }

// Addr - net.Listener interface compatible method returns net.Addr.  In case of multiple TCP listeners, it returns '0.0.0.0' as IP address.
    pub fn addr(&self) -> std::net::SocketAddr {
        let address = self.addrs[0];
        if self.addrs.len() == 1 {
            return address;
        }

        // if tcpAddr, ok := addr.(*net.TCPAddr); ok {
        std::net::SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED), address.port())
        // panic("unknown address type on listener")
    }

// Addrs - returns all address information of TCP listeners.
    pub fn addrs(&self) -> Vec<std::net::SocketAddr> {
        self.addrs.clone()
    }
}
