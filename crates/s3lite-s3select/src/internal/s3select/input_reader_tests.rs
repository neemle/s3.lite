use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};

use super::{RecordReader, as_select_error, csv, json as json_records, sql};
use crate::internal::ioutil::IoCloser;
use crate::prelude::Result;

mod input_reader_headers;
mod input_reader_json_lines;
pub(super) use input_reader_headers::{input, next};
pub(super) use input_reader_json_lines::{ObjectReadFailure};
