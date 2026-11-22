//! Cluster/peer ports. Replace Go `peerS3Client` interface (cmd/peer-s3-client.go).
//! `peerRESTClient` (cmd/peer-rest-client.go) and `NotificationSys` are still concrete structs, re-exported for now.
pub use crate::cmd::PeerS3Client as PeerS3Client;
pub use crate::cmd::PeerRESTClient as PeerClient;
pub use crate::cmd::NotificationSys;
