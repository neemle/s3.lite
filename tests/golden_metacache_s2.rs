//! The persisted listing stream (cmd/metacache-stream.go) is an S2 stream of msgp elements. This reads the
//! Go-written golden stream (go-src/cmd/testdata/metacache.s2), rewrites it with the Rust writer and checks
//! that the Rust output is a real S2 stream (S2sTwO identifier, readable again entry for entry).
mod golden_common;

use golden_common::{read, testdata};
use s3lite_metacache::cmd::*;
use s3lite_s2 as s2;

fn read_all(bytes: Vec<u8>) -> Vec<(String, Vec<u8>)> {
    let mut metacache_reader = new_metacache_reader(Box::new(std::io::Cursor::new(bytes)));
    let mut out = Vec::new();
    loop {
        match metacache_reader.next() {
            Ok(error) => out.push((error.name.clone(), error.metadata.clone())),
            Err(error) => {
                assert!(format!("{:#}", error).contains("EOF"), "stream must end with EOF, got: {:#}", error);
                break;
            }
        }
    }
    out
}

#[test]
fn metacache_go_stream_reads_and_rust_rewrite_is_s2() {
    let go = read(&testdata("metacache.s2"));
    assert_eq!(&go[..10], b"\xff\x06\x00\x00S2sTwO", "Go writes the S2 stream identifier");
    let entries = read_all(go);
    assert!(entries.len() > 10, "only {} entries decoded from the Go stream", entries.len());
    assert!(entries.windows(2).all(|w| w[0].0 <= w[1].0), "stream is sorted");

    // rewrite with the Rust writer (block size as the walker uses: 128KiB)
    let rt = tokio::runtime::Runtime::new().unwrap();
    let sink = BytesBufferWriter::default();
    rt.block_on(async {
        let mut w = new_metacache_writer(Box::new(sink.clone()), 0);
        let objs: Vec<MetaCacheEntry> = entries.iter().map(|(n, metadata)| MetaCacheEntry { name: n.clone(), metadata: metadata.clone(), ..Default::default() }).collect();
        w.write(objs).await.expect("write");
        w.close().await.expect("close");
    });
    let out = sink.0.lock().unwrap().clone();
    assert_eq!(&out[..10], b"\xff\x06\x00\x00S2sTwO", "Rust must write S2, not Snappy framing");
    // the first decoded byte is the stream version (2) and the whole stream is plain S2
    let mut raw = Vec::new();
    std::io::Read::read_to_end(&mut s2::new_reader_sync(std::io::Cursor::new(out.clone())), &mut raw).unwrap();
    assert_eq!(raw[0], 2, "metacacheStreamVersion");
    assert_eq!(read_all(out), entries, "Rust rewrite reads back entry for entry");
}
