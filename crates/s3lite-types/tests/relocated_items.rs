//! Contract tests of the items relocated into `reloc` by W3 phase 1 (readers, local host helpers), through the public API.
use s3lite_ctx::Ctx;
use s3lite_hash::internal::hash;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::hostnet;
use s3lite_types::reloc::readers::{GetObjectReader, new_put_obj_reader};
use std::sync::{Arc, Mutex};

fn reader_with(oi: ObjectInfo, r: Box<dyn tokio::io::AsyncRead + Send + Unpin>) -> GetObjectReader {
    GetObjectReader { reader: r, obj_info: oi, clean_up_fns: Vec::new(), once: std::sync::Once::new() }
}

#[test]
fn close_runs_cleanups_in_reverse_order_exactly_once() {
    let log = Arc::new(Mutex::new(Vec::<u8>::new()));
    let mut r = reader_with(ObjectInfo { name: "info".into(), ..Default::default() }, Box::new(tokio::io::empty()));
    let fns: Vec<Box<dyn FnOnce() + Send>> = (1..=3u8)
        .map(|i| {
            let log = log.clone();
            Box::new(move || log.lock().unwrap().push(i)) as Box<dyn FnOnce() + Send>
        })
        .collect();
    r.with_cleanup_funcs(fns);
    r.close().unwrap();
    r.close().unwrap();
    assert_eq!(*log.lock().unwrap(), vec![3, 2, 1]);
}

#[test]
fn get_object_reader_reads_through_to_the_inner_reader() {
    let mut r = reader_with(ObjectInfo::default(), Box::new(std::io::Cursor::new(b"hello".to_vec())));
    let mut buffer = [0u8; 8];
    let n = s3lite_rt::block_on(tokio::io::AsyncReadExt::read(&mut r, &mut buffer)).unwrap();
    assert_eq!(&buffer[..n], b"hello");
}

#[test]
fn put_obj_reader_size_and_unsealed_md5_of_a_plain_stream() {
    let data = b"abc".to_vec();
    let hr = hash::new_reader(&Ctx::background(), Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(data)))), hash::Options { size: 3, actual_size: 3, ..Default::default() }).unwrap();
    let p = new_put_obj_reader(Arc::new(hr));
    assert_eq!(p.size(), 3);
    assert!(p.content_checksum().is_none(), "no checksum requested, none reported");
    // Nothing has been read yet, so the running MD5 is that of the empty stream and no "-1" suffix is appended.
    assert_eq!(p.md5_current_hex_string(), "d41d8cd98f00b204e9800998ecf8427e");
}

#[test]
fn must_split_host_port_splits_name_and_port() {
    assert_eq!(hostnet::must_split_host_port("example.com:9000"), ("example.com".to_string(), "9000".to_string()));
    assert_eq!(hostnet::must_split_host_port(":9000"), (String::new(), "9000".to_string()));
}

#[test]
fn loopback_is_local_and_port_must_match() {
    assert!(hostnet::is_local_host("127.0.0.1", "", "9000").unwrap());
    assert!(hostnet::is_local_host("127.0.0.1", "9000", "9000").unwrap());
    assert!(!hostnet::is_local_host("127.0.0.1", "9001", "9000").unwrap());
}

#[test]
fn check_local_server_addr_accepts_wildcard_and_rejects_garbage() {
    hostnet::check_local_server_addr(":9000").unwrap();
    hostnet::check_local_server_addr("0.0.0.0:9000").unwrap();
    assert!(hostnet::check_local_server_addr("not an address").is_err());
}

#[test]
fn get_host_ip_works_outside_any_tokio_runtime() {
    // A plain #[test] has no runtime: the lookup used to panic with "no reactor running" (tokio's lookup_host).
    let ips = hostnet::get_host_ip("localhost").expect("localhost resolves");
    assert!(ips.includes("127.0.0.1") || ips.includes("::1"), "{ips:?}");
    assert!(hostnet::get_host_ip("no-such-host.invalid").is_err());
}
