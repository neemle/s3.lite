//! The webhook target against an in-process HTTP server: request shape, authorization header forms, status handling,
//! offline detection, address defaults and the persistent queue (save while offline, replay, send from store).

mod target_an;
mod target_https;
mod constants;

use target_an::{args, quiet, target_for};
use target_https::{target_with_store_and_limit};
use constants::{CERTIFICATE_AUTHORITY, CLIENT_CERTIFICATE, CLIENT_KEY};
