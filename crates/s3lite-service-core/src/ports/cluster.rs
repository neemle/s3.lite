//! Cluster/peer ports. Replace Go `peerS3Client` interface (cmd/peer-s3-client.go).
//! `peerRESTClient` (cmd/peer-rest-client.go) and `NotificationSys` are still concrete structs, re-exported for now.
pub use crate::cmd::PeerS3Client as PeerS3Client;
pub use s3lite_rpc_client::cmd::PeerRESTClient;
pub use crate::cmd::NotificationSys;
