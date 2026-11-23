//! The IAM revision protocol between sites: which deletions a site remembers and how they are described to a peer, how
//! the items of a peer are applied here, and what the status of a site says.

mod names_peer;
mod completed_stored;

use names_peer::{later, names, sender_item};
