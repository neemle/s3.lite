//! A broker or nsqd that announces a huge response frame gets an error, not a buffer of that size.
//!
//! The Kafka and NSQ clients read `[length][payload]` frames. The length is the server's claim: it used to size
//! `vec![0; length]` before a single payload byte arrived (up to 100 MiB for Kafka, 4 GiB for NSQ).
use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

/// A one-shot fake server: accepts one connection, lets `serve` talk to it, returns its address.
fn fake_server(serve: impl FnOnce(std::net::TcpStream) + Send + 'static) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        if let Ok((s, _)) = l.accept() {
            serve(s);
        }
    });
    addr
}

#[cfg(feature = "kafka")]
mod kafka {
    use super::*;
    use s3lite_notify::internal::event::target::{KafkaWireClient, SaramaConfig, MAX_RESPONSE_LEN};

    fn config() -> SaramaConfig {
        let mut cfg = SaramaConfig::default();
        cfg.Net.ReadTimeout = Duration::from_secs(3);
        cfg
    }

    /// Answers the first request with a frame header announcing `len` bytes and then `sent` bytes of payload.
    fn broker(len: i32, sent: usize) -> String {
        fake_server(move |mut s| {
            let mut l = [0u8; 4];
            s.read_exact(&mut l).unwrap();
            let mut req = vec![0u8; i32::from_be_bytes(l) as usize];
            s.read_exact(&mut req).unwrap();
            let mut out = len.to_be_bytes().to_vec();
            out.extend(std::iter::repeat(0u8).take(sent));
            let _ = s.write_all(&out);
            thread::sleep(Duration::from_millis(300));
        })
    }

    fn connect_err(addr: String) -> String {
        match KafkaWireClient::connect(&[addr], &config()) {
            Ok(_) => panic!("a hostile broker answer was accepted"),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn a_response_frame_over_the_cap_is_refused_at_once() {
        for len in [MAX_RESPONSE_LEN + 1, i32::MAX, 100 << 20] {
            let err = connect_err(broker(len, 0));
            assert!(err.contains("invalid response length"), "{len}: {err}");
        }
    }

    #[test]
    fn a_frame_that_promises_more_than_it_delivers_is_an_eof_error() {
        let err = connect_err(broker(MAX_RESPONSE_LEN - 1, 8));
        assert!(!err.contains("invalid response length"), "{err}");
    }
}

#[cfg(feature = "nsq")]
mod nsq {
    use super::*;
    use s3lite_notify::internal::event::target::{NSQConfig, NSQProducer, MAX_RESPONSE_FRAME};

    /// An nsqd that answers the first PUB with a frame header of `size` bytes and then `sent` bytes.
    fn nsqd(size: u32, sent: usize) -> String {
        fake_server(move |mut s| {
            let mut magic = [0u8; 4];
            s.read_exact(&mut magic).unwrap();
            let mut cmd = Vec::new();
            let mut b = [0u8; 1];
            while b[0] != b'\n' {
                s.read_exact(&mut b).unwrap();
                cmd.push(b[0]);
            }
            let mut l = [0u8; 4];
            s.read_exact(&mut l).unwrap();
            let mut body = vec![0u8; u32::from_be_bytes(l) as usize];
            s.read_exact(&mut body).unwrap();
            let mut out = size.to_be_bytes().to_vec();
            out.extend_from_slice(&0u32.to_be_bytes());
            out.extend(std::iter::repeat(b'x').take(sent));
            let _ = s.write_all(&out);
            thread::sleep(Duration::from_millis(300));
        })
    }

    fn publish(addr: String) -> anyhow::Result<()> {
        NSQProducer::NewProducer(&addr, &NSQConfig::default())?.Publish("t", b"hello")
    }

    #[test]
    fn a_frame_size_over_the_cap_is_refused_at_once() {
        for size in [MAX_RESPONSE_FRAME as u32 + 5, u32::MAX, 1 << 31] {
            let err = publish(nsqd(size, 0)).unwrap_err();
            let io = err.downcast_ref::<std::io::Error>().expect("an io error");
            assert_eq!(io.kind(), std::io::ErrorKind::InvalidData, "{size}: {err}");
        }
    }

    #[test]
    fn a_legitimate_ok_answer_still_publishes() {
        // frame: size = 4 (frame type) + 2 (payload "OK"), type 0 = response
        publish(nsqd(6, 2)).unwrap();
    }
}
