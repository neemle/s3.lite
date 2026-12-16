//! A single-drive server over TLS in this process: HTTPS on the S3 address, the management APIs on an address of their own,
//! the log in rotating JSON files, a hangup that reloads the certificates (and does not stop the server) and an interrupt that
//! stops it with status 0.
#[path = "common/server.rs"]
mod server;

#[path = "common/probe.rs"]
mod probe;

use probe::*;
use server::*;
use std::time::Duration;

const PUBLIC_CERTIFICATE: &str = include_str!("fixtures/public.crt");
const PRIVATE_KEY: &str = include_str!("fixtures/private.key");

/// The certificate pair the TLS listener reads from the certs directory.
fn write_certificates(certs: &str) {
    std::fs::create_dir_all(certs).unwrap();
    std::fs::write(format!("{certs}/public.crt"), PUBLIC_CERTIFICATE).unwrap();
    std::fs::write(format!("{certs}/private.key"), PRIVATE_KEY).unwrap();
}

/// The command line of the server: TLS on `address`, the management APIs on `admin_address`, JSON logs in `logs`.
fn tls_arguments(directory: &TempDir, address: &str, admin_address: &str) -> Vec<String> {
    let (certs, logs, drive) = (directory.join("certs"), directory.join("logs"), directory.join("drive"));
    [
        "--certs-dir",
        &certs,
        "--json",
        "--anonymous",
        "server",
        "--address",
        address,
        "--admin-address",
        admin_address,
        "--log-dir",
        &logs,
        "--log-prefix",
        "server",
        "--log-size",
        "1048576",
        "--idle-timeout",
        "30s",
        "--read-header-timeout",
        "10s",
        "--dns-cache-ttl",
        "1h",
        &drive,
    ]
    .iter()
    .map(|argument| (*argument).to_string())
    .collect()
}

async fn exercise_tls(address: &str, admin_address: &str) {
    let client = http_client();
    wait_until(
        "the server answers its liveness probe over TLS",
        Duration::from_secs(120),
        || async { status_of(&client, &format!("https://{address}/s3lite/health/live")).await == Some(200) },
    )
    .await;

    // a plain HTTP request to the TLS listener is answered with "bad request", not served
    assert_eq!(
        status_of(&client, &format!("http://{address}/s3lite/health/live")).await,
        Some(400)
    );

    check_management_listener(&client, admin_address).await;
    survive_a_hangup(&client, address).await;
}

async fn check_management_listener(client: &reqwest::Client, admin_address: &str) {
    // the management APIs listen on their own address and answer in their own terms: the S3 front is not there
    wait_until("the management listener answers", Duration::from_secs(60), || async {
        status_of(client, &format!("https://{admin_address}/api/v1/info"))
            .await
            .is_some()
    })
    .await;
    assert_eq!(
        status_of(client, &format!("https://{admin_address}/api/v1/info")).await,
        Some(403)
    );
}

async fn survive_a_hangup(client: &reqwest::Client, address: &str) {
    // a hangup reloads the certificates and the server goes on
    signal_this_process("HUP");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        status_of(client, &format!("https://{address}/s3lite/health/live")).await,
        Some(200)
    );

    assert_eq!(
        status_of(client, &format!("https://{address}/s3lite/health/ready")).await,
        Some(200)
    );
}

#[test]
fn a_single_drive_serves_https_with_its_management_apis_on_their_own_address_and_stops_on_sigint() {
    let directory = TempDir::new("tls-single-drive");
    write_certificates(&directory.join("certs"));
    let logs = directory.join("logs");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe {
        std::env::set_var("HOME", directory.join("home"));
        std::env::set_var("S3LITE_ROOT_USER", ROOT_USER);
        std::env::set_var("S3LITE_ROOT_PASSWORD", ROOT_PASSWORD);
    }
    let (port, admin_port) = (free_port(), free_port());
    let address = format!("127.0.0.1:{port}");
    let admin_address = format!("127.0.0.1:{admin_port}");
    let server = start_server(tls_arguments(&directory, &address, &admin_address));

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(exercise_tls(&address, &admin_address));

    signal_this_process("INT");
    assert_eq!(wait_for_exit(server, Duration::from_secs(120)), 0);

    let names: Vec<String> = std::fs::read_dir(&logs)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert!(
        names
            .iter()
            .any(|name| name.starts_with("server-") && name.ends_with(".log")),
        "{names:?}"
    );
}
