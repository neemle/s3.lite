//! Objects whose data lives in a tier: they are read from there, and a restore brings the data back or evaluates a query over it.
use super::remote::Tier;
use super::Req;
use http::StatusCode;

#[test]
fn a_transitioned_object_is_read_from_its_tier_and_restored() {
    super::run(async {
        let tier = Tier::start().await;
        let gw = tier.source;
        let name = gw.bucket_name("tiered");
        assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
        let key = format!("{name}/cold.txt");
        assert_eq!(Req::put(&key).body("data that went to the tier").send(gw).await.status, StatusCode::OK);
        tier.transition(&name, "cold.txt").await;
        let head = Req::head(&key).send(gw).await;
        assert_eq!(head.status, StatusCode::OK, "{}", head.shown());
        assert_eq!(head.header("x-amz-storage-class"), "COLD");
        let got = Req::get(&key).send(gw).await;
        assert_eq!(got.status, StatusCode::OK, "{}", got.shown());
        assert_eq!(got.body.as_ref(), b"data that went to the tier");
        let ranged = Req::get(&key).header("Range", "bytes=5-8").send(gw).await;
        assert_eq!(ranged.body.as_ref(), b"that", "{}", ranged.shown());
        let restored = Req::post(&key).query("restore", "").body("<RestoreRequest><Days>1</Days></RestoreRequest>").send(gw).await;
        assert_eq!(restored.status, StatusCode::OK, "{}", restored.shown());
        let mut head = Req::head(&key).send(gw).await;
        for _ in 0..200 {
            if head.header("x-amz-restore").contains("ongoing-request=\"false\"") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            head = Req::head(&key).send(gw).await;
        }
        assert!(head.header("x-amz-restore").contains("ongoing-request=\"false\""), "{:?}", head.headers);
        let renewed = Req::post(&key).query("restore", "").body("<RestoreRequest><Days>2</Days></RestoreRequest>").send(gw).await;
        assert_eq!(renewed.status, StatusCode::OK, "{}", renewed.shown());
    });
}

const RESTORE_ONE_DAY: &str = "<RestoreRequest><Days>1</Days></RestoreRequest>";

/// A gateway with the tier and an object `cold.csv` whose data is in it.
async fn transitioned(faulty: bool) -> (Tier, String, Option<std::sync::Arc<super::FaultyObjects>>) {
    let tier = Tier::start().await;
    let gw = tier.source;
    let faults = faulty.then(|| super::FaultyObjects::install(gw.state));
    let name = gw.bucket_name("tiered");
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    assert_eq!(Req::put(&format!("{name}/cold.csv")).body("id,name\n1,a\n2,b\n").send(gw).await.status, StatusCode::OK);
    tier.transition(&name, "cold.csv").await;
    (tier, name, faults)
}

#[test]
fn a_restore_request_that_cannot_be_served_is_refused_with_its_reason() {
    super::run(async {
        let (tier, name, faults) = transitioned(true).await;
        let (gw, faults) = (tier.source, faults.expect("a faulty layer"));
        let key = format!("{name}/cold.csv");
        let empty = Req::post(&key).query("restore", "").send(gw).await;
        assert_eq!(empty.error_code(), "EmptyRequestBody", "{}", empty.shown());
        for (what, document) in [
            ("no days", "<RestoreRequest></RestoreRequest>"),
            ("an output location of a native restore", "<RestoreRequest><Days>1</Days><OutputLocation><S3><BucketName>b</BucketName><Prefix>p</Prefix></S3></OutputLocation></RestoreRequest>"),
            ("select parameters of a native restore", "<RestoreRequest><Days>1</Days><SelectParameters><InputSerialization><CSV/></InputSerialization><ExpressionType>SQL</ExpressionType><Expression>SELECT * FROM S3Object</Expression><OutputSerialization><CSV/></OutputSerialization></SelectParameters></RestoreRequest>"),
            ("a select without a place for the result", "<RestoreRequest><Type>SELECT</Type><SelectParameters><InputSerialization><CSV/></InputSerialization><ExpressionType>SQL</ExpressionType><Expression>SELECT * FROM S3Object</Expression><OutputSerialization><CSV/></OutputSerialization></SelectParameters></RestoreRequest>"),
            ("a result without a prefix", "<RestoreRequest><Type>SELECT</Type><SelectParameters><InputSerialization><CSV/></InputSerialization><ExpressionType>SQL</ExpressionType><Expression>SELECT * FROM S3Object</Expression><OutputSerialization><CSV/></OutputSerialization></SelectParameters><OutputLocation><S3><BucketName>nowhere-bucket</BucketName></S3></OutputLocation></RestoreRequest>"),
            ("a select without parameters", "<RestoreRequest><Days>1</Days><Type>SELECT</Type></RestoreRequest>"),
        ] {
            let refused = Req::post(&key).query("restore", "").body(document).send(gw).await;
            assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{what}: {}", refused.shown());
        }
        faults.fail_with("restore_request", || anyhow::Error::new(s3lite_types::cmd::RestoreError::RestoreInProgress));
        let busy = Req::post(&key).query("restore", "").body(RESTORE_ONE_DAY).send(gw).await;
        assert_eq!(busy.error_code(), "RestoreAlreadyInProgress", "{}", busy.shown());
        faults.fail_with("restore_request", || anyhow::Error::new(s3lite_types::cmd::InvalidObjectState::default()));
        let state = Req::post(&key).query("restore", "").body(RESTORE_ONE_DAY).send(gw).await;
        assert_eq!(state.error_code(), "InvalidObjectState", "{}", state.shown());
        faults.fail_with("restore_request", || anyhow::Error::new(s3lite_types::cmd::MethodNotAllowed::default()));
        let method = Req::post(&key).query("restore", "").body(RESTORE_ONE_DAY).send(gw).await;
        assert_eq!(method.error_code(), "InvalidObjectState", "{}", method.shown());
        faults.fail_with("restore_request", || anyhow::anyhow!("read quorum"));
        let quorum = Req::post(&key).query("restore", "").body(RESTORE_ONE_DAY).send(gw).await;
        assert_eq!(quorum.status, StatusCode::INTERNAL_SERVER_ERROR, "{}", quorum.shown());
        faults.heal("restore_request");
        faults.fail("get_object_info");
        let unread = Req::post(&key).query("restore", "").body(RESTORE_ONE_DAY).send(gw).await;
        assert_eq!(unread.status, StatusCode::INTERNAL_SERVER_ERROR, "{}", unread.shown());
    });
}

#[test]
fn a_restore_whose_background_work_fails_is_logged_and_the_reply_stands() {
    super::run(async {
        let (tier, name, faults) = transitioned(true).await;
        let (gw, faults) = (tier.source, faults.expect("a faulty layer"));
        let key = format!("{name}/cold.csv");
        let called = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let seen = called.clone();
        faults.fail_with("restore_transitioned_object", move || {
            seen.store(true, std::sync::atomic::Ordering::SeqCst);
            anyhow::anyhow!("the tier is gone")
        });
        let restored = Req::post(&key).query("restore", "").body(RESTORE_ONE_DAY).send(gw).await;
        assert_eq!(restored.status, StatusCode::OK, "{}", restored.shown());
        for _ in 0..200 {
            if called.load(std::sync::atomic::Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert!(called.load(std::sync::atomic::Ordering::SeqCst), "the restore worker ran");
        let head = Req::head(&key).send(gw).await;
        assert!(!head.header("x-amz-restore").contains("ongoing-request=\"false\""), "nothing was restored: {:?}", head.headers);
    });
}

#[test]
fn a_select_restore_reads_the_tier_and_names_where_the_result_goes() {
    super::run(async {
        let (tier, name, _) = transitioned(false).await;
        let gw = tier.source;
        let key = format!("{name}/cold.csv");
        let (sender, mut receiver) = tokio::sync::mpsc::channel(64);
        let stop = tokio_util::sync::CancellationToken::new();
        tier.remote.gateway.state.tele.trace.subscribe(s3lite_services::admin_types::TRACE_S3, sender, stop.clone(), None).expect("subscribed");
        let document = format!(
            "<RestoreRequest><Type>SELECT</Type><Tier>Standard</Tier><Description>count</Description><SelectParameters><InputSerialization><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV></InputSerialization><ExpressionType>SQL</ExpressionType><Expression>SELECT * FROM S3Object</Expression><OutputSerialization><CSV/></OutputSerialization></SelectParameters><OutputLocation><S3><BucketName>{name}</BucketName><Prefix>results</Prefix><Encryption><EncryptionType>AES256</EncryptionType></Encryption></S3></OutputLocation></RestoreRequest>"
        );
        let started = Req::post(&key).query("restore", "").body(document).send(gw).await;
        assert_eq!(started.status, StatusCode::OK, "{}", started.shown());
        assert!(started.header("x-amz-restore-output-path").starts_with(&format!("{name}/results/")), "{:?}", started.headers);
        let mut read_from_tier = false;
        while let Ok(Some(info)) = tokio::time::timeout(std::time::Duration::from_secs(10), receiver.recv()).await {
            if info.func_name == "s3.GetObject" {
                read_from_tier = true;
                break;
            }
        }
        stop.cancel();
        assert!(read_from_tier, "the select reads the object from the tier");
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let head = Req::head(&key).send(gw).await;
        assert!(!head.header("x-amz-restore").contains("ongoing-request=\"false\""), "a select restore leaves the object in its tier: {:?}", head.headers);
    });
}
