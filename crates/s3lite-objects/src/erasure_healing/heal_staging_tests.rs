use crate::admin_types::{DRIVE_STATE_CORRUPT, DRIVE_STATE_MISSING, DRIVE_STATE_OK, HealOpts};
use crate::erasure_object::local_drive_tests::DriveDirectory;
use crate::internal::hash;
use crate::prelude::{Arc, SysDirs};
use crate::{ErasureObjects, ObjectLayerDeps, ObjectOptions, XL_STORAGE_FORMAT_FILE, new_ns_lock};
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_types::reloc::readers::new_put_obj_reader;
use std::io::Cursor;
use tokio::io::AsyncReadExt;

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_deep_scan_retry_leaves_no_staged_shards_from_either_pass() {
    let object = ObjectRef::new("reports", "report.csv");
    let drives: Vec<_> = (0..4).map(|_| DriveDirectory::create(object.bucket)).collect();
    let sys = SysDirs::standard();
    for (directory, _) in &drives {
        std::fs::create_dir_all(directory.0.join(sys.tmp())).unwrap();
    }
    let disks: Vec<_> = drives.iter().map(|(_, disk)| Some(disk.clone())).collect();
    let endpoints: Vec<_> = drives.iter().map(|(_, disk)| disk.endpoint()).collect();
    let set = ErasureObjects {
        set_drive_count: disks.len(),
        default_parity_count: 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(move || disks.clone()),
        get_lockers: Arc::new(|| (Vec::new(), String::new())),
        get_endpoints: Arc::new(move || endpoints.clone()),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: ObjectLayerDeps::standalone(),
    };
    let ctx = Ctx::background();
    let data: Vec<_> = (0..768 * 1024).map(|offset| (offset % 251) as u8).collect();
    let source = hash::new_reader(
        &ctx,
        Box::new(hash::PlainReader(Box::new(Cursor::new(data.clone())))),
        hash::Options {
            size: data.len() as i64,
            actual_size: data.len() as i64,
            ..Default::default()
        },
    )
    .unwrap();
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let written = set
        .put_object(
            object.bucket,
            object.object,
            &mut new_put_obj_reader(Arc::new(source)),
            options.clone(),
        )
        .await
        .unwrap();
    let version = ObjectOptions {
        version_id: written.version_id,
        ..options
    };
    let (file, _, _) = set
        .get_object_file_info(object.bucket, object.object, &version, false)
        .await
        .unwrap();
    assert!(!file.inline_data());

    let corrupted = file.erasure.distribution.iter().position(|index| *index == 1).unwrap();
    let missing = file.erasure.distribution.iter().position(|index| *index == 2).unwrap();
    let path = |disk: usize| {
        let (directory, _) = &drives[disk];
        directory.0.join(object.bucket).join(object.object)
    };
    let part = path(corrupted).join(&file.data_dir).join("part.1");
    let mut bytes = std::fs::read(&part).unwrap();
    bytes[0] ^= 0xff;
    std::fs::write(part, bytes).unwrap();
    std::fs::remove_file(path(missing).join(XL_STORAGE_FORMAT_FILE)).unwrap();

    let (healed, error) = set
        .heal_object(&ctx, object, &version.version_id, HealOpts::default())
        .await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(healed.before.drives[corrupted].state, DRIVE_STATE_CORRUPT);
    assert_eq!(healed.before.drives[missing].state, DRIVE_STATE_MISSING);
    assert!(healed.after.drives.iter().all(|drive| drive.state == DRIVE_STATE_OK));
    let mut opened = set
        .get_object_n_info(object, None, &::http::HeaderMap::new(), version)
        .await
        .unwrap();
    let mut recovered = Vec::new();
    opened.reader.read_to_end(&mut recovered).await.unwrap();
    assert_eq!(recovered, data);
    for (directory, _) in &drives {
        let remaining: Vec<_> = std::fs::read_dir(directory.0.join(sys.tmp()))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter_map(|name| uuid::Uuid::parse_str(name.to_str()?).ok())
            .collect();
        assert!(remaining.is_empty(), "heal left temporary shards in {remaining:?}");
    }
}
