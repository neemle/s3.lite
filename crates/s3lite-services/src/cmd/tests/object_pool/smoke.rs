use super::fixture::TestServer;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectLayer, ObjectOptions};

#[tokio::test(flavor = "multi_thread")]
async fn an_object_round_trips_through_a_four_drive_server() {
    let server = TestServer::start("smoke").await;
    server.make_bucket("bucket").await;
    let info = server.put_object("bucket", "key", b"hello object").await;
    assert_eq!(info.size, 12);
    let ctx = Ctx::background();
    let found = server.objects().get_object_info(&ctx, "bucket", "key", ObjectOptions::default()).await.unwrap();
    assert_eq!(found.e_tag, info.e_tag);
}
