//! The HTTP half of the storage REST server (the grid half is registered in `registerStorageRESTHandlers`): the
//! streaming calls (append, create, read file, verify, ...) as axum handlers. One wildcard route serves every drive;
//! the drive is part of the path (`/minio/storage/<drive path>/v63/<method>`).
use super::super::rest_kit::{self, RestReq, StorageErr, bytes_reply, empty_reply, keepalive_response, named};
use super::super::*;
use super::*;
use crate::internal::http as xhttp;
use crate::pkg::net as xnet;
use crate::prelude::*;
use axum::body::Body;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use chrono::{TimeZone, Utc};
use futures::TryStreamExt;
use futures::future::{BoxFuture, FutureExt};
use http::{Method, StatusCode};
use s3lite_ctx::Ctx;
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

/// The most a request body that carries metadata (versions, paths) may have.
const maxMetaBody: usize = 256 << 20;

type Reply = std::result::Result<Response, StorageErr>;
type Handler = fn(Arc<storageRESTServer>, RestReq) -> BoxFuture<'static, Reply>;

/// The drives of this node by their path prefix.
pub struct StorageHttp {
    pub servers: HashMap<String, Arc<storageRESTServer>>,
}

/// The authentication of a storage REST request: a valid token of the root credentials and a time within the skew.
pub fn storageRequestValidate(iam: &IamState, authorization: &str, peerTime: &str) -> Result<()> {
    let Some(token) = bearer_token(authorization) else {
        return Err(AuthTokenError::NoAuthToken.into());
    };
    validateStorageRequestToken(iam, &token)?;
    let Ok(remoteNanos) = peerTime.parse::<i64>() else {
        return Err(AuthTokenError::MalformedAuth.into());
    };
    let skew = Utc.timestamp_nanos(remoteNanos).signed_duration_since(*UTCNow()).abs();
    if skew.to_std().unwrap_or(Duration::MAX) > DefaultSkewTime {
        return Err(AuthTokenError::SkewedAuthTime.into());
    }
    Ok(())
}

fn validateHeaders(iam: &IamState, r: &RestReq) -> Result<()> {
    storageRequestValidate(iam, r.header("authorization"), r.header("x-minio-time"))
}

impl storageRESTServer {
    /// Authenticates the request and checks that the disk-id it carries is the disk behind this endpoint; the storage.
    fn valid(&self, r: &RestReq) -> std::result::Result<guardedStorage, StorageErr> {
        let Some(storage) = self.getStorage() else {
            return Err(StorageError::DiskNotFound.into());
        };
        validateHeaders(&self.app.iam, r)?;
        let diskID = r.form(storageRESTDiskID);
        // An empty disk-id is allowed: the peer might be coming up and trying to read or create format.json.
        if !diskID.is_empty() && diskID != storage.GetDiskID()? {
            return Err(StorageError::DiskStale.into());
        }
        Ok(storage)
    }

    async fn health(self: Arc<Self>, r: RestReq) -> Reply {
        self.valid(&r)?;
        Ok(empty_reply())
    }

    async fn append_file(self: Arc<Self>, mut r: RestReq) -> Reply {
        let storage = self.valid(&r)?;
        let (volume, filePath) = (r.form(storageRESTVolume), r.form(storageRESTFilePath));
        let length = r.content_length();
        if length < 0 {
            return Err(RequestError::InvalidArgument.into());
        }
        // The reservation follows the declared length only up to a bound (see maxAppendFilePrealloc): the declaration is
        // a header the caller writes.
        let mut body: Vec<u8> = Vec::with_capacity(length.min(maxAppendFilePrealloc) as usize);
        let n = r.body_reader().take(length as u64).read_to_end(&mut body).await?;
        if n as i64 != length {
            return Err(anyhow!("unexpected EOF").into());
        }
        storage.AppendFile(&r.ctx, volume, filePath, body).await?;
        Ok(empty_reply())
    }

    async fn create_file(self: Arc<Self>, mut r: RestReq) -> Reply {
        let storage = self.valid(&r)?;
        let (volume, filePath, origvolume) = (r.form(storageRESTVolume), r.form(storageRESTFilePath), r.form(storageRESTOrigVolume));
        let fileSize = r.form(storageRESTLength).parse::<isize>()?;
        let read = CancellationToken::new();
        let mut body = closeNotifier { rc: Box::new(r.body_reader()), done: Some(read.clone()) };
        let ctx = r.ctx.clone();
        let work = async move {
            let res = storage.CreateFile(&ctx, origvolume, volume, filePath, fileSize as i64, &mut body).await;
            let _ = body.Close();
            res.map(|_| Vec::new())
        };
        Ok(keepalive_response(work.boxed(), r.ctx.clone(), Some(read)).await)
    }

    async fn read_version(self: Arc<Self>, r: RestReq) -> Reply {
        let storage = self.valid(&r)?;
        let healing = strconvParseBool(&r.form(storageRESTHealing))?;
        let inclFreeVersions = strconvParseBool(&r.form(storageRESTInclFreeVersions))?;
        let opts = ReadOptions { InclFreeVersions: inclFreeVersions, ReadData: true, Healing: healing, ..Default::default() };
        let (orig, volume) = (r.form(storageRESTOrigVolume), r.form(storageRESTVolume));
        let fi = storage.ReadVersion(&r.ctx, orig, volume, r.form(storageRESTFilePath), r.form(storageRESTVersionID), opts).await?;
        Ok(bytes_reply(msgpMarshal(&fi)?))
    }

    async fn read_xl(self: Arc<Self>, r: RestReq) -> Reply {
        let storage = self.valid(&r)?;
        let rf = storage.ReadXL(&r.ctx, r.form(storageRESTVolume), r.form(storageRESTFilePath), true).await?;
        Ok(bytes_reply(msgpMarshal(&rf)?))
    }

    async fn read_parts(self: Arc<Self>, mut r: RestReq) -> Reply {
        let storage = self.valid(&r)?;
        let volume = r.form(storageRESTVolume);
        let preq: ReadPartsReq = msgpDecodeBytes(&r.body_bytes(maxMetaBody).await?)?;
        let ctx = r.ctx.clone();
        let work = async move {
            let infos = storage.ReadParts(&ctx, volume, preq.Paths).await?;
            msgpMarshal(&ReadPartsResp { Infos: infos })
        };
        Ok(keepalive_response(work.boxed(), r.ctx.clone(), None).await)
    }

    async fn read_file(self: Arc<Self>, r: RestReq) -> Reply {
        let storage = self.valid(&r)?;
        let (volume, filePath) = (r.form(storageRESTVolume), r.form(storageRESTFilePath));
        let offset = r.form(storageRESTOffset).parse::<isize>()?;
        let length = r.form(storageRESTLength).parse::<isize>()?;
        if offset < 0 || length < 0 {
            return Err(RequestError::InvalidArgument.into());
        }
        let mut verifier = None;
        if !r.form(storageRESTBitrotAlgo).is_empty() {
            let hash = hex::decode(r.form(storageRESTBitrotHash))?;
            verifier = Some(NewBitrotVerifier(BitrotAlgorithmFromString(&r.form(storageRESTBitrotAlgo)), hash));
        }
        // The declared length arrives in a query argument: the buffer is reserved only for a range that exists in
        // the file and stays under the configurable ceiling (see storage_rest_read_plan.rs).
        let range = ReadRange { volume: volume.clone(), path: filePath.clone(), offset: offset as i64, length: length as i64 };
        let mut buf = reserveReadFileBuffer(&storage, &r.ctx, &range).await?;
        if let Err(err) = storage.ReadFile(&r.ctx, volume, filePath, offset as i64, &mut buf, verifier.as_mut()).await {
            metaDataPoolPut(buf);
            return Err(err.into());
        }
        Ok(bytes_reply(buf))
    }

    async fn read_file_stream(self: Arc<Self>, r: RestReq) -> Reply {
        let storage = self.valid(&r)?;
        let (volume, filePath) = (r.form(storageRESTVolume), r.form(storageRESTFilePath));
        let offset = r.form(storageRESTOffset).parse::<i64>()?;
        let length = r.form(storageRESTLength).parse::<i64>()?;
        let rc = storage.ReadFileStream(&r.ctx, volume, filePath, offset, length).await?;
        let ctx = r.ctx.clone();
        let stream = tokio_util::io::ReaderStream::with_capacity(rc, 128 * 1024).inspect_err(move |e| {
            let err = anyhow::Error::new(std::io::Error::new(e.kind(), e.to_string()));
            // do not need to log disconnected clients
            if !xnet::IsNetworkOrHostDown(&err, true) {
                storageLogIf(&ctx, &err, &[]);
            }
        });
        Ok(Response::new(Body::from_stream(stream)))
    }

    async fn delete_versions(self: Arc<Self>, mut r: RestReq) -> Reply {
        let storage = self.valid(&r)?;
        let volume = r.form(storageRESTVolume);
        let totalVersions = r.form(storageRESTTotalVersions).parse::<isize>()?;
        if totalVersions < 0 {
            return Err(RequestError::InvalidArgument.into());
        }
        // Grow as the body decodes rather than trusting the declared count: it arrives in a query argument, so
        // pre-allocating from it lets a ~10 byte request reserve gigabytes.
        let mut versions: Vec<FileInfoVersions> = Vec::with_capacity(totalVersions.min(1024) as usize);
        let mut decoder = std::io::Cursor::new(r.body_bytes(maxMetaBody).await?.to_vec());
        for _ in 0..totalVersions {
            versions.push(msgpDecode(&mut decoder)?);
        }
        let ctx = r.ctx.clone();
        let work = async move {
            let errs = storage.DeleteVersions(&ctx, volume, versions.clone(), DeleteOptions::default()).await;
            let mut resp = DeleteVersionsErrsResp { Errs: vec![String::new(); versions.len()] };
            for (slot, err) in resp.Errs.iter_mut().zip(errs.iter()) {
                if let Some(e) = err {
                    *slot = e.to_string();
                }
            }
            Ok(resp.MarshalMsg(Vec::new()).unwrap_or_default())
        };
        Ok(keepalive_response(work.boxed(), r.ctx.clone(), None).await)
    }

    async fn verify_file(self: Arc<Self>, mut r: RestReq) -> Reply {
        let storage = self.valid(&r)?;
        let (volume, filePath) = (r.form(storageRESTVolume), r.form(storageRESTFilePath));
        if r.content_length() < 0 {
            return Err(RequestError::InvalidArgument.into());
        }
        let fi: FileInfo = msgpDecodeBytes(&r.body_bytes(maxMetaBody).await?)?;
        let ctx = r.ctx.clone();
        let work = async move {
            let resp = storage.VerifyFile(&ctx, volume, filePath, fi).await?;
            Ok(resp.MarshalMsg(Vec::new()).unwrap_or_default())
        };
        Ok(keepalive_response(work.boxed(), r.ctx.clone(), None).await)
    }

    async fn stat_info_file(self: Arc<Self>, r: RestReq) -> Reply {
        let storage = self.valid(&r)?;
        let (volume, filePath, glob) = (r.form(storageRESTVolume), r.form(storageRESTFilePath), r.form(storageRESTGlob) == "true");
        let ctx = r.ctx.clone();
        let work = async move {
            let stats = storage.StatInfoFile(&ctx, volume, filePath, glob).await?;
            Ok(stats.iter().filter_map(|si| si.MarshalMsg(Vec::new()).ok()).flatten().collect())
        };
        Ok(keepalive_response(work.boxed(), r.ctx.clone(), None).await)
    }

    async fn clean_abandoned(self: Arc<Self>, r: RestReq) -> Reply {
        let storage = self.valid(&r)?;
        let (volume, filePath) = (r.form(storageRESTVolume), r.form(storageRESTFilePath));
        if volume.is_empty() || filePath.is_empty() {
            return Ok(empty_reply()); // Ignore
        }
        let ctx = r.ctx.clone();
        let work = async move { storage.CleanAbandonedData(&ctx, volume, filePath).await.map(|_| Vec::new()) };
        Ok(keepalive_response(work.boxed(), r.ctx.clone(), None).await)
    }

    async fn delete_bulk(self: Arc<Self>, mut r: RestReq) -> Reply {
        let storage = self.valid(&r)?;
        let req: DeleteBulkReq = msgpDecodeBytes(&r.body_bytes(maxMetaBody).await?)?;
        let volume = r.form(storageRESTVolume);
        let ctx = r.ctx.clone();
        let work = async move { storage.DeleteBulk(&ctx, volume, req.Paths).await.map(|_| Vec::new()) };
        Ok(keepalive_response(work.boxed(), r.ctx.clone(), None).await)
    }
}

/// Method, path suffix, trace name and handler of every HTTP call.
const ROUTES: [(Method, &str, &str, Handler); 13] = [
    (Method::POST, storageRESTMethodHealth, "storageR.Health", |s, r| s.health(r).boxed()),
    (Method::POST, storageRESTMethodAppendFile, "storageR.AppendFile", |s, r| s.append_file(r).boxed()),
    (Method::POST, storageRESTMethodCreateFile, "storageR.CreateFile", |s, r| s.create_file(r).boxed()),
    (Method::POST, storageRESTMethodDeleteVersions, "storageR.DeleteVersions", |s, r| s.delete_versions(r).boxed()),
    (Method::POST, storageRESTMethodVerifyFile, "storageR.VerifyFile", |s, r| s.verify_file(r).boxed()),
    (Method::POST, storageRESTMethodStatInfoFile, "storageR.StatInfoFile", |s, r| s.stat_info_file(r).boxed()),
    (Method::POST, storageRESTMethodCleanAbandoned, "storageR.CleanAbandonedData", |s, r| s.clean_abandoned(r).boxed()),
    (Method::POST, storageRESTMethodDeleteBulk, "storageR.DeleteBulk", |s, r| s.delete_bulk(r).boxed()),
    (Method::POST, storageRESTMethodReadParts, "storageR.ReadParts", |s, r| s.read_parts(r).boxed()),
    (Method::GET, storageRESTMethodReadFileStream, "storageR.ReadFileStream", |s, r| s.read_file_stream(r).boxed()),
    (Method::GET, storageRESTMethodReadVersion, "storageR.ReadVersion", |s, r| s.read_version(r).boxed()),
    (Method::GET, storageRESTMethodReadXL, "storageR.ReadXL", |s, r| s.read_xl(r).boxed()),
    (Method::GET, storageRESTMethodReadFile, "storageR.ReadFile", |s, r| s.read_file(r).boxed()),
];

impl StorageHttp {
    /// The drive and the call a path names: `<prefix>/<drive path>/v63/<method>`.
    fn resolve(&self, path: &str) -> Option<(&Arc<storageRESTServer>, String)> {
        let (before, method) = path.rsplit_once('/')?;
        let (drive, version) = before.rsplit_once('/')?;
        (version == storageRESTVersion).then_some(())?;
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
pub fn storageHttpRouter(routes: StorageHttp) -> axum::Router {
    let path = format!("{storageRESTPrefix}/{{*rest}}");
    axum::Router::new().route(&path, axum::routing::any(storage_dispatch)).with_state(Arc::new(routes))
}
