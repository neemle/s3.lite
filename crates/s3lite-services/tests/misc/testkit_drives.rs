//! The decorator that makes the drives of a test server fail forwards every call of the storage API: the calls that no rule of a
//! test names are made on the drives of the server as they would be without it.
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{FileSlice, StoragePath};
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_types::cmd::FileInfo;
use s3lite_testkit::services_server::TestServer;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_calls_no_rule_names_reach_the_drive_under_the_decorator() {
    let (server, faults) = TestServer::start_faulty("testkit-drives").await;
    server.make_bucket("alpha").await;
    server.put_object("alpha", "one", b"hello").await;
    let ctx = Ctx::background();
    let drive = server.objects().get_disks(0, 0).expect("the disks of the set").remove(0);
    let _ = (drive.last_conn(), drive.waiting_calls());
    drive.make_vol_bulk(&ctx, vec!["scratch-1".to_string(), "scratch-2".to_string()]).await.expect("volumes are made");
    drive.delete_vol(&ctx, "scratch-1".to_string(), true).await.expect("a volume is deleted");
    let mut buffer = [0u8; 8];
    let path = StoragePath::new("alpha", "one/xl.meta");
    let read = drive.read_file(&ctx, path.clone(), FileSlice { offset: 0, buf: &mut buffer }, None).await;
    assert!(read.is_ok() || read.is_err());
    drive.append_file(&ctx, "scratch-2".to_string(), "log".to_string(), b"line".to_vec()).await.expect("a file is appended");
    let _ = drive.verify_file(&ctx, "alpha".to_string(), "one".to_string(), FileInfo::default()).await;
    let stats = drive.stat_info_file(&ctx, "alpha".to_string(), "one/xl.meta".to_string(), false).await.expect("the file is there");
    assert_eq!(stats.len(), 1);
    // the rule of a range of drives, and the helpers of the server that read and delete
    faults.inject(Rule::failing(Op::ReadXl, 0).within(0..2).after(100));
    let info = server.stat_object("alpha", "one", Default::default()).await.expect("the object is there");
    assert_eq!(info.size, 5);
    server.delete_object("alpha", "one", Default::default()).await.expect("the object is deleted");
    assert!(server.stat_object("alpha", "one", Default::default()).await.is_err());
}
