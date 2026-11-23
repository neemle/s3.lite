use parking_lot::Mutex as PMutex;
use crate::internal::s3select::jstream::errors::{DecoderError, ERR_MAX_DEPTH, ERR_SYNTAX, ERR_UNEXPECTED_EOF};
use crate::internal::s3select::jstream::scanner::{Scanner, new_scanner};
use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::internal::s3select::jstream::scratch::Scratch;
use std::io::Read;
use crossbeam_channel::{Receiver, Sender, bounded};
use std::sync::atomic::Ordering;

// what `any` decodes: the value and the error if there is one
pub(super) type AnyValue = (serde_json::Value, Option<Error>);
