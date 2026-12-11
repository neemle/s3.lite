use super::*;
use crate::testkit::{fresh_app, Environment, TempDir};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

mod signal_names;
mod signal_stops;
use signal_names::{RecordedStop, process_stop, restarted};
