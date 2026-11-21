//! A bucket that replicates to a second server: the objects and deletes that reach the target, and the reads and tagging calls
//! that go to the target for an object the source does not hold.
use super::remote::Pair;
use super::Req;
use http::StatusCode;

const TAGS: &str = "<Tagging><TagSet><Tag><Key>k</Key><Value>v</Value></Tag></TagSet></Tagging>";

#[test]
fn an_object_and_its_delete_reach_the_target() {
    super::run(async {
        let pair = Pair::start("repl").await;
        let put = Req::put(&pair.key("doc.txt")).header("x-amz-meta-owner", "alice").header("x-amz-tagging", "k=v").body("replicated data").send(pair.source).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        assert_eq!(put.header("x-amz-replication-status"), "", "a put answers before the replication");
        pair.wait_for_status("doc.txt", "COMPLETED").await;
        let copy = Req::get(&pair.remote_key("doc.txt")).send(pair.remote.gateway).await;
        assert_eq!(copy.body.as_ref(), b"replicated data", "{}", copy.shown());
        assert_eq!(copy.header("x-amz-meta-owner"), "alice");
        assert_eq!(copy.header("x-amz-replication-status"), "REPLICA");
        let deleted = Req::delete(&pair.key("doc.txt")).send(pair.source).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.shown());
        assert_eq!(deleted.header("x-amz-delete-marker"), "true");
        let mut gone = Req::get(&pair.remote_key("doc.txt")).send(pair.remote.gateway).await;
        for _ in 0..200 {
            if gone.status == StatusCode::NOT_FOUND {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            gone = Req::get(&pair.remote_key("doc.txt")).send(pair.remote.gateway).await;
        }
        assert_eq!(gone.status, StatusCode::NOT_FOUND, "the delete marker reached the target: {}", gone.shown());
    });
}

#[test]
fn an_object_the_source_does_not_hold_is_read_from_the_target() {
    super::run(async {
        let pair = Pair::start("proxy").await;
        let stored = Req::put(&pair.remote_key("only-there.txt")).header("x-amz-tagging", "k=v").body("held by the target").send(pair.remote.gateway).await;
        assert_eq!(stored.status, StatusCode::OK, "{}", stored.shown());
        let got = Req::get(&pair.key("only-there.txt")).send(pair.source).await;
        assert_eq!(got.status, StatusCode::OK, "{}", got.shown());
        assert_eq!(got.body.as_ref(), b"held by the target");
        let head = Req::head(&pair.key("only-there.txt")).send(pair.source).await;
        assert_eq!(head.status, StatusCode::OK, "{}", head.shown());
        assert_eq!(head.header("content-length"), "18");
        let ranged = Req::get(&pair.key("only-there.txt")).header("Range", "bytes=0-3").send(pair.source).await;
        assert_eq!(ranged.status, StatusCode::PARTIAL_CONTENT, "{}", ranged.shown());
        assert_eq!(ranged.body.as_ref(), b"held");
        let tags = Req::get(&pair.key("only-there.txt")).query("tagging", "").send(pair.source).await;
        assert_eq!(tags.status, StatusCode::OK, "{}", tags.shown());
        assert!(tags.text().contains("<Key>k</Key>"), "{}", tags.shown());
        let tagged = Req::put(&pair.key("only-there.txt")).query("tagging", "").body(TAGS).send(pair.source).await;
        assert_eq!(tagged.status, StatusCode::OK, "{}", tagged.shown());
        assert_eq!(tagged.header("x-minio-tagging-proxied"), "true");
        let untagged = Req::delete(&pair.key("only-there.txt")).query("tagging", "").send(pair.source).await;
        assert!(untagged.status.is_success(), "{}", untagged.shown());
        let absent = Req::get(&pair.key("nowhere.txt")).send(pair.source).await;
        assert_eq!(absent.error_code(), "NoSuchKey", "{}", absent.shown());
        assert_eq!(Req::head(&pair.key("nowhere.txt")).send(pair.source).await.status, StatusCode::NOT_FOUND);
        assert_eq!(Req::get(&pair.key("nowhere.txt")).query("tagging", "").send(pair.source).await.error_code(), "NoSuchKey");
        assert_eq!(Req::put(&pair.key("nowhere.txt")).query("tagging", "").body(TAGS).send(pair.source).await.error_code(), "NoSuchKey");
    });
}
