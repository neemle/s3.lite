//! Behaviour of the hand written logic of the vocabulary types: the IAM store paths and documents, the revision index.

mod its_revision;
mod restore_request;
mod constants;
mod replication_logic;
mod xl_meta_logic;
mod erasure_logic;

use constants::{USER_PATH};
