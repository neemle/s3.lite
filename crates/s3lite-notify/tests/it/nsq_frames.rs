//! What the producer makes of the frames a server answers a publish with.
use crate::common::{clean, ev};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_notify::internal::event::target::{self, NSQArgs};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::sync::Arc;

fn frame(frame_type: u32, data: &[u8]) -> Vec<u8> {
    let mut frame = ((data.len() + 4) as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(&frame_type.to_be_bytes());
    frame.extend_from_slice(data);
    frame
}

fn read_until(connection: &mut TcpStream, suffix: &[u8]) -> Option<()> {
    let mut seen = Vec::new();
    let mut byte = [0u8; 1];
    while !seen.ends_with(suffix) {
        connection.read_exact(&mut byte).ok()?;
        seen.push(byte[0]);
    }
    Some(())
}

/// Answers the publish with `answer`, closes its side and reports the line the producer sends back, if any.
fn serve(mut connection: TcpStream, answer: &[u8], replies: &mpsc::Sender<Vec<u8>>) -> Option<()> {
    read_until(&mut connection, b"PUB events\n")?;
    let mut length = [0u8; 4];
    connection.read_exact(&mut length).ok()?;
    let mut body = vec![0u8; u32::from_be_bytes(length) as usize];
    connection.read_exact(&mut body).ok()?;
    connection.write_all(answer).ok()?;
    connection.shutdown(std::net::Shutdown::Write).ok()?;
    let mut rest = Vec::new();
    connection.read_to_end(&mut rest).ok()?;
    replies.send(rest).ok()
}

/// The outcome of one publish and what the producer wrote after the server had answered it with `answer`.
fn publish_answered(answer: Vec<u8>) -> (Result<(), String>, Vec<u8>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let nsqd_address = xnet::parse_host(&listener.local_addr().unwrap().to_string()).unwrap();
    let (replies, received) = mpsc::channel();
    std::thread::spawn(move || {
        for connection in listener.incoming().flatten() {
            serve(connection, &answer, &replies);
        }
    });
    let args = NSQArgs { enable: true, nsqd_address, topic: "events".to_string(), ..Default::default() };
    let target = target::new_nsq_target("frames", args, Arc::new(|_ctx, _err, _id, _kind| {})).unwrap();
    let outcome = target.save(ev("photos", "cat.png")).map_err(|error| error.to_string());
    target.close().unwrap();
    let rest = received.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
    (outcome, rest)
}

#[test]
fn a_heartbeat_is_answered_and_the_reply_after_it_counts() {
    let _e = clean();
    let mut answer = frame(0, b"_heartbeat_");
    answer.extend(frame(0, b"OK"));
    let (outcome, rest) = publish_answered(answer);
    assert_eq!(outcome, Ok(()));
    assert!(rest.starts_with(b"NOP\n"), "{rest:?}");
}

#[test]
fn a_frame_that_cannot_be_right_is_an_error() {
    let _e = clean();
    let (outcome, _) = publish_answered(2_u32.to_be_bytes().to_vec());
    assert_eq!(outcome, Err("nsq: response frame too small".to_string()));
    let (outcome, _) = publish_answered((17_u32 << 20).to_be_bytes().to_vec());
    assert_eq!(outcome, Err("nsq: response frame too large".to_string()));
}

#[test]
fn an_answer_that_ends_in_the_middle_is_an_error() {
    let _e = clean();
    for cut in [2, 6, 9] {
        let (outcome, _) = publish_answered(frame(0, b"OK")[..cut].to_vec());
        assert!(outcome.is_err(), "cut after {cut} bytes");
    }
}
