//! PORT OF go-src/cmd/peer-s3-client.go (559 lines)

#![warn(unused_must_use)]

mod remote_peer_s3_client;
mod peer_offline_error;
mod heal_peer;

pub use remote_peer_s3_client::RemotePeerS3Client;
pub use peer_offline_error::PeerOfflineError;
pub(crate) use heal_peer::heal_bucket_peer_mss;
pub use heal_peer::new_peer_s3_client;
pub use s3lite_ports::ports::cluster::PeerS3Client;
