//! A broker that announces a huge response frame gets an error, not a buffer of that size (the Kafka client of the notify
//! target had this check by hand; `rskafka` has it behind `max_message_size`, set to `MAX_RESPONSE_LEN`).
use s3lite_kafka::{KafkaConfig, Producer, MAX_RESPONSE_LEN};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Answers the first request with a frame header announcing `len` bytes and `sent` bytes of payload, then hangs up.
async fn broker(len: i32, sent: usize) -> String {
    let tcp_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = tcp_listener.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        let Ok((mut socket, _)) = tcp_listener.accept().await else { return };
        let mut n = [0u8; 4];
        if socket.read_exact(&mut n).await.is_err() {
            return;
        }
        let mut request = vec![0u8; i32::from_be_bytes(n) as usize];
        let _ = socket.read_exact(&mut request).await;
        let mut out = len.to_be_bytes().to_vec();
        out.extend(std::iter::repeat_n(0u8, sent));
        let _ = socket.write_all(&out).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
    });
    address
}

#[tokio::test]
async fn a_response_frame_over_the_cap_is_an_error() {
    for len in [MAX_RESPONSE_LEN as i32 + 1, i32::MAX, 100 << 20] {
        let mut config = KafkaConfig::new(vec![broker(len, 0).await]);
        config.deadline = Duration::from_secs(3);
        let test_timeout = tokio::time::timeout(Duration::from_secs(20), Producer::connect(&config)).await.expect("no hang");
        assert!(test_timeout.is_err(), "a hostile broker answer ({len} bytes announced) was accepted");
    }
}

#[tokio::test]
async fn a_frame_that_promises_more_than_it_delivers_is_an_error() {
    let mut config = KafkaConfig::new(vec![broker(MAX_RESPONSE_LEN as i32 - 1, 8).await]);
    config.deadline = Duration::from_secs(3);
    let test_timeout = tokio::time::timeout(Duration::from_secs(20), Producer::connect(&config)).await.expect("no hang");
    assert!(test_timeout.is_err());
}
