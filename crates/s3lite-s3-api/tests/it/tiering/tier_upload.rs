use crate::tests::remote::Tier;
use crate::tests::Req;
use http::StatusCode;
use crate::tests::tiering::constants::TRANSITION_NOW;

#[test]
fn a_configuration_that_drops_the_expiry_of_a_rule_is_taken_and_a_tier_must_exist() {
    super::super::run(async {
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

async fn upload_of(gw: &super::super::Gateway, target: &str, parts: &[&str]) -> (String, String) {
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
    super::super::run(async {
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
        super::super::remote::eventually("the old data leaves the tier", || async { tier.stored().await == before }).await;
        assert_eq!(Req::get(&target).send(gw).await.body.as_ref(), b"new data");
        // an upload under a rule that moves what it writes
        let rule = Req::put(&name).query("lifecycle", "").body(TRANSITION_NOW).with_md5().send(gw).await;
        assert_eq!(rule.status, StatusCode::OK, "{}", rule.shown());
        let cold = format!("{name}/cold/upload");
        let (id, document) = upload_of(gw, &cold, &["cold part"]).await;
        let done = Req::post(&cold).query("uploadId", &id).body(document).send(gw).await;
        assert_eq!(done.status, StatusCode::OK, "{}", done.shown());
        super::super::remote::eventually("the upload moves to the tier", || async { tier.stored().await == before + 1 }).await;
        assert_eq!(Req::get(&cold).send(gw).await.body.as_ref(), b"cold part");
    });
}
