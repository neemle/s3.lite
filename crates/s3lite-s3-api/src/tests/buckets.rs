use super::{gateway, run, Req};
use http::StatusCode;

#[test]
fn a_bucket_is_created_listed_and_deleted() {
    run(async {
        let gw = gateway().await;
        let bucket = gw.bucket_name("basic");
        let created = Req::put(&bucket).send(gw).await;
        assert_eq!(created.status, StatusCode::OK, "{}", created.shown());
        let head = Req::head(&bucket).send(gw).await;
        assert_eq!(head.status, StatusCode::OK);
        let listed = Req::get("").send(gw).await;
        assert!(listed.text().contains(&format!("<Name>{bucket}</Name>")), "{}", listed.shown());
        let deleted = Req::delete(&bucket).send(gw).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT);
        assert_eq!(Req::head(&bucket).send(gw).await.status, StatusCode::NOT_FOUND);
    });
}
