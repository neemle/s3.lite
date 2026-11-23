//! Listings of a node with several pools: the answers to the probes of some clients, the pages, the versions and the open
//! uploads.

mod constants;
mod an_that;
mod upload_that;

use constants::{DAY, HADOOP};
use an_that::{as_client, list, names, open_upload, uploads_of};
