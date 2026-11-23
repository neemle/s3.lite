use crate::cmd::*;
use crate::prelude::*;
use crate::internal::jwt as xjwt;
use crate::pkg::net as xnet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use s3lite_ctx::Ctx;
use crate::internal::{config, grid, logger};
use crate::admin_types;
use std::pin::Pin;
use std::task::Poll;
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};
use tokio_util::sync::CancellationToken;
use std::collections::HashMap;
use futures::future::{BoxFuture, FutureExt};
use crate::cmd::rest_kit::{RestReq, StorageErr, bytes_reply, empty_reply, keepalive_response, named};
use axum::body::Body;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use chrono::{TimeZone, Utc};
use futures::TryStreamExt;
use http::{Method, StatusCode};
use crate::cmd::storage_rest_server::constants::{MAX_APPEND_FILE_PREALLOC, MAX_META_BODY};
use crate::cmd::storage_rest_server::storage_rest_server::StorageRESTServer;
use crate::cmd::storage_rest_server::validate_storage::{log_stream_error, strconv_parse_bool, validate_headers};
use crate::cmd::storage_rest_server::close_notifier::CloseNotifier;
use crate::cmd::storage_rest_server::reply::Reply;

impl StorageRESTServer {
/// Authenticates the request and checks that the disk-id it carries is the disk behind this endpoint; the storage.
    pub(super) fn valid(&self, rest_request: &RestReq) -> std::result::Result<GuardedStorage, StorageErr> {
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

pub(super) async fn health(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        Ok(empty_reply())
    }

pub(super) async fn append_file(self: Arc<Self>, mut rest_request: RestReq) -> Reply {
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

pub(super) async fn create_file(self: Arc<Self>, mut rest_request: RestReq) -> Reply {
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

pub(super) async fn read_version(self: Arc<Self>, rest_request: RestReq) -> Reply {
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

pub(super) async fn read_xl(self: Arc<Self>, rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let raw_file_info = storage.read_xl(&rest_request.ctx, rest_request.form(STORAGE_REST_VOLUME), rest_request.form(STORAGE_REST_FILE_PATH), true).await?;
        Ok(bytes_reply(msgp_marshal(&raw_file_info).expect("a RawFileInfo encodes as msgpack")))
    }

pub(super) async fn read_parts(self: Arc<Self>, mut rest_request: RestReq) -> Reply {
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

pub(super) async fn read_file(self: Arc<Self>, rest_request: RestReq) -> Reply {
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

pub(super) async fn read_file_stream(self: Arc<Self>, rest_request: RestReq) -> Reply {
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

pub(super) async fn delete_versions(self: Arc<Self>, mut rest_request: RestReq) -> Reply {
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

pub(super) async fn verify_file(self: Arc<Self>, mut rest_request: RestReq) -> Reply {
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

pub(super) async fn stat_info_file(self: Arc<Self>, rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let (volume, file_path, glob) = (rest_request.form(STORAGE_REST_VOLUME), rest_request.form(STORAGE_REST_FILE_PATH), rest_request.form(STORAGE_REST_GLOB) == "true");
        let ctx = rest_request.ctx.clone();
        let work = async move {
            let stats = storage.stat_info_file(&ctx, volume, file_path, glob).await?;
            Ok(stats.iter().filter_map(|stat| stat.marshal_msg(Vec::new()).ok()).flatten().collect())
        };
        Ok(keepalive_response(work.boxed(), rest_request.ctx.clone(), None).await)
    }

pub(super) async fn clean_abandoned(self: Arc<Self>, rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let (volume, file_path) = (rest_request.form(STORAGE_REST_VOLUME), rest_request.form(STORAGE_REST_FILE_PATH));
        if volume.is_empty() || file_path.is_empty() {
            return Ok(empty_reply()); // Ignore
        }
        let ctx = rest_request.ctx.clone();
        let work = async move { storage.clean_abandoned_data(&ctx, volume, file_path).await.map(|_| Vec::new()) };
        Ok(keepalive_response(work.boxed(), rest_request.ctx.clone(), None).await)
    }

pub(super) async fn delete_bulk(self: Arc<Self>, mut rest_request: RestReq) -> Reply {
        let storage = self.valid(&rest_request)?;
        let request: DeleteBulkReq = msgp_decode_bytes(&rest_request.body_bytes(MAX_META_BODY).await?)?;
        let volume = rest_request.form(STORAGE_REST_VOLUME);
        let ctx = rest_request.ctx.clone();
        let work = async move { storage.delete_bulk(&ctx, volume, request.paths).await.map(|_| Vec::new()) };
        Ok(keepalive_response(work.boxed(), rest_request.ctx.clone(), None).await)
    }
}
