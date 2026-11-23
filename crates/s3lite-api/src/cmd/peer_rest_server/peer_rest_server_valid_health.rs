use crate::cmd::*;
use crate::prelude::*;
use crate::internal::{grid, logger};
use s3lite_ctx::Ctx;
use crate::admin_types;
use s3lite_time::Timestamp;
use crate::cmd::metacache::Metacache;
use s3lite_services::cmd::get_local_background_heal_status;
use tokio::sync::mpsc;
use s3lite_kernel::domain::kernel::gojson;
use crate::admin_types::logger::log;
use crate::internal::bucket::bandwidth;
use futures::FutureExt;
use crate::cmd::rest_kit::{
    PeerErr, RestReq, empty_reply, gob_bytes, gob_reply, keepalive_response, named, receiver_body,
};
use crate::domain::kernel::units;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use futures::future::{BoxFuture, FutureExt};
use http::StatusCode;
use s3lite_rpc_client::gob;
use std::sync::atomic::Ordering;
use crate::cmd::peer_rest_server::peer_log::{encode_mrf_entries, failed_speed_test, is_unstable_disconnect, speed_test_duration};
use crate::cmd::peer_rest_server::peer_rest_server::PeerRESTServer;
use crate::cmd::peer_rest_server::update_error::UpdateError;
use crate::cmd::peer_rest_server::reply::Reply;

impl PeerRESTServer {
/// Authenticates the request: a valid token of the root credentials and a time within the skew.
    pub(super) fn valid(&self, rest_request: &RestReq) -> std::result::Result<(), PeerErr> {
        storage_request_validate(&self.app.iam, rest_request.header("authorization"), rest_request.header("x-minio-time"))?;
        Ok(())
    }

pub(super) async fn health(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        Ok(empty_reply())
    }

/// The calls of an in-place binary update (verify and commit): s3.lite has none, so every node that asks is refused.
    pub(super) async fn in_place_update(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        Err(UpdateError::InplaceDisabled.into())
    }

pub(super) async fn speed_test(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        if self.app.infra.object_layer().is_none() {
            return Err(PeerError::ServerNotInitialized.into());
        }
        let (user_identity, uok) = self.app.iam.iam_sys.get_user(&rest_request.ctx, &rest_request.form(PEER_REST_ACCESS_KEY)).await;
        if !uok {
            return Err(AuthTokenError::Authentication.into());
        }
        let options = SpeedTestOpts {
            object_size: rest_request.form(PEER_REST_SIZE).parse::<isize>().unwrap_or((64 * units::MIB) as isize),
            concurrency: rest_request.form(PEER_REST_CONCURRENT).parse::<isize>().unwrap_or(32),
            duration: s3lite_time::parse_signed_duration(&rest_request.form(PEER_REST_DURATION)).map_or(Duration::from_secs(10), |duration| duration.to_std()),
            storage_class: rest_request.form(PEER_REST_STORAGE_CLASS),
            bucket_name: rest_request.form(PEER_REST_BUCKET),
            enable_sha256: rest_request.form(PEER_REST_ENABLE_SHA256) == "true",
            enable_multipart: rest_request.form(PEER_REST_ENABLE_MULTIPART) == "true",
            creds: user_identity.credentials.clone(),
            ..Default::default()
        };
        let (app, ctx) = (self.app, rest_request.ctx.clone());
        let work = async move {
            let result = self_speed_test(app, &ctx, options).await.unwrap_or_else(failed_speed_test);
            Ok(gob_bytes(&result))
        };
        Ok(keepalive_response(work.boxed(), rest_request.ctx.clone(), None).await)
    }

pub(super) async fn drive_speed_test(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        if self.app.infra.object_layer().is_none() {
            return Err(PeerError::ServerNotInitialized.into());
        }
        let options = admin_types::DriveSpeedTestOpts {
            serial: rest_request.form("serial") == "true",
            block_size: rest_request.form("blocksize").parse::<u64>().unwrap_or((4 * units::MIB) as u64),
            file_size: rest_request.form("filesize").parse::<u64>().unwrap_or((1 * units::GIB) as u64),
            ..Default::default()
        };
        let (app, ctx) = (self.app, rest_request.ctx.clone());
        let work = async move { Ok(gob_bytes(&drive_speed_test(app, &ctx, options).await)) };
        Ok(keepalive_response(work.boxed(), rest_request.ctx.clone(), None).await)
    }

pub(super) async fn get_replication_mrf(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        let bucket_name = rest_request.form(PEER_REST_BUCKET);
        let pool = self.app.repl.pool().await.expect("the replication pool is set once by the boot, with a value");
        let mrf = pool.get_mrf(&rest_request.ctx, &bucket_name).await.expect("the backlog of a pool loads, an unreadable file is an empty backlog");
        let (sender, receiver) = tokio::sync::mpsc::channel::<bytes::Bytes>(8);
        tokio::spawn(encode_mrf_entries(mrf, sender));
        Ok(Response::new(receiver_body(receiver)))
    }

pub(super) async fn dev_null(self: Arc<Self>, mut rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        self.app.infra.net_perf_rx.open_connection();
        let _defer = scopeguard::guard((), |_| self.app.infra.net_perf_rx.disconnect());
        let connect_time = Timestamp::now();
        let (mut sink, mut body) = (tokio::io::sink(), rest_request.body_reader());
        loop {
            let (n, error) = copy_n_end(&mut sink, &mut body, 128 * units::KIB as i64).await;
            self.app.infra.net_perf_rx.rx.fetch_add(n as u64, Ordering::SeqCst);
            let Some(error) = error else { continue };
            if is_unstable_disconnect(&error, connect_time.elapsed()) {
                peers_log_if(&rest_request.ctx, Some(&error), &[]);
            }
            return Ok(empty_reply());
        }
    }

pub(super) async fn net_speed_test(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        let duration = speed_test_duration(&rest_request.form(PEER_REST_DURATION));
        let result = netperf(self.app, &rest_request.ctx, Duration::from_secs(duration.as_secs_f64().round() as u64)).await;
        Ok(gob_reply(&result))
    }
}
