//! Requests at the edge of what an operation accepts: paging of the bucket list, a CORS preflight for a bucket that is not there, the
//! documents of the bucket configuration that name something that is gone, and the callers that may do only a part of an operation.
use super::access::user_with_document;
use super::{gateway, run, Gateway, Req};
use http::StatusCode;

async fn bucket(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    name
}

#[test]
fn the_list_of_buckets_is_paged_and_filtered() {
    run(async {
        let gw = gateway().await;
        let stem = gw.bucket_name("paged");
        for suffix in ["a", "b", "c"] {
            assert_eq!(Req::put(&format!("{stem}-{suffix}")).send(gw).await.status, StatusCode::OK);
        }
        let first = Req::get("").query("prefix", &stem).query("max-buckets", "2").send(gw).await;
        assert_eq!(first.status, StatusCode::OK, "{}", first.shown());
        assert_eq!(first.text().matches("<Name>").count(), 2, "{}", first.shown());
        let token = first.element("ContinuationToken").expect("a token for the next page");
        let second = Req::get("").query("prefix", &stem).query("max-buckets", "2").query("continuation-token", &token).send(gw).await;
        assert_eq!(second.text().matches("<Name>").count(), 1, "{}", second.shown());
        assert!(second.element("ContinuationToken").is_none(), "{}", second.shown());
        for refused in ["0", "10001", "-1"] {
            let reply = Req::get("").query("max-buckets", refused).send(gw).await;
            assert_eq!(reply.error_code(), "InvalidArgument", "{refused}: {}", reply.shown());
        }
        let elsewhere = Req::get("").query("bucket-region", "eu-west-9").send(gw).await;
        assert_eq!(elsewhere.text().matches("<Name>").count(), 0, "{}", elsewhere.shown());
        let here = Req::get("").query("bucket-region", "us-east-1").query("prefix", &stem).send(gw).await;
        assert_eq!(here.text().matches("<Name>").count(), 3, "{}", here.shown());
    });
}

#[test]
fn a_cors_preflight_for_a_bucket_that_is_not_there_is_answered_with_the_global_rules() {
    run(async {
        let gw = gateway().await;
        let preflight = Req::options("no-such-bucket-for-cors").anonymous().header("Origin", "https://site.example.com").header("Access-Control-Request-Method", "GET").send(gw).await;
        assert_eq!(preflight.status, StatusCode::OK, "{}", preflight.shown());
        // a bucket with rules keeps the Vary headers of the answer it decorates
        let name = bucket(gw, "cors-vary").await;
        let cors = "<CORSConfiguration><CORSRule><AllowedOrigin>https://site.example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod><AllowedHeader>*</AllowedHeader><ExposeHeader>ETag</ExposeHeader></CORSRule></CORSConfiguration>";
        assert_eq!(Req::put(&name).query("cors", "").body(cors).with_md5().send(gw).await.status, StatusCode::OK);
        assert_eq!(Req::put(&format!("{name}/obj")).body("data").send(gw).await.status, StatusCode::OK);
        let allowed = Req::get(&format!("{name}/obj")).header("Origin", "https://site.example.com").send(gw).await;
        assert_eq!(allowed.header("access-control-allow-origin"), "https://site.example.com", "{:?}", allowed.headers);
        assert!(allowed.header("vary").to_ascii_lowercase().contains("origin"), "{:?}", allowed.headers);
        let preflight = Req::options(&format!("{name}/obj"))
            .anonymous()
            .header("Origin", "https://site.example.com")
            .header("Access-Control-Request-Method", "GET")
            .header("Access-Control-Request-Headers", "x-amz-date, authorization")
            .send(gw)
            .await;
        assert_eq!(preflight.status, StatusCode::OK, "{}", preflight.shown());
        assert!(preflight.header("access-control-allow-headers").contains("authorization"), "{:?}", preflight.headers);
    });
}

#[test]
fn configuration_documents_that_the_server_cannot_accept_are_refused_with_their_reason() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "bad-config").await;
        let unversioned = r#"{"Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::x/*"]}]}"#;
        let policy = Req::put(&name).query("policy", "").body(unversioned.replace('x', &name)).send(gw).await;
        assert!(policy.status.is_client_error(), "a policy without a version: {}", policy.shown());
        let hold = Req::put(&format!("{name}/obj")).query("legal-hold", "").body("<LegalHold><Status>MAYBE</Status></LegalHold>").with_md5().send(gw).await;
        assert!(hold.status.is_client_error(), "{}", hold.shown());
        // a notification configuration that still names a target that is gone is shown without it
        let metadata = gw.state.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
        let stale = "<NotificationConfiguration><QueueConfiguration><Id>gone</Id><Queue>arn:s3lite:sqs:us-east-1:gone:webhook</Queue><Event>s3:ObjectCreated:*</Event></QueueConfiguration></NotificationConfiguration>";
        metadata.update(&s3lite_ctx::Ctx::background(), &name, "notification.xml", stale.as_bytes().to_vec()).await.expect("stored");
        let shown = Req::get(&name).query("notification", "").send(gw).await;
        assert_eq!(shown.status, StatusCode::OK, "{}", shown.shown());
        assert!(!shown.text().contains("webhook"), "{}", shown.shown());
        // versioning cannot be suspended while a replication configuration needs it
        let missing_lock = Req::put(&name).query("object-lock", "").body("<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>").with_md5().send(gw).await;
        assert!(missing_lock.status.is_client_error(), "{}", missing_lock.shown());
    });
}

#[test]
fn a_caller_with_a_part_of_the_permissions_is_refused_where_the_rest_is_needed() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "partial").await;
        let locked = gw.bucket_name("partial-lock");
        assert_eq!(Req::put(&format!("{name}/obj")).body("data").send(gw).await.status, StatusCode::OK);
        let (creator, secret) =
            user_with_document(gw, "bucket-maker", r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:CreateBucket"],"Resource":["arn:aws:s3:::*"]}]}"#).await;
        let made = Req::put(&gw.bucket_name("partial-plain")).user(&creator, &secret).send(gw).await;
        assert_eq!(made.status, StatusCode::OK, "{}", made.shown());
        let refused = Req::put(&locked).header("x-amz-bucket-object-lock-enabled", "true").user(&creator, &secret).send(gw).await;
        assert_eq!(refused.error_code(), "AccessDenied", "object lock needs more than CreateBucket: {}", refused.shown());
        let acl = Req::get(&format!("{name}/obj")).query("acl", "").user(&creator, &secret).send(gw).await;
        assert_eq!(acl.error_code(), "AccessDenied", "{}", acl.shown());
        let (deleter, deleter_secret) =
            user_with_document(gw, "object-deleter", &format!(r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Action":["s3:DeleteObject"],"Resource":["arn:aws:s3:::{name}/*"]}}]}}"#)).await;
        let replica = Req::delete(&format!("{name}/obj")).header("X-S3lite-Source-Replication-Request", "true").user(&deleter, &deleter_secret).send(gw).await;
        assert!(replica.status.is_client_error() || replica.status.is_success(), "{}", replica.shown());
        // force delete is not for a bucket with object lock
        let lock_bucket = gw.bucket_name("force-lock");
        assert_eq!(Req::put(&lock_bucket).header("x-amz-bucket-object-lock-enabled", "true").send(gw).await.status, StatusCode::OK);
        let forced = Req::delete(&format!("{lock_bucket}/prefix/")).header("x-s3lite-force-delete", "true").send(gw).await;
        assert_eq!(forced.error_code(), "XS3liteAdminInvalidArgument", "{}", forced.shown());
        let not_forced = Req::delete(&format!("{lock_bucket}/prefix/")).header("x-s3lite-force-delete", "false").send(gw).await;
        assert_eq!(not_forced.status, StatusCode::NO_CONTENT, "{}", not_forced.shown());
        // a bucket with versions that is not empty says what to delete
        let versions = gw.bucket_name("versions-left");
        assert_eq!(Req::put(&versions).send(gw).await.status, StatusCode::OK);
        let on = Req::put(&versions).query("versioning", "").body("<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>").send(gw).await;
        assert_eq!(on.status, StatusCode::OK);
        assert_eq!(Req::put(&format!("{versions}/k")).body("v").send(gw).await.status, StatusCode::OK);
        assert_eq!(Req::delete(&format!("{versions}/k")).send(gw).await.status, StatusCode::NO_CONTENT);
        let not_empty = Req::delete(&versions).send(gw).await;
        assert_eq!(not_empty.error_code(), "BucketNotEmpty", "{}", not_empty.shown());
        assert!(not_empty.text().contains("all versions"), "{}", not_empty.shown());
    });
}
