use crate::cmd::*;
use super::*;
use crate::testkit::{fresh_app, Environment, TempDir};
use crate::cmd::BootError;
use crate::cmd::wire;
use crate::cmd::boot::*;
use s3lite_testkit::catch_panic;
use std::sync::atomic::AtomicUsize;
use parking_lot::Mutex as PLMutex;
use s3lite_api::internal::auth;
use s3lite_api::internal::color;
use s3lite_api::internal::config;
use s3lite_api::internal::config::api;
use s3lite_api::internal::http as xhttp;
use s3lite_api::internal::logger;
use s3lite_api::pkg::certs;
use s3lite_api::pkg::env;
use s3lite_api::prelude::*;
use s3lite_api::s3_client as s3c;
use s3lite_api::s3_client::pkg::credentials;
use s3lite_ctx::Ctx;
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_services::first_start::spec::BootstrapSpec;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::sync::atomic::Ordering;

#[tokio::test]
async fn the_stages_run_in_order_and_the_first_failure_ends_the_boot() {
    let ran = RefCell::new(Vec::new());
    in_order(vec![
        Box::pin(async {
            ran.borrow_mut().push(1);
            Ok(())
        }),
        Box::pin(async {
            ran.borrow_mut().push(2);
            Err(BootError::fatal("stage two failed", anyhow!("no")))
        }),
        Box::pin(async {
            ran.borrow_mut().push(3);
            Ok(())
        }),
    ])
    .await
    .unwrap_err();
    assert_eq!(*ran.borrow(), vec![1, 2], "the stage after the failed one never starts");
    in_order(Vec::new()).await.unwrap();
}

#[test]
fn a_stage_that_needs_the_object_layer_before_it_exists_is_a_bug_of_the_boot_order() {
    let boot = ObjectBoot {
        app: fresh_app(),
        warnings: BootWarnings::default(),
        env_bootstrap: RefCell::new(None),
        object: RefCell::new(None),
        config_error: RefCell::new(None),
    };
    let message = catch_panic(|| boot.object()).err().unwrap();
    assert!(message.contains("needs the object layer"), "{message}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_run_ends_with_an_error_when_the_object_layer_cannot_be_created() {
    let directory = TempDir::new("boot-run-refused");
    let drives: Vec<String> = (1..=4).map(|number| directory.join(&format!("drive{number}"))).collect();
    std::fs::create_dir_all(format!("{}/.minio.sys", drives[0])).unwrap();
    std::fs::write(format!("{}/.minio.sys/format.json", drives[0]), "{}").unwrap();
    let app = fresh_app();
    let layouts = vec![s3lite_types::reloc::layout::PoolDisksLayout { cmdline: drives.join(" "), layout: vec![drives.clone()] }];
    *app.cells.rt.endpoints.write() = create_server_endpoints("127.0.0.1:9000", &layouts, false, &s3lite_types::cmd::EndpointCtx::default()).expect("endpoints").0;
    wire(app, Ctx::background());
    let runner = AppRunner { app, warnings: BootWarnings::default(), env_bootstrap: None };
    let error = runner.run().await.unwrap_err().to_string();
    assert!(error.starts_with("Unable to initialize the object layer"), "{error}");
}

#[test]
fn the_web_console_is_served_from_a_directory_with_an_index_and_from_no_other() {
    let directory = std::env::temp_dir().join(format!("s3lite-console-boot-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let given = directory.to_str().unwrap();
    assert!(console_surface_for(given).is_none(), "a directory given with no index.html is a mistake and is not served");
    std::fs::write(directory.join("index.html"), "<html/>").unwrap();
    let surface = console_surface_for(given).expect("the directory holds a console");
    assert_eq!(surface.name, "console");
    // Nothing given and no `frontend/dist` next to the tests: no console.
    assert!(console_surface_for("").is_none());
    std::fs::remove_dir_all(&directory).unwrap();
}
