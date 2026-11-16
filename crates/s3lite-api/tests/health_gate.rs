//! /minio/health/* before the object layer exists (DOS-83): Go (cmd/healthcheck-handler.go, observed on the Go binary
//! with a start that waits for a missing peer) answers
//!   ready, live          200 with `x-minio-server-status: offline` (they only flag it, they do not fail),
//!   cluster, cluster/read 503 with `x-minio-server-status: offline`.
//! The S3 API answers 503 until newObjectLayerFn() is set; the two cluster probes are the readiness signal that fails.
use s3lite_api::cmd::*;
use s3lite_api::vendor::httptest;
use s3lite_api::vendor::net_http as http;

fn status(w: &httptest::ResponseRecorder) -> String {
    w.HeaderMap.Get("x-minio-server-status")
}

#[test]
fn no_object_layer_ready_and_live_flag_offline_but_answer_200() {
    assert!(newObjectLayerFn().is_none());
    for method in ["GET", "HEAD"] {
        let mut w = httptest::NewRecorder();
        let mut r = httptest::NewRequest(method, "/minio/health/ready", "");
        s3lite_rt::block_on(ReadinessCheckHandler(app(), &mut *w, &mut r));
        assert_eq!((w.Code, status(&w).as_str()), (200, "offline"), "ready {method}");

        let mut w = httptest::NewRecorder();
        let mut r = httptest::NewRequest(method, "/minio/health/live", "");
        s3lite_rt::block_on(LivenessCheckHandler(app(), &mut *w, &mut r));
        assert_eq!((w.Code, status(&w).as_str()), (200, "offline"), "live {method}");
    }
}

#[test]
fn no_object_layer_cluster_probes_answer_503_offline() {
    assert!(newObjectLayerFn().is_none());
    let mut w = httptest::NewRecorder();
    assert!(checkHealth(app(), &mut *w).is_none());
    assert_eq!((w.Code, status(&w).as_str()), (503, "offline"));

    for (path, read) in [("/minio/health/cluster", false), ("/minio/health/cluster/read", true)] {
        let mut w = httptest::NewRecorder();
        let mut r = httptest::NewRequest("GET", path, "");
        if read {
            s3lite_rt::block_on(ClusterReadCheckHandler(app(), &mut *w, &mut r));
        } else {
            s3lite_rt::block_on(ClusterCheckHandler(app(), &mut *w, &mut r));
        }
        assert_eq!((w.Code, status(&w).as_str()), (503, "offline"), "{path}");
    }
}

#[test]
fn peer_calls_are_always_ready() {
    let mut w = httptest::NewRecorder();
    let mut r = httptest::NewRequest("GET", "/minio/health/ready", "");
    r.Header.Set("x-minio-peer-call", "1");
    s3lite_rt::block_on(ReadinessCheckHandler(app(), &mut *w, &mut r));
    assert_eq!(w.Code, 200);
    let _ = http::StatusOK;
}
