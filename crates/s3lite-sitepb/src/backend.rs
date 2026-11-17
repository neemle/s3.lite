//! What a site does when another site calls it.
use crate::pb::{
    BucketOpRequest, Chunk, Document, Empty, IamRevisionsReply, IamRevisionsRequest, InfoReply, JoinRequest, MetaInfoRequest, NetPerfReply,
    NetPerfRequest, PeerInfo, RemoveRequest, StateRequest,
};
use tonic::Status;

/// The permission a caller needs for a call (the admin actions of site replication).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Perm {
    /// Read the server info (the identity check).
    ServerInfo,
    /// Add or edit sites.
    Add,
    /// Operate: replicate items, buckets, speed tests.
    Operation,
    /// Remove sites.
    Remove,
    /// Read the replication info.
    Info,
}

/// The calls of the `Site` service. Errors become the status of the reply.
#[async_trait::async_trait]
pub trait SiteBackend: Send + Sync + 'static {
    /// The secret key of the account `access_key` when it exists and may use `perm`; None otherwise.
    async fn secret_of(&self, access_key: &str, perm: Perm) -> Option<String>;
    async fn info(&self, req: Empty) -> Result<InfoReply, Status>;
    async fn join(&self, req: JoinRequest) -> Result<(), Status>;
    async fn edit_peer(&self, req: PeerInfo) -> Result<(), Status>;
    async fn remove_peer(&self, req: RemoveRequest) -> Result<(), Status>;
    async fn edit_state(&self, req: StateRequest) -> Result<(), Status>;
    async fn meta_info(&self, req: MetaInfoRequest) -> Result<Document, Status>;
    async fn replicate_iam_item(&self, doc: Document) -> Result<(), Status>;
    async fn iam_revisions(&self, req: IamRevisionsRequest) -> Result<IamRevisionsReply, Status>;
    async fn bucket_op(&self, req: BucketOpRequest) -> Result<(), Status>;
    async fn replicate_bucket_meta(&self, doc: Document) -> Result<(), Status>;
    async fn idp_settings(&self, req: Empty) -> Result<Document, Status>;
    async fn net_perf(&self, req: NetPerfRequest) -> Result<NetPerfReply, Status>;
    /// Counts and discards the chunks until the caller ends the stream.
    async fn dev_null(&self, body: tonic::Streaming<Chunk>) -> Result<(), Status>;
}
