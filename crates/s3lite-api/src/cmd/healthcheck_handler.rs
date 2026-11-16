//! PORT OF go-src/cmd/healthcheck-handler.go (212 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::net_http as http;
use crate::internal::http as xhttp;
use crate::internal::kms;

pub const unavailable: &str = "offline";

pub fn checkHealth(app: &AppState, w: &mut dyn xhttp::ResponseWriter) -> Option<Arc<dyn ObjectLayer>> {
    let objLayer = newObjectLayerFn();
    let objLayer = match objLayer {
        None => {
            w.Header().Set(xhttp::SrvServerStatus, unavailable);
            writeResponse(w, http::StatusServiceUnavailable, &[], mimeNone);
            return None;
        }
        Some(o) => o,
    };

    // a nil sys (Go: nil receiver) is not initialized
    if !app.buckets.bucket_metadata_sys.read().as_ref().map_or(false, |sys| sys.Initialized()) {
        w.Header().Set(xhttp::SrvServerStatus, "bucket-metadata-offline");
        writeResponse(w, http::StatusServiceUnavailable, &[], mimeNone);
        return None;
    }

    if !app.iam.iam_sys.read().as_ref().map_or(false, |sys| sys.Initialized()) {
        w.Header().Set(xhttp::SrvServerStatus, "iam-offline");
        writeResponse(w, http::StatusServiceUnavailable, &[], mimeNone);
        return None;
    }

    return Some(objLayer);
}

// ClusterCheckHandler returns if the server is ready for requests.
pub async fn ClusterCheckHandler(app: &AppState, w: &mut dyn xhttp::ResponseWriter, r: &mut http::Request) {
    let ctx = newContext(r, w, "ClusterCheckHandler");

    let objLayer = checkHealth(app, w);
    let objLayer = match objLayer {
        None => return,
        Some(o) => o,
    };

    let ctx = ctx.with_timeout(app.cfg.api_config.getClusterDeadline());
    scopeguard::defer! { ctx.cancel(); }

    let opts = HealthOptions {
        Maintenance: r.Form.Get("maintenance") == "true",
        DeploymentType: r.Form.Get("deployment-type"),
        ..Default::default()
    };
    let result = objLayer.Health(&ctx, opts.clone()).await;
    w.Header().Set(xhttp::SrvWriteQuorum, &result.WriteQuorum.to_string());
    w.Header().Set(xhttp::SrvStorageClassDefaults, &result.UsingDefaults.to_string());
    // return how many drives are being healed if any
    if result.HealingDrives > 0 {
        w.Header().Set(xhttp::SrvHealingDrives, &result.HealingDrives.to_string());
    }
    if !result.Healthy {
        // As a maintenance call we are purposefully asked to be taken
        // down, this is for orchestrators to know if we can safely
        // take this server down, return appropriate error.
        if opts.Maintenance {
            writeResponse(w, http::StatusPreconditionFailed, &[], mimeNone);
        } else {
            writeResponse(w, http::StatusServiceUnavailable, &[], mimeNone);
        }
        return;
    }
    writeResponse(w, http::StatusOK, &[], mimeNone);
}

// ClusterReadCheckHandler returns if the server is ready for requests.
pub async fn ClusterReadCheckHandler(app: &AppState, w: &mut dyn xhttp::ResponseWriter, r: &mut http::Request) {
    let ctx = newContext(r, w, "ClusterReadCheckHandler");

    let objLayer = checkHealth(app, w);
    let objLayer = match objLayer {
        None => return,
        Some(o) => o,
    };

    let ctx = ctx.with_timeout(app.cfg.api_config.getClusterDeadline());
    scopeguard::defer! { ctx.cancel(); }

    let opts = HealthOptions {
        Maintenance: r.Form.Get("maintenance") == "true",
        DeploymentType: r.Form.Get("deployment-type"),
        ..Default::default()
    };
    let result = objLayer.Health(&ctx, opts.clone()).await;
    w.Header().Set(xhttp::SrvReadQuorum, &result.ReadQuorum.to_string());
    w.Header().Set(xhttp::SrvStorageClassDefaults, &result.UsingDefaults.to_string());
    // return how many drives are being healed if any
    if result.HealingDrives > 0 {
        w.Header().Set(xhttp::SrvHealingDrives, &result.HealingDrives.to_string());
    }
    if !result.HealthyRead {
        // As a maintenance call we are purposefully asked to be taken
        // down, this is for orchestrators to know if we can safely
        // take this server down, return appropriate error.
        if opts.Maintenance {
            writeResponse(w, http::StatusPreconditionFailed, &[], mimeNone);
        } else {
            writeResponse(w, http::StatusServiceUnavailable, &[], mimeNone);
        }
        return;
    }
    writeResponse(w, http::StatusOK, &[], mimeNone);
}

// ReadinessCheckHandler checks whether s3.lite is up and ready to serve requests.
// It also checks whether the KMS is available and whether etcd is reachable,
// if configured.
pub async fn ReadinessCheckHandler(app: &AppState, w: &mut dyn xhttp::ResponseWriter, r: &mut http::Request) {
    if newObjectLayerFn().is_none() {
        w.Header().Set(xhttp::SrvServerStatus, unavailable); // Service not initialized yet
    }
    if r.Header.Get(xhttp::SrvPeerCall) != "" {
        writeResponse(w, http::StatusOK, &[], mimeNone);
        return;
    }

    if (app.tele.http_stats.loadRequestsInQueue() as isize) > app.cfg.api_config.getRequestsPoolCapacity() {
        let apiErr = getAPIError(ErrBusy);
        if r.Method == http::MethodHead {
            writeResponse(w, apiErr.HTTPStatusCode, &[], mimeNone);
        } else if r.Method == http::MethodGet {
            writeErrorResponse(&r.Context(), w, apiErr, &r.URL);
        }
        return;
    }

    // Verify if KMS is reachable if its configured
    let gkms = app.cfg.kms.read().clone();
    if let Some(gkms) = gkms {
        let ctx = r.Context().with_timeout(Duration::from_secs(60));
        scopeguard::defer! { ctx.cancel(); }

        if let Err(err) = gkms.GenerateKey(&mut kms::GenerateKeyRequest { AssociatedData: kms::Context::from([("healthcheck".to_string(), String::new())]), ..Default::default() }).await {
            if r.Method == http::MethodHead {
                let apiErr = toAPIError(&r.Context(), &err);
                writeResponse(w, apiErr.HTTPStatusCode, &[], mimeNone);
            } else if r.Method == http::MethodGet {
                writeErrorResponse(&r.Context(), w, toAPIError(&r.Context(), &err), &r.URL);
            }
            return;
        }
    }

    let etcdClient = app.cfg.etcd_client.read().clone();
    if let Some(etcdClient) = etcdClient {
        // Borrowed from
        // https://github.com/etcd-io/etcd/blob/main/etcdctl/ctlv3/command/ep_command.go#L118
        let ctx = r.Context().with_timeout(defaultContextTimeout);
        scopeguard::defer! { ctx.cancel(); }
        if let Err(err) = etcdClient.Get(&ctx, "health", ()).await {
            // etcd unreachable throw an error..
            if r.Method == http::MethodHead {
                let apiErr = toAPIError(&r.Context(), &err);
                writeResponse(w, apiErr.HTTPStatusCode, &[], mimeNone);
            } else if r.Method == http::MethodGet {
                writeErrorResponse(&r.Context(), w, toAPIError(&r.Context(), &err), &r.URL);
            }
            return;
        }
    }
    writeResponse(w, http::StatusOK, &[], mimeNone);
}

// LivenessCheckHandler checks whether s3.lite is up. It differs from the
// readiness handler since a failing liveness check causes pod restarts
// in K8S environments. Therefore, it does not contact external systems.
pub async fn LivenessCheckHandler(app: &AppState, w: &mut dyn xhttp::ResponseWriter, r: &mut http::Request) {
    if newObjectLayerFn().is_none() {
        w.Header().Set(xhttp::SrvServerStatus, unavailable); // Service not initialized yet
    }
    if r.Header.Get(xhttp::SrvPeerCall) != "" {
        writeResponse(w, http::StatusOK, &[], mimeNone);
        return;
    }

    if (app.tele.http_stats.loadRequestsInQueue() as isize) > app.cfg.api_config.getRequestsPoolCapacity() {
        let apiErr = getAPIError(ErrBusy);
        if r.Method == http::MethodHead {
            writeResponse(w, apiErr.HTTPStatusCode, &[], mimeNone);
        } else if r.Method == http::MethodGet {
            writeErrorResponse(&r.Context(), w, apiErr, &r.URL);
        }
        return;
    }
    writeResponse(w, http::StatusOK, &[], mimeNone);
}
