//! Contract tests of the items relocated into `reloc` by W3 phase 1 (readers, local host helpers), through the public API.
use s3lite_gostd::vendor::context::Background;
use s3lite_gostd::vendor::io;
use s3lite_hash::internal::hash;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::hostnet;
use s3lite_types::reloc::readers::{GetObjectReader, NewPutObjReader};
use std::sync::{Arc, Mutex};

struct Empty;

#[async_trait::async_trait]
impl io::Reader for Empty {
    async fn Read(&mut self, _p: &mut [u8]) -> anyhow::Result<usize> {
        Ok(0)
    }
}

struct Fixed(Vec<u8>);

#[async_trait::async_trait]
impl io::Reader for Fixed {
    async fn Read(&mut self, p: &mut [u8]) -> anyhow::Result<usize> {
        let n = p.len().min(self.0.len());
        p[..n].copy_from_slice(&self.0[..n]);
        self.0.drain(..n);
        Ok(n)
    }
}

fn reader_with(oi: ObjectInfo, r: Box<dyn io::Reader>) -> GetObjectReader {
    GetObjectReader { Reader: r, ObjInfo: oi, cleanUpFns: Vec::new(), once: std::sync::Once::new() }
}

#[test]
fn close_runs_cleanups_in_reverse_order_exactly_once() {
    let log = Arc::new(Mutex::new(Vec::<u8>::new()));
    let mut r = reader_with(ObjectInfo { Name: "info".into(), ..Default::default() }, Box::new(Empty));
    let fns: Vec<Box<dyn FnOnce() + Send>> = (1..=3u8)
        .map(|i| {
            let log = log.clone();
            Box::new(move || log.lock().unwrap().push(i)) as Box<dyn FnOnce() + Send>
        })
        .collect();
    r.WithCleanupFuncs(fns);
    r.Close().unwrap();
    r.Close().unwrap();
    assert_eq!(*log.lock().unwrap(), vec![3, 2, 1]);
}

#[test]
fn get_object_reader_reads_through_to_the_inner_reader() {
    let mut r = reader_with(ObjectInfo::default(), Box::new(Fixed(b"hello".to_vec())));
    let mut buf = [0u8; 8];
    let n = s3lite_rt::block_on(io::Reader::Read(&mut r, &mut buf)).unwrap();
    assert_eq!(&buf[..n], b"hello");
}

#[test]
fn put_obj_reader_size_and_unsealed_md5_of_a_plain_stream() {
    let data = b"abc".to_vec();
    let hr = hash::NewReader(&Background(), Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(data.clone())))), 3, "", "", 3).unwrap();
    let p = NewPutObjReader(Arc::new(hr));
    assert_eq!(p.Size(), 3);
    assert!(p.contentChecksum().is_none(), "no checksum requested, none reported");
    // Nothing has been read yet, so the running MD5 is that of the empty stream and no "-1" suffix is appended.
    assert_eq!(p.MD5CurrentHexString(), "d41d8cd98f00b204e9800998ecf8427e");
}

#[test]
fn must_split_host_port_splits_name_and_port() {
    assert_eq!(hostnet::mustSplitHostPort("example.com:9000"), ("example.com".to_string(), "9000".to_string()));
    assert_eq!(hostnet::mustSplitHostPort(":9000"), ("".to_string(), "9000".to_string()));
}

#[test]
fn loopback_is_local_and_port_must_match() {
    assert!(hostnet::isLocalHost("127.0.0.1", "", "9000").unwrap());
    assert!(hostnet::isLocalHost("127.0.0.1", "9000", "9000").unwrap());
    assert!(!hostnet::isLocalHost("127.0.0.1", "9001", "9000").unwrap());
}

#[test]
fn check_local_server_addr_accepts_wildcard_and_rejects_garbage() {
    hostnet::CheckLocalServerAddr(":9000").unwrap();
    hostnet::CheckLocalServerAddr("0.0.0.0:9000").unwrap();
    assert!(hostnet::CheckLocalServerAddr("not an address").is_err());
}
