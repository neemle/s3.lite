//! The HTTP half of the storage REST server (the grid half is registered in `registerStorageRESTHandlers`): the
//! streaming calls (append, create, read file, verify, ...) as axum handlers. One wildcard route serves every drive;
//! the drive is part of the path (`/minio/storage/<drive path>/v63/<method>`).
use super::super::rest_kit::{RestReq, StorageErr, bytes_reply, empty_reply, keepalive_response, named};
use anyhow::anyhow;
use crate::cmd::peer_rest_server::reply;
use crate::cmd::storage_rest_read_plan::{ReadRange, reserve_read_file_buffer};
use crate::cmd::storage_rest_server::{
    CloseNotifier, DEFAULT_SKEW_TIME, MAX_APPEND_FILE_PREALLOC, StorageRESTServer,
    strconv_parse_bool, validate_storage_request_token,
};
use crate::cmd::storage_rest_server_guard::GuardedStorage;
use s3lite_config::internal::config::drive;
use s3lite_erasure::cmd::ReadAt;
use s3lite_hash::internal::hash;
use s3lite_kernel::domain::kernel::hostaddr::resolve;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::{FileSlice, FileSource, StorageAPI, StoragePath, VersionLoc};
use s3lite_rpc_client::cmd::storage_rest_client::{msgp_decode, msgp_decode_bytes, msgp_marshal};
use s3lite_rpc_proto::cmd::{
    AuthTokenError, STORAGE_REST_BITROT_ALGO, STORAGE_REST_BITROT_HASH, STORAGE_REST_DISK_ID,
    STORAGE_REST_FILE_PATH, STORAGE_REST_GLOB, STORAGE_REST_HEALING,
    STORAGE_REST_INCL_FREE_VERSIONS, STORAGE_REST_LENGTH, STORAGE_REST_METHOD_APPEND_FILE,
    STORAGE_REST_METHOD_CLEAN_ABANDONED, STORAGE_REST_METHOD_CREATE_FILE,
    STORAGE_REST_METHOD_DELETE_BULK, STORAGE_REST_METHOD_DELETE_VERSIONS,
    STORAGE_REST_METHOD_HEALTH, STORAGE_REST_METHOD_READ_FILE,
    STORAGE_REST_METHOD_READ_FILE_STREAM, STORAGE_REST_METHOD_READ_PARTS,
    STORAGE_REST_METHOD_READ_VERSION, STORAGE_REST_METHOD_READ_XL,
    STORAGE_REST_METHOD_STAT_INFO_FILE, STORAGE_REST_METHOD_VERIFY_FILE, STORAGE_REST_OFFSET,
    STORAGE_REST_ORIG_VOLUME, STORAGE_REST_TOTAL_VERSIONS, STORAGE_REST_VERSION_ID,
    STORAGE_REST_VOLUME,
};
use s3lite_services::cmd::{bearer_token, iam, read_parts};
use s3lite_types::cmd::{
    DeleteBulkReq, DeleteOptions, DeleteVersionsErrsResp, FileInfo, FileInfoVersions, ReadPartsReq,
    ReadPartsResp, meta_data_pool_put,
};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::cmd::subsys_log::storage_log_if;
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::prelude::Result;
use s3lite_types::reloc::erasure::{bitrot_algorithm_from_string, new_bitrot_verifier};
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_xl_storage::cmd::RenameMovePaths;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::pkg::net as xnet;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use axum::body::Body;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use chrono::{TimeZone, Utc};
use futures::TryStreamExt;
use s3lite_ctx::Ctx;
use futures::future::{BoxFuture, FutureExt};
use http::{Method, StatusCode};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

/// The most a request body that carries metadata (versions, paths) may have.
const MAX_META_BODY: usize = 256 << 20;

type Reply = std::result::Result<Response, StorageErr>;
type Handler = fn(Arc<StorageRESTServer>, RestReq) -> BoxFuture<'static, Reply>;

/// The drives of this node by their path prefix.
pub(crate) struct StorageHttp {
    pub servers: HashMap<String, Arc<StorageRESTServer>>,
}

/// The authentication of a storage REST request: a valid token of the root credentials and a time within the skew.
pub(crate) fn storage_request_validate(iam: &IamState, authorization: &str, peer_time: &str) -> Result<()> {
    let Some(token) = bearer_token(authorization) else {
        return Err(AuthTokenError::NoAuthToken.into());
    };
    validate_storage_request_token(iam, &token)?;
    let Ok(remote_nanos) = peer_time.parse::<i64>() else {
        return Err(AuthTokenError::MalformedAuth.into());
    };
    let skew = Utc.timestamp_nanos(remote_nanos).signed_duration_since(*utc_now()).abs();
    if skew.to_std().unwrap_or(Duration::MAX) > DEFAULT_SKEW_TIME {
        return Err(AuthTokenError::SkewedAuthTime.into());
    }
    Ok(())
}

fn validate_headers(iam: &IamState, rest_request: &RestReq) -> Result<()> {
    storage_request_validate(iam, rest_request.header("authorization"), rest_request.header("x-minio-time"))
}

impl StorageRESTServer {
    /// Authenticates the request and checks that the disk-id it carries is the disk behind this endpoint; the storage.
    fn valid(&self, rest_request: &RestReq) -> std::result::Result<GuardedStorage, StorageErr> {
        let Some(storage) = self.get_storage() else {
            return Err(StorageError::DiskNotFound.into());
        };
        validate_headers(&self.app.iam, rest_request)?;
        let disk_id = rest_request.form(STORAGE_REST_DISK_ID);
        // An empty disk-id is allowed: the peer might be coming up and trying to read or create format.json.
        if !disk_id.is_empty() && disk_id != storage.get_disk_id()? {
            return Err(StorageError::DiskStale.into());
        }
        Ok(storage)
    }

    async fn health(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        Ok(empty_reply())
    }

    async fn append_file(self: Arc<Self>, mut rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let (volume, file_path) = (rest_request.form(STORAGE_REST_VOLUME), rest_request.form(STORAGE_REST_FILE_PATH));
        let length = rest_request.content_length();
        if length < 0 {
            return Err(RequestError::InvalidArgument.into());
        }
        // The reservation follows the declared length only up to a bound (see maxAppendFilePrealloc): the declaration is
        // a header the caller writes.
        let mut body: Vec<u8> = Vec::with_capacity(length.min(MAX_APPEND_FILE_PREALLOC) as usize);
        let received = rest_request.body_reader().take(length as u64).read_to_end(&mut body).await?;
        if received as i64 != length {
            return Err(anyhow!("unexpected EOF").into());
        }
        storage.append_file(&rest_request.ctx, volume, file_path, body).await?;
        Ok(empty_reply())
    }

    async fn create_file(self: Arc<Self>, mut rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let (volume, file_path, origvolume) = (rest_request.form(STORAGE_REST_VOLUME), rest_request.form(STORAGE_REST_FILE_PATH), rest_request.form(STORAGE_REST_ORIG_VOLUME));
        let file_size = rest_request.form(STORAGE_REST_LENGTH).parse::<isize>()?;
        let read = CancellationToken::new();
        let mut body = CloseNotifier { rc: Box::new(rest_request.body_reader()), done: Some(read.clone()) };
        let ctx = rest_request.ctx.clone();
        let work = async move {
            let result = storage.create_file(&ctx, origvolume, StoragePath::new(volume, file_path), FileSource { size: file_size as i64, reader: &mut body }).await;
            let _ = body.close();
            result.map(|_| Vec::new())
        };
        Ok(keepalive_response(work.boxed(), rest_request.ctx.clone(), Some(read)).await)
    }

    async fn read_version(self: Arc<Self>, rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let healing = strconv_parse_bool(&rest_request.form(STORAGE_REST_HEALING))?;
        let incl_free_versions = strconv_parse_bool(&rest_request.form(STORAGE_REST_INCL_FREE_VERSIONS))?;
        let options = ReadOptions { incl_free_versions, read_data: true, healing, ..Default::default() };
        let location = VersionLoc {
            origvolume: rest_request.form(STORAGE_REST_ORIG_VOLUME),
            path: StoragePath::new(rest_request.form(STORAGE_REST_VOLUME), rest_request.form(STORAGE_REST_FILE_PATH)),
            version_id: rest_request.form(STORAGE_REST_VERSION_ID),
        };
        let file_info = storage.read_version(&rest_request.ctx, location, options).await?;
        Ok(bytes_reply(msgp_marshal(&file_info).expect("a FileInfo encodes as msgpack")))
    }

    async fn read_xl(self: Arc<Self>, rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let raw_file_info = storage.read_xl(&rest_request.ctx, rest_request.form(STORAGE_REST_VOLUME), rest_request.form(STORAGE_REST_FILE_PATH), true).await?;
        Ok(bytes_reply(msgp_marshal(&raw_file_info).expect("a RawFileInfo encodes as msgpack")))
    }

    async fn read_parts(self: Arc<Self>, mut rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let volume = rest_request.form(STORAGE_REST_VOLUME);
        let parts_request: ReadPartsReq = msgp_decode_bytes(&rest_request.body_bytes(MAX_META_BODY).await?)?;
        let ctx = rest_request.ctx.clone();
        let work = async move {
            let infos = storage.read_parts(&ctx, volume, parts_request.paths).await?;
            msgp_marshal(&ReadPartsResp { infos })
        };
        Ok(keepalive_response(work.boxed(), rest_request.ctx.clone(), None).await)
    }

    async fn read_file(self: Arc<Self>, rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let (volume, file_path) = (rest_request.form(STORAGE_REST_VOLUME), rest_request.form(STORAGE_REST_FILE_PATH));
        let offset = rest_request.form(STORAGE_REST_OFFSET).parse::<isize>()?;
        let length = rest_request.form(STORAGE_REST_LENGTH).parse::<isize>()?;
        if offset < 0 || length < 0 {
            return Err(RequestError::InvalidArgument.into());
        }
        let mut verifier = None;
        if !rest_request.form(STORAGE_REST_BITROT_ALGO).is_empty() {
            let hash = hex::decode(rest_request.form(STORAGE_REST_BITROT_HASH))?;
            verifier = Some(new_bitrot_verifier(bitrot_algorithm_from_string(&rest_request.form(STORAGE_REST_BITROT_ALGO)), hash));
        }
        // The declared length arrives in a query argument: the buffer is reserved only for a range that exists in
        // the file and stays under the configurable ceiling (see storage_rest_read_plan.rs).
        let range = ReadRange { volume: volume.clone(), path: file_path.clone(), offset: offset as i64, length: length as i64 };
        let mut buffer = reserve_read_file_buffer(&storage, &rest_request.ctx, &range).await?;
        let destination = FileSlice { offset: offset as i64, buf: &mut buffer };
        if let Err(error) = storage.read_file(&rest_request.ctx, StoragePath::new(volume, file_path), destination, verifier.as_mut()).await {
            meta_data_pool_put(buffer);
            return Err(error.into());
        }
        Ok(bytes_reply(buffer))
    }

    async fn read_file_stream(self: Arc<Self>, rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let (volume, file_path) = (rest_request.form(STORAGE_REST_VOLUME), rest_request.form(STORAGE_REST_FILE_PATH));
        let offset = rest_request.form(STORAGE_REST_OFFSET).parse::<i64>()?;
        let length = rest_request.form(STORAGE_REST_LENGTH).parse::<i64>()?;
        let reader = storage.read_file_stream(&rest_request.ctx, StoragePath::new(volume, file_path), offset, length).await?;
        let ctx = rest_request.ctx.clone();
        let stream = tokio_util::io::ReaderStream::with_capacity(reader, 128 * 1024).inspect_err(move |stream_error| {
            log_stream_error(&ctx, stream_error);
        });
        Ok(Response::new(Body::from_stream(stream)))
    }

    async fn delete_versions(self: Arc<Self>, mut rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let volume = rest_request.form(STORAGE_REST_VOLUME);
        let total_versions = rest_request.form(STORAGE_REST_TOTAL_VERSIONS).parse::<isize>()?;
        if total_versions < 0 {
            return Err(RequestError::InvalidArgument.into());
        }
        // Grow as the body decodes rather than trusting the declared count: it arrives in a query argument, so
        // pre-allocating from it lets a ~10 byte request reserve gigabytes.
        let mut versions: Vec<FileInfoVersions> = Vec::with_capacity(total_versions.min(1024) as usize);
        let mut decoder = std::io::Cursor::new(rest_request.body_bytes(MAX_META_BODY).await?.to_vec());
        for _ in 0..total_versions {
            versions.push(msgp_decode(&mut decoder)?);
        }
        let ctx = rest_request.ctx.clone();
        let work = async move {
            let errs = storage.delete_versions(&ctx, volume, versions.clone(), DeleteOptions::default()).await;
            let mut response = DeleteVersionsErrsResp { errs: vec![String::new(); versions.len()] };
            for (slot, error) in response.errs.iter_mut().zip(errs.iter()) {
                *slot = error.as_ref().map(ToString::to_string).unwrap_or_default();
            }
            Ok(response.marshal_msg(Vec::new()).unwrap_or_default())
        };
        Ok(keepalive_response(work.boxed(), rest_request.ctx.clone(), None).await)
    }

    async fn verify_file(self: Arc<Self>, mut rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let (volume, file_path) = (rest_request.form(STORAGE_REST_VOLUME), rest_request.form(STORAGE_REST_FILE_PATH));
        if rest_request.content_length() < 0 {
            return Err(RequestError::InvalidArgument.into());
        }
        let file_info: FileInfo = msgp_decode_bytes(&rest_request.body_bytes(MAX_META_BODY).await?)?;
        let ctx = rest_request.ctx.clone();
        let work = async move {
            let response = storage.verify_file(&ctx, volume, file_path, file_info).await?;
            Ok(response.marshal_msg(Vec::new()).unwrap_or_default())
        };
        Ok(keepalive_response(work.boxed(), rest_request.ctx.clone(), None).await)
    }

    async fn stat_info_file(self: Arc<Self>, rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let (volume, file_path, glob) = (rest_request.form(STORAGE_REST_VOLUME), rest_request.form(STORAGE_REST_FILE_PATH), rest_request.form(STORAGE_REST_GLOB) == "true");
        let ctx = rest_request.ctx.clone();
        let work = async move {
            let stats = storage.stat_info_file(&ctx, volume, file_path, glob).await?;
            Ok(stats.iter().filter_map(|stat| stat.marshal_msg(Vec::new()).ok()).flatten().collect())
        };
        Ok(keepalive_response(work.boxed(), rest_request.ctx.clone(), None).await)
    }

    async fn clean_abandoned(self: Arc<Self>, rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let (volume, file_path) = (rest_request.form(STORAGE_REST_VOLUME), rest_request.form(STORAGE_REST_FILE_PATH));
        if volume.is_empty() || file_path.is_empty() {
            return Ok(empty_reply()); // Ignore
        }
        let ctx = rest_request.ctx.clone();
        let work = async move { storage.clean_abandoned_data(&ctx, volume, file_path).await.map(|_| Vec::new()) };
        Ok(keepalive_response(work.boxed(), rest_request.ctx.clone(), None).await)
    }

    async fn delete_bulk(self: Arc<Self>, mut rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let request: DeleteBulkReq = msgp_decode_bytes(&rest_request.body_bytes(MAX_META_BODY).await?)?;
        let volume = rest_request.form(STORAGE_REST_VOLUME);
        let ctx = rest_request.ctx.clone();
        let work = async move { storage.delete_bulk(&ctx, volume, request.paths).await.map(|_| Vec::new()) };
        Ok(keepalive_response(work.boxed(), rest_request.ctx.clone(), None).await)
    }
}

/// Method, path suffix, trace name and handler of every HTTP call.
const ROUTES: [(Method, &str, &str, Handler); 13] = [
    (Method::POST, STORAGE_REST_METHOD_HEALTH, "storageR.Health", |server, request| server.health(request).boxed()),
    (Method::POST, STORAGE_REST_METHOD_APPEND_FILE, "storageR.AppendFile", |server, request| server.append_file(request).boxed()),
    (Method::POST, STORAGE_REST_METHOD_CREATE_FILE, "storageR.CreateFile", |server, request| server.create_file(request).boxed()),
    (Method::POST, STORAGE_REST_METHOD_DELETE_VERSIONS, "storageR.DeleteVersions", |server, request| server.delete_versions(request).boxed()),
    (Method::POST, STORAGE_REST_METHOD_VERIFY_FILE, "storageR.VerifyFile", |server, request| server.verify_file(request).boxed()),
    (Method::POST, STORAGE_REST_METHOD_STAT_INFO_FILE, "storageR.StatInfoFile", |server, request| server.stat_info_file(request).boxed()),
    (Method::POST, STORAGE_REST_METHOD_CLEAN_ABANDONED, "storageR.CleanAbandonedData", |server, request| server.clean_abandoned(request).boxed()),
    (Method::POST, STORAGE_REST_METHOD_DELETE_BULK, "storageR.DeleteBulk", |server, request| server.delete_bulk(request).boxed()),
    (Method::POST, STORAGE_REST_METHOD_READ_PARTS, "storageR.ReadParts", |server, request| server.read_parts(request).boxed()),
    (Method::GET, STORAGE_REST_METHOD_READ_FILE_STREAM, "storageR.ReadFileStream", |server, request| server.read_file_stream(request).boxed()),
    (Method::GET, STORAGE_REST_METHOD_READ_VERSION, "storageR.ReadVersion", |server, request| server.read_version(request).boxed()),
    (Method::GET, STORAGE_REST_METHOD_READ_XL, "storageR.ReadXL", |server, request| server.read_xl(request).boxed()),
    (Method::GET, STORAGE_REST_METHOD_READ_FILE, "storageR.ReadFile", |server, request| server.read_file(request).boxed()),
];

impl StorageHttp {
    /// The drive and the call a path names: `<prefix>/<drive path>/v63/<method>`.
    fn resolve(&self, path: &str) -> Option<(&Arc<StorageRESTServer>, String)> {
        self.servers.iter().find_map(|(drive, server)| {
            let call = path.strip_prefix(drive.as_str())?.strip_prefix(&format!("/{STORAGE_REST_VERSION}"))?;
            Some((server, call.to_string()))
        })
    }
}

async fn storage_dispatch(State(routes): State<Arc<StorageHttp>>, req: axum::extract::Request) -> Response {
    let path = percent_encoding::percent_decode_str(req.uri().path()).decode_utf8_lossy().into_owned();
    let Some((server, call)) = routes.resolve(&path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some((_, _, name, handler)) = ROUTES.iter().find(|(route_method, suffix, _, _)| route_method == req.method() && *suffix == call) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let reply = handler(server.clone(), RestReq::new(req)).await;
    named(name, reply.unwrap_or_else(IntoResponse::into_response))
}

/// Logs the failure of a read stream, unless the client that read it is gone. Returns whether it was logged.
pub(crate) fn log_stream_error(ctx: &Ctx, stream_error: &std::io::Error) -> bool {
    let err = anyhow::Error::new(std::io::Error::new(stream_error.kind(), stream_error.to_string()));
    // do not need to log disconnected clients
    let disconnected = xnet::is_network_or_host_down(&err, true);
    if !disconnected {
        storage_log_if(ctx, &err, &[]);
    }
    !disconnected
}

/// The router of the storage REST calls of this node's drives.
pub(crate) fn storage_http_router(routes: StorageHttp) -> axum::Router {
    let path = format!("{STORAGE_REST_PREFIX}/{{*rest}}");
    axum::Router::new().route(&path, axum::routing::any(storage_dispatch)).with_state(Arc::new(routes))
}
