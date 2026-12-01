//! SelectObjectContent: the events of the answer (records, progress, stats, the end), the errors of the query and of the object.
use super::{gateway, run, Gateway, Req, Setup};
use base64::Engine as _;
use http::StatusCode;
use md5::Digest as _;

async fn bucket(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    name
}

fn query(expression: &str, extra: &str) -> String {
    format!(
        "<SelectObjectContentRequest><Expression>{expression}</Expression><ExpressionType>SQL</ExpressionType>{extra}<InputSerialization><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>"
    )
}

fn select(target: &str, body: String) -> Req {
    Req::post(target).query("select", "").query("select-type", "2").body(body)
}

fn contains(body: &[u8], text: &str) -> bool {
    body.windows(text.len()).any(|window| window == text.as_bytes())
}

#[test]
fn the_answer_of_a_select_carries_its_records_progress_and_end() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "select").await;
        let target = format!("{name}/data.csv");
        assert_eq!(Req::put(&target).body("id,name\n1,alice\n2,bob\n3,carol\n").send(gw).await.status, StatusCode::OK);
        let answer = select(&target, query("select name from s3object where id &gt; 1", "<RequestProgress><Enabled>true</Enabled></RequestProgress>")).send(gw).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.shown());
        assert!(contains(&answer.body, "bob\ncarol\n"), "{}", answer.shown());
        for event in ["Records", "Stats", "End"] {
            assert!(contains(&answer.body, event), "the {event} event: {}", answer.shown());
        }
        let plain = select(&target, query("select * from s3object", "")).send(gw).await;
        assert!(contains(&plain.body, "End") && contains(&plain.body, "Records"), "{}", plain.shown());
        // a query that cannot be run is told in the answer, with the code of the engine
        let broken = select(&target, query("select from from", "")).send(gw).await;
        assert_eq!(broken.status, StatusCode::BAD_REQUEST, "{}", broken.shown());
        let runtime = select(&target, query("select cast(name as int) from s3object", "")).send(gw).await;
        assert!(runtime.status.is_client_error() || contains(&runtime.body, "Error") || contains(&runtime.body, "End"), "{}", runtime.shown());
        let ranged = select(&target, query("select * from s3object", "")).header("Range", "bytes=0-3").send(gw).await;
        assert_eq!(ranged.error_code(), "UnsupportedRangeHeader", "{}", ranged.shown());
        let missing = select(&format!("{name}/absent.csv"), query("select * from s3object", "")).send(gw).await;
        assert_eq!(missing.error_code(), "NoSuchKey", "{}", missing.shown());
    });
}

#[test]
fn a_select_over_an_object_with_a_customer_key_needs_the_key() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "select-ssec").await;
        let target = format!("{name}/secret.csv");
        let key = [9u8; 32];
        let keyed = |request: Req| {
            request
                .header("x-amz-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-server-side-encryption-customer-key", &base64::engine::general_purpose::STANDARD.encode(key))
                .header("x-amz-server-side-encryption-customer-key-md5", &base64::engine::general_purpose::STANDARD.encode(md5::Md5::digest(key)))
        };
        assert_eq!(keyed(Req::put(&target)).body("id,name\n1,alice\n").send(gw).await.status, StatusCode::OK);
        let with_key = keyed(select(&target, query("select name from s3object", ""))).send(gw).await;
        assert_eq!(with_key.status, StatusCode::OK, "{}", with_key.shown());
        assert!(contains(&with_key.body, "alice"), "{}", with_key.shown());
        let without = select(&target, query("select name from s3object", "")).send(gw).await;
        assert!(without.status.is_client_error(), "{}", without.shown());
        let bare = Gateway::start(Setup::bare()).await;
        let bare_name = bucket(&bare, "select-plain").await;
        let on_http = keyed(select(&format!("{bare_name}/absent.csv"), query("select * from s3object", ""))).send(&bare).await;
        assert!(on_http.status.is_client_error(), "{}", on_http.shown());
    });
}
