//! The client calls the other test files do not reach: bucket listings and settings, retention, removal, the low level
//! multipart, copy and listing primitives, uploads of unknown size, version listings.

mod reads_object;
mod uploads_size;

use reads_object::{collect};
