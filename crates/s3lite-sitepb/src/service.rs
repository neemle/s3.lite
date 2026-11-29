//! The `Site` service: the token check of every call, then the call of the backend.
use crate::auth::{KEY_HEADER, TIME_HEADER, TOKEN_HEADER, now_nanos, skew_ok, verify};
use crate::backend::{Perm, SiteBackend};
use crate::pb::site_server::{Site, SiteServer};
use crate::pb::{
    BucketOpRequest, Chunk, Document, Empty, IamRevisionsReply, IamRevisionsRequest, InfoReply, JoinRequest, MetaInfoRequest,
    NetPerfReply, NetPerfRequest, PeerInfo, RemoveRequest, StateRequest,
};
use std::sync::Arc;
use tonic::{Request, Response, Status};

/// The path prefix of the service: the surface that serves it claims the requests under it.
pub const SERVICE_PREFIX: &str = "/s3lite.site.v1.Site/";

/// The largest message either side accepts (IAM batches and bucket metadata documents are larger than the 4 MiB default).
pub(crate) const MAX_MESSAGE: usize = 64 << 20;

/// The routes of the service over `backend`, to be mounted on the server under [`SERVICE_PREFIX`].
pub fn routes<B: SiteBackend>(backend: B) -> tonic::service::Routes {
    let service = SiteServer::new(SiteService { backend: Arc::new(backend) }).max_decoding_message_size(MAX_MESSAGE).max_encoding_message_size(MAX_MESSAGE);
    tonic::service::Routes::new(service)
}

struct SiteService<B> {
    backend: Arc<B>,
}

impl<B: SiteBackend> SiteService<B> {
    /// Checks the token of the call to `method` against the secret key of the account it names.
    async fn guard<T>(&self, req: &Request<T>, method: &str, perm: Perm) -> Result<(), Status> {
        let md = req.metadata();
        let text = |name: &str| md.get(name).and_then(|header| header.to_str().ok()).ok_or_else(|| Status::unauthenticated(format!("missing {name}")));
        let (key, time, token) = (text(KEY_HEADER)?, text(TIME_HEADER)?, text(TOKEN_HEADER)?);
        let time: i64 = time.parse().map_err(|_| Status::unauthenticated("bad request time"))?;
        if !skew_ok(time, now_nanos()) {
            return Err(Status::unauthenticated("the time of the call is too far from the time of this site"));
        }
        let secret = self.backend.secret_of(key, perm).await.ok_or_else(|| Status::unauthenticated("unknown account or no permission"))?;
        if !verify(&secret, &format!("{SERVICE_PREFIX}{method}"), time, token) {
            return Err(Status::unauthenticated("bad token"));
        }
        Ok(())
    }
}

/// The service impl: for each method the guard, then the backend call whose `()` result becomes an empty reply. (One macro
/// for the whole impl, so that the async_trait attribute sees the methods.)
macro_rules! site_service {
    ($($name:ident, $method:literal, $perm:expr, $req:ty => $reply:ty;)*) => {
        #[tonic::async_trait]
        impl<B: SiteBackend> Site for SiteService<B> {
            $(
                async fn $name(&self, req: Request<$req>) -> Result<Response<$reply>, Status> {
                    self.guard(&req, $method, $perm).await?;
                    Ok(Response::new(self.backend.$name(req.into_inner()).await?.into()))
                }
            )*

            async fn dev_null(&self, req: Request<tonic::Streaming<Chunk>>) -> Result<Response<Empty>, Status> {
                self.guard(&req, "DevNull", Perm::Operation).await?;
                self.backend.dev_null(req.into_inner()).await?;
                Ok(Response::new(Empty {}))
            }
        }
    };
}

/// The backend calls without a result of their own answer with an empty message.
impl From<()> for Empty {
    fn from((): ()) -> Empty {
        Empty {}
    }
}

site_service! {
    info, "Info", Perm::ServerInfo, Empty => InfoReply;
    join, "Join", Perm::Add, JoinRequest => Empty;
    edit_peer, "EditPeer", Perm::Add, PeerInfo => Empty;
    remove_peer, "RemovePeer", Perm::Remove, RemoveRequest => Empty;
    edit_state, "EditState", Perm::Operation, StateRequest => Empty;
    meta_info, "MetaInfo", Perm::Info, MetaInfoRequest => Document;
    replicate_iam_item, "ReplicateIamItem", Perm::Operation, Document => Empty;
    iam_revisions, "IamRevisions", Perm::Operation, IamRevisionsRequest => IamRevisionsReply;
    bucket_op, "BucketOp", Perm::Operation, BucketOpRequest => Empty;
    replicate_bucket_meta, "ReplicateBucketMeta", Perm::Operation, Document => Empty;
    idp_settings, "IdpSettings", Perm::Add, Empty => Document;
    net_perf, "NetPerf", Perm::Operation, NetPerfRequest => NetPerfReply;
}

#[cfg(test)]
mod strict_unit_tests;
