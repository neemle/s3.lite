//! The scripted endpoint of the tests and the clients that talk to it.
use s3lite_s3client::{Client, Core, Options, credentials};
use s3lite_testkit::scripted_http::{Fake, Resp};

const ACCESS_KEY: &str = "integration-access";
const SECRET_KEY: &str = "integration-secret-key";

fn options() -> Options<()> {
    let creds = credentials::new_static_v4(ACCESS_KEY, SECRET_KEY, "");
    Options {
        creds,
        region: "us-east-1".into(),
        max_retries: 2,
        ..Default::default()
    }
}

pub fn client(fake: &Fake) -> Client {
    s3lite_s3client::new(&fake.host(), options()).expect("a client")
}

pub fn core(fake: &Fake) -> Core {
    s3lite_s3client::new_core(&fake.host(), options()).expect("a client")
}

/// A server that answers every request with the same response.
pub async fn constant(response: Resp) -> Fake {
    Fake::start(move |_| response.clone()).await
}

/// The reply with the XML document of the root element.
pub fn document(root: &str, content: &str) -> Resp {
    let xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><{root}>{content}</{root}>");
    Resp::xml(200, &xml)
}
