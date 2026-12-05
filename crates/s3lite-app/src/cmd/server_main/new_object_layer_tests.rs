use crate::cmd::server_main::initialize_server::refuse_foreign_volumes;
use crate::cmd::*;
use s3lite_api::prelude::*;
use crate::testkit::{fresh_app, TempDir};
use crate::cmd::wire;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::vendor::Vendor;
use super::*;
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
    std::fs::create_dir_all(format!("{}/.acme.sys", drives[2])).unwrap();
    std::fs::write(format!("{}/.acme.sys/format.json", drives[2]), "{}").unwrap();
    let pools = pools_of(&drives);
    let default = Vendor::default();
    let sys_dirs = SysDirs::for_vendor(&default);

    let error = refuse_foreign_volumes(&pools, &sys_dirs, &default).unwrap_err().to_string();
    assert!(error.contains(".acme.sys") && error.contains("VENDOR_COMPAT=s3lite") && error.contains("VENDOR_COMPAT=acme"), "{error}");
    assert!(!std::path::Path::new(&format!("{}/.s3lite.sys", drives[2])).exists(), "nothing was changed on the drive");

    let app = fresh_app();
    assert!(create_object_layer(app, &Ctx::background(), pools).await.is_err());
    assert!(refuse_foreign_volumes(&pools_of(&four_drives(&TempDir::new("clean-volume"))), &sys_dirs, &default).is_ok());
}

#[test]
fn the_same_drives_are_open_under_the_vendor_that_wrote_them_and_refused_under_the_default() {
    let directory = TempDir::new("foreign-volume-profiles");
    let drives = four_drives(&directory);
    let acme = Vendor::new("acme").unwrap();
    std::fs::create_dir_all(format!("{}/{}", drives[0], acme.sys_volume())).unwrap();
    let pools = pools_of(&drives);

    assert!(refuse_foreign_volumes(&pools, &SysDirs::for_vendor(&acme), &acme).is_ok(), "the profile that wrote the drive opens it");
    let default = Vendor::default();
    assert!(refuse_foreign_volumes(&pools, &SysDirs::for_vendor(&default), &default).is_err(), "the default profile does not");

    // and the other way round: data of the default profile is refused under another vendor name
    std::fs::remove_dir_all(format!("{}/{}", drives[0], acme.sys_volume())).unwrap();
    std::fs::create_dir_all(format!("{}/{}", drives[1], default.sys_volume())).unwrap();
    let error = refuse_foreign_volumes(&pools, &SysDirs::for_vendor(&acme), &acme).unwrap_err().to_string();
    assert!(error.contains(".s3lite.sys") && error.contains("VENDOR_COMPAT=acme") && error.contains("VENDOR_COMPAT=s3lite"), "{error}");
}

#[tokio::test]
async fn a_new_pool_without_enough_drives_for_the_existing_parity_prevents_startup() {
    let directory = TempDir::new("incompatible-parity");
    let first_pool = four_drives(&directory);
    let new_pool = vec![directory.join("extension-a"), directory.join("extension-b")];
    let layouts = [first_pool, new_pool].map(|drives| PoolDisksLayout {
        cmdline: drives.join(" "), layout: vec![drives],
    });
    let pools = create_server_endpoints("127.0.0.1:9000", &layouts, false, &EndpointCtx::default()).unwrap().0;
    let app = fresh_app();
    app.cells.rt.is_cicd.store(true, std::sync::atomic::Ordering::SeqCst);
    app.cells.rt.is_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    *app.cells.rt.endpoints.write() = pools.clone();
    wire(app, Ctx::background());

    let error = tokio::time::timeout(Duration::from_secs(10), create_object_layer(app, &Ctx::background(), pools))
        .await.unwrap().err().expect("both pools must support the same parity");
    assert!(error.to_string().contains("parity 2 should be less than or equal to 1"), "{error:#}");
    assert!(app.infra.object_layer().is_none());
}
