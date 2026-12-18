//! The process that asks the provider for credentials and prints what it got.
use s3lite_s3client::credentials::{EKSIdentity, IAM, Provider};
use s3lite_testkit::scripted_http::{Fake, Resp};
use std::process::Command;

/// Set in the process that asks the provider; its value is the role of a web identity, empty without one.
const ASK: &str = "S3LITE_TEST_IAM_ASK";

#[test]
fn provider_process() {
    let Ok(role) = std::env::var(ASK) else {
        return;
    };
    let provider = if role.is_empty() {
        IAM::default()
    } else {
        IAM::web_identity(EKSIdentity {
            token_file: std::env::var("S3LITE_TEST_IAM_TOKEN_FILE").expect("a token file"),
            role_arn: role,
            role_session_name: String::new(),
        })
    };
    assert!(provider.is_expired());
    match provider.retrieve() {
        Ok(value) => {
            // only which of the expected values came back is printed, never the values themselves
            let parts = (
                value.access_key_id.as_str(),
                value.secret_access_key.as_str(),
                value.session_token.as_str(),
            );
            println!("GOT {} expired={}", answered(parts), provider.is_expired())
        }
        Err(error) => println!("REFUSED {error:#}"),
    }
}

/// The name of the credentials the scripted endpoint hands out.
fn answered(parts: (&str, &str, &str)) -> &'static str {
    match parts {
        ("key", "secret", "session") => "with-session",
        ("key", "secret", "other") => "with-other-session",
        ("key", "secret", "") => "without-session",
        _ => "unexpected",
    }
}

const NOWHERE: &str = "http://127.0.0.1:1";

/// The line the process printed for the environment.
pub async fn ask(role: &str, environment: Vec<(&'static str, String)>) -> String {
    let mut command = Command::new(std::env::current_exe().expect("this test binary"));
    command
        .args(["--exact", "process::provider_process", "--nocapture"])
        .env_clear()
        .envs(std::env::vars().filter(|(name, _)| name.starts_with("LLVM_") || name == "PATH"))
        .env(ASK, role)
        // whatever is not a fake on this host goes to a proxy that nobody runs, never to the real service
        .envs([("HTTP_PROXY", NOWHERE), ("HTTPS_PROXY", NOWHERE)])
        .env("NO_PROXY", "127.0.0.1,localhost")
        .envs(environment);
    let output = tokio::task::spawn_blocking(move || command.output())
        .await
        .expect("joined")
        .expect("a process");
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let line = text.lines().find_map(|line| {
        line.find("GOT ")
            .or_else(|| line.find("REFUSED "))
            .map(|at| &line[at..])
    });
    line.unwrap_or_else(|| panic!("no answer: {text}")).to_string()
}

pub fn json(body: &str) -> Resp {
    Resp::ok()
        .header("Content-Type", "application/json")
        .body(body.as_bytes())
}

/// The environment in which every plain HTTP request goes to the fake.
pub fn proxied(fake: &Fake) -> Vec<(&'static str, String)> {
    vec![("HTTP_PROXY", format!("http://{}", fake.host()))]
}
