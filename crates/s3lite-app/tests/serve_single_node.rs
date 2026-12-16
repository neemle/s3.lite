//! The whole server of one node in this process: it boots on a free port over four temporary drives, creates the bucket the
//! environment asks for, serves an object, tells the probe of the health check it is alive and stops on SIGTERM with status 0.
#[path = "common/server.rs"]
mod server;

#[path = "common/probe.rs"]
mod probe;

use probe::*;
use s3lite_api::s3_client as s3c;
use s3lite_api::s3_client::pkg::credentials;
use server::*;
use std::time::Duration;

/// The environment of the node: the root user, the bucket to create and the addresses it announces.
fn set_node_environment(home: &str) {
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe {
        std::env::set_var("HOME", home);
        std::env::set_var("S3LITE_ROOT_USER", ROOT_USER);
        std::env::set_var("S3LITE_ROOT_PASSWORD", ROOT_PASSWORD);
        std::env::set_var("S3LITE_DEFAULT_BUCKETS", "photos");
        std::env::set_var("S3LITE_DOMAIN", "s3.example.com");
        std::env::set_var("S3LITE_PUBLIC_IPS", "127.0.0.1");
        std::env::set_var("S3LITE_FS_OSYNC", "off");
        std::env::set_var("S3LITE_SERVER_URL", "http://127.0.0.1");
        // the temporary drives may be on the root device of the host, which the server refuses outside a CI run
        std::env::set_var("S3LITE_CI_CD", "on");
    }
}

/// Starts the server on a free port over four drives of `directory`; returns the address and the server thread.
fn start_node(directory: &TempDir) -> (String, std::thread::JoinHandle<std::io::Result<i32>>) {
    let address = format!("127.0.0.1:{}", free_port());
    let mut arguments = vec![
        "--certs-dir".to_string(),
        directory.join("certs"),
        "server".to_string(),
        "--address".to_string(),
        address.clone(),
    ];
    arguments.extend((1..=4).map(|drive| directory.join(&format!("drive{drive}"))));
    (address, start_server(arguments))
}

async fn exercise_node(address: &str) {
    let client = http_client();
    wait_until(
        "the server answers its liveness probe",
        Duration::from_secs(120),
        || async { status_of(&client, &format!("http://{address}/s3lite/health/live")).await == Some(200) },
    )
    .await;

    // the root user lists the buckets once the object layer and IAM are up; the bucket of the environment is there
    let s3 = s3c::new(
        address,
        s3c::Options {
            creds: credentials::new_static_v4(ROOT_USER, ROOT_PASSWORD, ""),
            region: "us-east-1".to_string(),
            transport: (),
            ..Default::default()
        },
    )
    .unwrap();
    wait_until(
        "the bucket of the environment exists",
        Duration::from_secs(180),
        || async {
            s3.list_buckets(&())
                .await
                .map(|buckets| buckets.iter().any(|bucket| bucket.name == "photos"))
                .unwrap_or(false)
        },
    )
    .await;

    let content = b"hello from the integration test".to_vec();
    let upload = s3c::ObjectUpload::new(
        "photos",
        "greeting.txt",
        std::io::Cursor::new(content.clone()),
        content.len() as i64,
    );
    s3.put_object(&(), upload, s3c::PutObjectOptions::default())
        .await
        .unwrap();
    let stat = s3
        .stat_object(&(), "photos", "greeting.txt", s3c::StatObjectOptions::default())
        .await
        .unwrap();
    assert_eq!(stat.size, content.len() as i64);

    // an unauthenticated request is refused and the server tells so in S3 terms
    assert_eq!(
        status_of(&client, &format!("http://{address}/photos/greeting.txt")).await,
        Some(403)
    );
}

#[test]
fn a_node_boots_serves_requests_and_stops_on_sigterm() {
    let directory = TempDir::new("single-node");
    set_node_environment(&directory.join("home"));
    let (address, server) = start_node(&directory);

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(exercise_node(&address));

    signal_this_process("TERM");
    assert_eq!(wait_for_exit(server, Duration::from_secs(120)), 0);
}
