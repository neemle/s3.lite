use super::object_upload::{ETAG, hello_body};
use super::*;
use crate::internal::hash;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_types::reloc::readers::new_put_obj_reader;
use std::io::Cursor;
use std::sync::Mutex;
use tokio::io::AsyncReadExt;

fn capture_repairs(set: &ErasureObjects) -> Arc<Mutex<Vec<PartialOperation>>> {
    let repairs = Arc::new(Mutex::new(Vec::new()));
    set.deps.heal.mrf_partial_op_hook.store(Some(Arc::new(Box::new({
        let repairs = repairs.clone();
        move |operation| repairs.lock().unwrap().push(operation)
    }))));
    repairs
}

mod upload_checksum_tests;
mod upload_parity_tests;
mod empty_upload_tests;
