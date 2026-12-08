//! Cluster/peer ports. Replace `peerS3Client` interface. `peerRESTClient` and the notification system are still concrete
//! structs, re-exported for now.
pub use s3lite_ports::ports::cluster::PeerS3Client;
pub use s3lite_rpc_client::cmd::peer_rest_client::PeerRESTClient as PeerClient;
