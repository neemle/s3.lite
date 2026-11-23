//! Cluster/peer ports. Replace Go `peerS3Client` interface (cmd/peer-s3-client.go).
//! `peerRESTClient` (cmd/peer-rest-client.go) and the notification system are still concrete structs, re-exported for now.
pub use s3lite_ports::ports::cluster::PeerS3Client;
pub use crate::cmd::PeerRESTClient as PeerClient;
