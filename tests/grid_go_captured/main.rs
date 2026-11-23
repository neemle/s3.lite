//! Grid payloads CAPTURED from a live Go node pair (DOS-83 mixed cluster).
//!
//! tests/fixtures/go_oracle/grid_go_payloads.json holds the request / response / stream payloads of every grid handler
//! seen on the wire between two Go (go-src build) nodes of a 2 x 2 drive erasure set: `.check/mixed_docker/wsdump.py
//! <pcap> --fixtures=...` decodes a tcpdump of node1 (scripts/mixed_cluster_smoke.sh --capture, Go,Go) into websocket
//! frames and grid messages and keeps up to a few distinct payloads per handler.
//! For every payload the Rust type the handler is registered with must decode it completely, and encode it back to the
//! SAME bytes (map entries compared as a set: Go writes maps in random order; JSON payloads compared as JSON values).

mod constants;
mod canon_sized;
mod check;
mod tally;

use constants::{FIXTURES};
use canon_sized::{table};
use check::{Check};
use tally::{Tally};
