//! The HTTP half of the storage REST server (the grid half is registered in `registerStorageRESTHandlers`): the
//! streaming calls (append, create, read file, verify, ...) as axum handlers. One wildcard route serves every drive;
//! the drive is part of the path (`/minio/storage/<drive path>/v63/<method>`).
use super::super::rest_kit::{RestReq, StorageErr, bytes_reply, empty_reply, keepalive_response, named};
use super::super::*;
use super::*;
use crate::pkg::net as xnet;
use crate::prelude::*;
use axum::body::Body;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use chrono::{TimeZone, Utc};
use futures::TryStreamExt;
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
        let n = rest_request.body_reader().take(length as u64).read_to_end(&mut body).await?;
        if n as i64 != length {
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
            let res = storage.create_file(&ctx, origvolume, volume, file_path, file_size as i64, &mut body).await;
            let _ = body.close();
            res.map(|_| Vec::new())
        };
        Ok(keepalive_response(work.boxed(), rest_request.ctx.clone(), Some(read)).await)
    }

    async fn read_version(self: Arc<Self>, rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let healing = strconv_parse_bool(&rest_request.form(STORAGE_REST_HEALING))?;
        let incl_free_versions = strconv_parse_bool(&rest_request.form(STORAGE_REST_INCL_FREE_VERSIONS))?;
        let options = ReadOptions { incl_free_versions: incl_free_versions, read_data: true, healing: healing, ..Default::default() };
        let (orig, volume) = (rest_request.form(STORAGE_REST_ORIG_VOLUME), rest_request.form(STORAGE_REST_VOLUME));
        let file_info = storage.read_version(&rest_request.ctx, orig, volume, rest_request.form(STORAGE_REST_FILE_PATH), rest_request.form(STORAGE_REST_VERSION_ID), options).await?;
        Ok(bytes_reply(msgp_marshal(&file_info)?))
    }

    async fn read_xl(self: Arc<Self>, rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let rf = storage.read_xl(&rest_request.ctx, rest_request.form(STORAGE_REST_VOLUME), rest_request.form(STORAGE_REST_FILE_PATH), true).await?;
        Ok(bytes_reply(msgp_marshal(&rf)?))
    }

    async fn read_parts(self: Arc<Self>, mut rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let volume = rest_request.form(STORAGE_REST_VOLUME);
        let preq: ReadPartsReq = msgp_decode_bytes(&rest_request.body_bytes(MAX_META_BODY).await?)?;
        let ctx = rest_request.ctx.clone();
        let work = async move {
            let infos = storage.read_parts(&ctx, volume, preq.paths).await?;
            msgp_marshal(&ReadPartsResp { infos: infos })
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
        if let Err(error) = storage.read_file(&rest_request.ctx, volume, file_path, offset as i64, &mut buffer, verifier.as_mut()).await {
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
        let rc = storage.read_file_stream(&rest_request.ctx, volume, file_path, offset, length).await?;
        let ctx = rest_request.ctx.clone();
        let stream = tokio_util::io::ReaderStream::with_capacity(rc, 128 * 1024).inspect_err(move |e| {
            let err = anyhow::Error::new(std::io::Error::new(e.kind(), e.to_string()));
            // do not need to log disconnected clients
            if !xnet::is_network_or_host_down(&err, true) {
                storage_log_if(&ctx, &err, &[]);
            }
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
                if let Some(e) = error {
                    *slot = e.to_string();
                }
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
            Ok(stats.iter().filter_map(|si| si.marshal_msg(Vec::new()).ok()).flatten().collect())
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
    (Method::POST, STORAGE_REST_METHOD_HEALTH, "storageR.Health", |s, r| s.health(r).boxed()),
    (Method::POST, STORAGE_REST_METHOD_APPEND_FILE, "storageR.AppendFile", |s, r| s.append_file(r).boxed()),
    (Method::POST, STORAGE_REST_METHOD_CREATE_FILE, "storageR.CreateFile", |s, r| s.create_file(r).boxed()),
    (Method::POST, STORAGE_REST_METHOD_DELETE_VERSIONS, "storageR.DeleteVersions", |s, r| s.delete_versions(r).boxed()),
    (Method::POST, STORAGE_REST_METHOD_VERIFY_FILE, "storageR.VerifyFile", |s, r| s.verify_file(r).boxed()),
    (Method::POST, STORAGE_REST_METHOD_STAT_INFO_FILE, "storageR.StatInfoFile", |s, r| s.stat_info_file(r).boxed()),
    (Method::POST, STORAGE_REST_METHOD_CLEAN_ABANDONED, "storageR.CleanAbandonedData", |s, r| s.clean_abandoned(r).boxed()),
    (Method::POST, STORAGE_REST_METHOD_DELETE_BULK, "storageR.DeleteBulk", |s, r| s.delete_bulk(r).boxed()),
    (Method::POST, STORAGE_REST_METHOD_READ_PARTS, "storageR.ReadParts", |s, r| s.read_parts(r).boxed()),
    (Method::GET, STORAGE_REST_METHOD_READ_FILE_STREAM, "storageR.ReadFileStream", |s, r| s.read_file_stream(r).boxed()),
    (Method::GET, STORAGE_REST_METHOD_READ_VERSION, "storageR.ReadVersion", |s, r| s.read_version(r).boxed()),
    (Method::GET, STORAGE_REST_METHOD_READ_XL, "storageR.ReadXL", |s, r| s.read_xl(r).boxed()),
    (Method::GET, STORAGE_REST_METHOD_READ_FILE, "storageR.ReadFile", |s, r| s.read_file(r).boxed()),
];

impl StorageHttp {
    /// The drive and the call a path names: `<prefix>/<drive path>/v63/<method>`.
    fn resolve(&self, path: &str) -> Option<(&Arc<StorageRESTServer>, String)> {
        let (before, method) = path.rsplit_once('/')?;
        let (drive, version) = before.rsplit_once('/')?;
        (version == STORAGE_REST_VERSION).then_some(())?;
        Some((self.servers.get(drive)?, format!("/{method}")))
    }
}

async fn storage_dispatch(State(routes): State<Arc<StorageHttp>>, req: axum::extract::Request) -> Response {
    let path = percent_encoding::percent_decode_str(req.uri().path()).decode_utf8_lossy().into_owned();
    let Some((server, call)) = routes.resolve(&path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some((_, _, name, handler)) = ROUTES.iter().find(|(m, suffix, _, _)| m == req.method() && *suffix == call) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let reply = handler(server.clone(), RestReq::new(req)).await;
    named(name, reply.unwrap_or_else(IntoResponse::into_response))
}

/// The router of the storage REST calls of this node's drives.
pub(crate) fn storage_http_router(routes: StorageHttp) -> axum::Router {
    let path = format!("{STORAGE_REST_PREFIX}/{{*rest}}");
    axum::Router::new().route(&path, axum::routing::any(storage_dispatch)).with_state(Arc::new(routes))
}
