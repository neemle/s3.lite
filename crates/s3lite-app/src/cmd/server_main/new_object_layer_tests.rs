use crate::cmd::*;
use s3lite_api::prelude::*;
use s3lite_api::internal::config;
use s3lite_api::pkg::env;
use crate::testkit::Environment;
use std::sync::atomic::Ordering;
use sha2::{Digest, Sha256};
use s3lite_api::internal::config::notify;
use s3lite_api::internal::handlers;
use s3lite_api::internal::http as xhttp;
use s3lite_api::internal::ioutil as xioutil;
use s3lite_api::internal::logger;
use s3lite_api::pkg::certs;
use crate::testkit::{fresh_app, TempDir};
use s3lite_time::Timestamp;
use std::io::Write as _;
use s3lite_api::s3_client::pkg::set;
use std::future::Future;
use anyhow::anyhow;
use crate::testkit::{RecordedExits};
use std::time::Duration;
use crate::cmd::wire;
use s3lite_ctx::Ctx;
use super::*;
use crate::testkit::{};
use s3lite_types::cmd::EndpointCtx;
use s3lite_types::reloc::layout::PoolDisksLayout;

fn pools_of(drives: &[String]) -> EndpointServerPools {
    let layouts = vec![PoolDisksLayout { cmdline: drives.join(" "), layout: vec![drives.to_vec()] }];
    create_server_endpoints("127.0.0.1:9000", &layouts, false, &EndpointCtx::default()).expect("endpoints").0
}

fn four_drives(directory: &TempDir) -> Vec<String> {
    (1..=4).map(|number| directory.join(&format!("drive{number}"))).collect()
}

#[tokio::test]
async fn the_object_layer_is_created_over_the_drives_of_the_endpoints_and_installed_in_the_state() {
    let directory = TempDir::new("object-layer");
    let app = fresh_app();
    app.cells.rt.is_cicd.store(true, std::sync::atomic::Ordering::SeqCst);
    app.cells.rt.is_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    let pools = pools_of(&four_drives(&directory));
    *app.cells.rt.endpoints.write() = pools.clone();
    wire(app, Ctx::background());
    let objects = create_object_layer(app, &Ctx::background(), pools).await.unwrap();
    assert!(app.infra.object_layer().is_some());
    objects.shutdown(&Ctx::background()).await.unwrap();
}

#[tokio::test]
async fn a_drive_that_holds_a_volume_of_another_system_directory_is_refused_before_anything_is_written() {
    let directory = TempDir::new("foreign-volume");
    let drives = four_drives(&directory);
    std::fs::create_dir_all(format!("{}/.minio.sys", drives[2])).unwrap();
    std::fs::write(format!("{}/.minio.sys/format.json", drives[2]), "{}").unwrap();
    let pools = pools_of(&drives);
    let sys_dirs = SysDirs::standard();

    let error = refuse_foreign_volumes(&pools, &sys_dirs).unwrap_err().to_string();
    assert!(error.contains(".minio.sys") && error.contains("S3LITE_SYS_DIR"), "{error}");
    assert!(!std::path::Path::new(&format!("{}/.s3lite.sys", drives[2])).exists(), "nothing was changed on the drive");

    let app = fresh_app();
    assert!(create_object_layer(app, &Ctx::background(), pools).await.is_err());
    assert!(refuse_foreign_volumes(&pools_of(&four_drives(&TempDir::new("clean-volume"))), &sys_dirs).is_ok());
}
