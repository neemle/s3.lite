//! A broker or nsqd that announces a huge response frame gets an error, not a buffer of that size.
//!
//! The NSQ client reads `[length][payload]` frames. The length is the server's claim: it used to size
//! `vec![0; length]` before a single payload byte arrived (4 GiB). The Kafka client is `rskafka` (the same check is
//! tested in `s3lite-kafka`).
use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

/// A one-shot fake server: accepts one connection, lets `serve` talk to it, returns its address.
fn fake_server(serve: impl FnOnce(std::net::TcpStream) + Send + 'static) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        if let Ok((s, _)) = l.accept() {
            serve(s);
        }
    });
    address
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
            out.extend(std::iter::repeat_n(b'x', sent));
            let _ = s.write_all(&out);
            thread::sleep(Duration::from_millis(300));
        })
    }

    fn publish(address: String) -> anyhow::Result<()> {
        NSQProducer::new_producer(&address, &NSQConfig::default())?.publish("t", b"hello")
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
