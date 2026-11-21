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

const TRANSITION_NOW: &str = "<LifecycleConfiguration><Rule><ID>cold</ID><Status>Enabled</Status><Filter><Prefix>cold/</Prefix></Filter><Transition><Days>0</Days><StorageClass>COLD</StorageClass></Transition></Rule></LifecycleConfiguration>";

async fn versioned_bucket(gw: &super::Gateway, stem: &str, state: &str) -> String {
    let name = gw.bucket_name(stem);
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    let versioning = format!("<VersioningConfiguration><Status>{state}</Status></VersioningConfiguration>");
    assert_eq!(Req::put(&name).query("versioning", "").body(versioning).send(gw).await.status, StatusCode::OK);
    name
}

#[test]
fn deleting_a_transitioned_object_removes_its_data_from_the_tier() {
    super::run(async {
        let tier = Tier::start().await;
        let gw = tier.source;
        for state in ["", "Enabled", "Suspended"] {
            let name = if state.is_empty() { gw.bucket_name("tier-delete") } else { versioned_bucket(gw, "tier-delete", state).await };
            if state.is_empty() {
                assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
            }
            let before = tier.stored().await;
            for key in ["one", "two"] {
                assert_eq!(Req::put(&format!("{name}/{key}")).body(format!("data of {key}")).send(gw).await.status, StatusCode::OK);
                tier.transition(&name, key).await;
            }
            assert_eq!(tier.stored().await, before + 2, "{state}: the data went to the tier");
            let one = Req::delete(&format!("{name}/one")).send(gw).await;
            assert_eq!(one.status, StatusCode::NO_CONTENT, "{state}: {}", one.shown());
            let multi = Req::post(&name).query("delete", "").body("<Delete><Object><Key>two</Key></Object></Delete>").with_md5().send(gw).await;
            assert_eq!(multi.status, StatusCode::OK, "{state}: {}", multi.shown());
            if state == "Enabled" {
                // a delete marker keeps the versions, and with them their data in the tier
                assert_eq!(tier.stored().await, before + 2);
                continue;
            }
            super::remote::eventually(&format!("{state}: the tier is emptied"), || async { tier.stored().await == before }).await;
        }
    });
}

#[test]
fn a_version_that_is_deleted_by_its_id_takes_its_tier_data_with_it() {
    super::run(async {
        let tier = Tier::start().await;
        let gw = tier.source;
        let name = versioned_bucket(gw, "tier-version", "Enabled").await;
        let before = tier.stored().await;
        let mut versions = Vec::new();
        for key in ["a", "b"] {
            let put = Req::put(&format!("{name}/{key}")).body(format!("data of {key}")).send(gw).await;
            versions.push((key, put.header("x-amz-version-id").to_string()));
            tier.transition(&name, key).await;
        }
        let (a, a_version) = &versions[0];
        let deleted = Req::delete(&format!("{name}/{a}")).query("versionId", a_version).send(gw).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.shown());
        super::remote::eventually("the data of the version leaves the tier", || async { tier.stored().await == before + 1 }).await;
        let (b, b_version) = &versions[1];
        let multi = Req::post(&name)
            .query("delete", "")
            .body(format!("<Delete><Object><Key>{b}</Key><VersionId>{b_version}</VersionId></Object></Delete>"))
            .with_md5()
            .send(gw)
            .await;
        assert_eq!(multi.status, StatusCode::OK, "{}", multi.shown());
        super::remote::eventually("the data of the second version leaves the tier", || async { tier.stored().await == before }).await;
    });
}

#[test]
fn writing_over_a_transitioned_object_frees_its_data_in_the_tier() {
    super::run(async {
        let tier = Tier::start().await;
        let gw = tier.source;
        let name = gw.bucket_name("tier-overwrite");
        assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
        let before = tier.stored().await;
        for key in ["put", "copy-target"] {
            assert_eq!(Req::put(&format!("{name}/{key}")).body("old data").send(gw).await.status, StatusCode::OK);
            tier.transition(&name, key).await;
        }
        assert_eq!(tier.stored().await, before + 2);
        assert_eq!(Req::put(&format!("{name}/put")).body("new data").send(gw).await.status, StatusCode::OK);
        assert_eq!(Req::put(&format!("{name}/source")).body("copied").send(gw).await.status, StatusCode::OK);
        let copied = Req::put(&format!("{name}/copy-target")).header("x-amz-copy-source", &format!("/{name}/source")).send(gw).await;
        assert_eq!(copied.status, StatusCode::OK, "{}", copied.shown());
        super::remote::eventually("the old data leaves the tier", || async { tier.stored().await == before }).await;
        assert_eq!(Req::get(&format!("{name}/put")).send(gw).await.body.as_ref(), b"new data");
        assert_eq!(Req::get(&format!("{name}/copy-target")).send(gw).await.body.as_ref(), b"copied");
    });
}

#[test]
fn an_object_written_under_a_transition_rule_moves_to_the_tier() {
    super::run(async {
        let tier = Tier::start().await;
        let gw = tier.source;
        let name = gw.bucket_name("tier-rule");
        assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
        let rule = Req::put(&name).query("lifecycle", "").body(TRANSITION_NOW).with_md5().send(gw).await;
        assert_eq!(rule.status, StatusCode::OK, "{}", rule.shown());
        let before = tier.stored().await;
        assert_eq!(Req::put(&format!("{name}/cold/file")).body("cold data").send(gw).await.status, StatusCode::OK);
        assert_eq!(Req::put(&format!("{name}/warm")).body("warm data").send(gw).await.status, StatusCode::OK);
        super::remote::eventually("the object matching the rule moves", || async { tier.stored().await == before + 1 }).await;
        let head = Req::head(&format!("{name}/cold/file")).send(gw).await;
        assert_eq!(head.header("x-amz-storage-class"), "COLD", "{:?}", head.headers);
        assert_eq!(Req::get(&format!("{name}/cold/file")).send(gw).await.body.as_ref(), b"cold data");
    });
}

#[test]
fn a_configuration_that_drops_the_expiry_of_a_rule_is_taken_and_a_tier_must_exist() {
    super::run(async {
        let tier = Tier::start().await;
        let gw = tier.source;
        let name = gw.bucket_name("tier-rule-swap");
        assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
        let expiring = "<LifecycleConfiguration><Rule><ID>cold</ID><Status>Enabled</Status><Filter><Prefix>cold/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>";
        let first = Req::put(&name).query("lifecycle", "").body(expiring).with_md5().send(gw).await;
        assert_eq!(first.status, StatusCode::OK, "{}", first.shown());
        let swapped = Req::put(&name).query("lifecycle", "").body(TRANSITION_NOW).with_md5().send(gw).await;
        assert_eq!(swapped.status, StatusCode::OK, "the rule keeps its id and loses its expiry: {}", swapped.shown());
        let stored = Req::get(&name).query("lifecycle", "").send(gw).await;
        assert!(stored.text().contains("<StorageClass>COLD</StorageClass>") && !stored.text().contains("<Expiration>"), "{}", stored.shown());
        let unknown_tier = TRANSITION_NOW.replace("COLD", "WARM");
        let refused = Req::put(&name).query("lifecycle", "").body(unknown_tier).with_md5().send(gw).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.shown());
    });
}

async fn upload_of(gw: &super::Gateway, target: &str, parts: &[&str]) -> (String, String) {
    let created = Req::post(target).query("uploads", "").send(gw).await;
    let id = created.element("UploadId").expect("an upload id");
    let mut document = String::new();
    for (number, data) in parts.iter().enumerate() {
        let part = Req::put(target).query("partNumber", &(number + 1).to_string()).query("uploadId", &id).body(data.to_string()).send(gw).await;
        assert_eq!(part.status, StatusCode::OK, "{}", part.shown());
        document.push_str(&format!("<Part><PartNumber>{}</PartNumber><ETag>{}</ETag></Part>", number + 1, part.header("etag")));
    }
    (id, format!("<CompleteMultipartUpload>{document}</CompleteMultipartUpload>"))
}

#[test]
fn a_completed_upload_follows_the_tier_rules_and_frees_the_data_it_replaces() {
    super::run(async {
        let tier = Tier::start().await;
        let gw = tier.source;
        let name = gw.bucket_name("tier-upload");
        assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
        let before = tier.stored().await;
        // an upload over an object whose data is in the tier
        assert_eq!(Req::put(&format!("{name}/over")).body("old data").send(gw).await.status, StatusCode::OK);
        tier.transition(&name, "over").await;
        assert_eq!(tier.stored().await, before + 1);
        let target = format!("{name}/over");
        let (id, document) = upload_of(gw, &target, &["new data"]).await;
        let done = Req::post(&target).query("uploadId", &id).body(document).send(gw).await;
        assert_eq!(done.status, StatusCode::OK, "{}", done.shown());
        super::remote::eventually("the old data leaves the tier", || async { tier.stored().await == before }).await;
        assert_eq!(Req::get(&target).send(gw).await.body.as_ref(), b"new data");
        // an upload under a rule that moves what it writes
        let rule = Req::put(&name).query("lifecycle", "").body(TRANSITION_NOW).with_md5().send(gw).await;
        assert_eq!(rule.status, StatusCode::OK, "{}", rule.shown());
        let cold = format!("{name}/cold/upload");
        let (id, document) = upload_of(gw, &cold, &["cold part"]).await;
        let done = Req::post(&cold).query("uploadId", &id).body(document).send(gw).await;
        assert_eq!(done.status, StatusCode::OK, "{}", done.shown());
        super::remote::eventually("the upload moves to the tier", || async { tier.stored().await == before + 1 }).await;
        assert_eq!(Req::get(&cold).send(gw).await.body.as_ref(), b"cold part");
    });
}
