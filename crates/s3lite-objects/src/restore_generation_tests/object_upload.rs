use super::*;
use crate::internal::hash;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_time::Timestamp;
use s3lite_types::reloc::readers::{PutObjReader, new_put_obj_reader};
use std::io::Cursor;
use tokio::io::AsyncReadExt;

pub(super) const ETAG: &str = "5d41402abc4b2a76b9719d911017c592";

pub(crate) fn hello_body() -> PutObjReader {
    let data = b"hello";
    let reader = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(data)))),
        hash::Options {
            md5_hex: ETAG.into(),
            size: data.len() as i64,
            actual_size: data.len() as i64,
            ..Default::default()
        },
    )
    .unwrap();
    new_put_obj_reader(Arc::new(reader))
}

fn block_body(data: Vec<u8>, promised: i64) -> PutObjReader {
    let reader = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(data)))),
        hash::Options {
            size: promised,
            actual_size: promised,
            ..Default::default()
        },
    )
    .unwrap();
    new_put_obj_reader(Arc::new(reader))
}

mod metacache_block_tests;
mod object_metacache_tests;
