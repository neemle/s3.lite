//! Sites of a site replication setup in one test process. Every [`SiteNode`] is a [`TestServer`] (own drives, object layer and
//! `AppState`) with a loopback listener that serves what a peer calls in production: the site RPC (gRPC, the backend of
//! `s3lite-services`, optionally behind a fault decorator) and the few S3 calls site replication makes of a peer (ListBuckets,
//! HeadBucket, GetBucketVersioning, the liveness probe), answered from the object layer of the site.

mod faults;
mod faulty_backend;
mod body;
mod answer_object;
mod scratch;
mod site_node;

pub use faults::Faults;
pub use answer_object::two_sites;
pub use site_node::SiteNode;

use faulty_backend::{FaultyBackend};
use body::{Body};
use answer_object::{accept_peers};
use scratch::{Scratch};
