use s3lite_types::cmd::*;
use std::sync::{Arc, Mutex};

pub(super) type Verdict = Arc<Mutex<Option<StorageError>>>;
