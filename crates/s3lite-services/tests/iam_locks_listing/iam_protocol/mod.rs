//! The IAM revision protocol between sites: which deletions a site remembers and how they are described to a peer, how
//! the items of a peer are applied here, and what the status of a site says.

pub(crate) mod names_peer;
mod edges;
mod completed_stored;

