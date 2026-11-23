use crate::cmd::*;
use s3lite_api::prelude::*;
use parking_lot::Mutex as PLMutex;
use s3lite_api::internal::http as xhttp;
use s3lite_api::s3_client as s3c;
use s3lite_api::internal::{auth, color, config, logger};
use s3lite_api::internal::config::api;
use s3lite_api::pkg::{certs, env};
use s3lite_api::s3_client::pkg::credentials;
use s3lite_ctx::Ctx;
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_services::first_start::spec::BootstrapSpec;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::sync::atomic::Ordering;
use crate::cmd::boot::obj::Obj;
use crate::cmd::boot::boot_warnings::BootWarnings;
use crate::cmd::boot::boot_init::wired;

/// Bucket metadata, replication resync, site replication and the federator backend (all need the bucket list).
pub(super) async fn init_bucket_services(app: App, new_object: &Obj, buckets: &[String]) {
    // Initialize bucket metadata sub-system.
    bootstrap_trace(app, "globalBucketMetadataSys.Init", async {
        let bucket_metadata_sys = wired(app.buckets.bucket_metadata_sys.as_ref(), "bucket metadata");
        let _ = bucket_metadata_sys.initialize(&GLOBAL_CONTEXT, buckets.to_vec(), Some(new_object.clone())).await; // Go ignores the returned error
    }).await;

    // initialize replication resync state.
    bootstrap_trace(app, "initResync", async {
        let _ = app.repl.replication_pool.get_value().await.map(|replication_pool| replication_pool.init_resync(&GLOBAL_CONTEXT, buckets.to_vec(), Some(new_object.clone())));
    }).await;

    // Initialize site replication manager after bucket metadata
    bootstrap_trace(app, "globalSiteReplicationSys.Init", async {
        if let Some(system) = app.repl.site_replication_sys.clone() {
            let _ = system.initialize(&GLOBAL_CONTEXT, new_object.clone()).await;
        }
    }).await;

    // Populate existing buckets to the etcd backend
    if app.cells.cfg.dns_config.read().is_some() {
        // Background this operation.
        bootstrap_trace(app, "go initFederatorBackend", async {
            let buckets = buckets.to_vec();
            tokio::spawn(async move { init_federator_backend(app, buckets).await });
        }).await;
    }
}

/// Initialize the batch job pool and its metrics.
pub(super) async fn init_batch_jobs(app: App, new_object: &Obj) {
    bootstrap_trace(app, "newBatchJobPool", async {
        app.batch.set_batch_pool(Some(new_batch_job_pool(GLOBAL_CONTEXT.clone(), new_object.clone(), 100, app)));
        *app.batch.job_metrics().metrics.write() = HashMap::new(); // globalBatchJobsMetrics = batchJobMetrics{metrics: make(map[string]*batchJobInfo)}
        {
            let new_object = new_object.clone();
            tokio::spawn(async move { app.batch.job_metrics().init(&GLOBAL_CONTEXT, &*new_object).await });
        }
        spawn_supervised("batch job metrics purge", GLOBAL_CONTEXT.to_token(), move || async move {
            app.batch.job_metrics().purge_job_metrics(&GLOBAL_CONTEXT, &app.infra, BATCH_METRICS_PURGE_INTERVAL).await
        });
    }).await;
}

/// A standard parity of 0 outside of a single-drive setup loses data on the first failed drive.
pub(super) fn warn_standard_parity(app: App, standard_parity: i32, warnings: &BootWarnings) {
    if standard_parity == 0 && !app.cells.rt.is_erasure_sd.load(Ordering::SeqCst) {
        warnings.push("The standard parity is set to 0. This can lead to data loss.");
    }
}

/// S21: the internal S3 client of the server (signed with the root credentials, over the remote-target transport).
pub(super) async fn init_server_client(app: App) -> BootResult<()> {
    let site_region = app.cells.cfg.site.read().region();
    let region = if site_region.is_empty() { "us-east-1".to_string() } else { site_region };
    bootstrap_trace(app, "globalSrvClient", async {
        let client = s3c::new(&app.cells.rt.local_node_name.read(), s3c::Options {
            creds: credentials::new_static_v4(&app.iam.active_cred.read().access_key, &app.iam.active_cred.read().secret_key, ""),
            secure: app.cells.rt.is_tls.load(Ordering::SeqCst),
            transport: app.repl.remote_target_transport.read().clone(),
            region,
            max_retries: s3c::NO_RETRIES,
            ..Default::default()
        }).or_boot_error("Unable to initialize the internal S3 client")?;
        // Add User-Agent to differentiate the requests.
        client.set_app_info("s3lite-perf-test", RELEASE_TAG);
        *app.cells.rt.srv_client.write() = Some(Arc::new(client));
        Ok(())
    }).await
}
