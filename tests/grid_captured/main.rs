//! Grid payloads CAPTURED from a live the reference node pair (DOS-83 mixed cluster).
//!
//! tests/fixtures/reference_oracle/grid_reference_payloads.json holds the request / response / stream payloads of every grid
//! handler seen on the wire between two reference nodes of a 2 x 2 drive erasure set: `.check/mixed_docker/wsdump.py <pcap>
//! --fixtures=...` decodes a tcpdump of node1 (scripts/mixed_cluster_smoke.sh --capture, reference,reference) into
//! websocket frames and grid messages and keeps up to a few distinct payloads per handler. For every payload the Rust type the
//! handler is registered with must decode it completely, and encode it back to the SAME bytes (map entries compared as a set: the
//! reference writes maps in random order; JSON payloads compared as JSON values).

mod constants;
mod canon_sized;
mod check;
mod tally;

