//! The metadata service of an instance: the session token, the role and its credentials.
use crate::process::{ask, json, proxied};
use s3lite_testkit::scripted_http::{Fake, Req, Resp};

const ROLES: &str = "/latest/meta-data/iam/security-credentials/";

/// What the service answers to the token call, the list of roles and the credentials of the role.
struct Service {
    token: Resp,
    roles: Resp,
    credentials: Resp,
}

impl Default for Service {
    fn default() -> Self {
        Service {
            token: Resp::ok().body(b"imds-token\n"),
            roles: Resp::ok().body(b"worker\nother\n"),
            credentials: json(r#"{"Code":"Success","AccessKeyId":"key","SecretAccessKey":"secret","Token":"session"}"#),
        }
    }
}

impl Service {
    fn reply(&self, request: &Req) -> Resp {
        if request.method == "PUT" {
            return self.token.clone();
        }
        if request.target.ends_with(ROLES) {
            return self.roles.clone();
        }
        self.credentials.clone()
    }

    async fn ask(self) -> (String, Vec<Req>) {
        let fake = Fake::start(move |request| self.reply(request)).await;
        let line = ask("", proxied(&fake)).await;
        (line, fake.requests())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_role_of_the_instance_gives_its_credentials() {
    let (line, requests) = Service::default().ask().await;
    assert_eq!(line, "GOT key secret session expired=false");
    let last = requests.last().expect("a request");
    assert!(last.target.ends_with("/security-credentials/worker"), "{}", last.target);
    assert_eq!(last.header("x-aws-ec2-metadata-token"), Some("imds-token"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_without_session_tokens_is_still_asked() {
    let service = Service {
        token: Resp::new(403),
        ..Default::default()
    };
    let (line, requests) = service.ask().await;
    assert_eq!(line, "GOT key secret session expired=false");
    assert_eq!(requests[1].header("x-aws-ec2-metadata-token"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_role_or_a_refusal_is_reported() {
    let no_role = Service {
        roles: Resp::ok(),
        ..Default::default()
    };
    assert_eq!(
        no_role.ask().await.0,
        "REFUSED No IAM roles attached to this EC2 service"
    );
    let no_list = Service {
        roles: Resp::new(404).body(b"nothing"),
        ..Default::default()
    };
    assert_eq!(no_list.ask().await.0, "REFUSED nothing");
    let no_credentials = Service {
        credentials: Resp::new(500).body(b"broken"),
        ..Default::default()
    };
    assert_eq!(no_credentials.ask().await.0, "REFUSED broken");
}
