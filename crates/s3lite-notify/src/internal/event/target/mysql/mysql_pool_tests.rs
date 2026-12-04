use super::{MySQLArgs, MySQLTarget};
use s3lite_notify_adapters::mysql::connect;
use crate::internal::event::target::mysql::mysql_parse_dsn;
use crate::internal::logger;
use std::sync::{Arc, Mutex};

fn settings() -> MySQLArgs {
    MySQLArgs {
        enable: true,
        dsn: "archive@tcp(127.0.0.1:1)/events".into(),
        table: "object_journal".into(),
        format: "namespace".into(),
        ..Default::default()
    }
}

// The mysql driver opens the pool by connecting: a refused endpoint is reported by the driver, with the address it dialed.
#[test]
fn the_mysql_driver_reports_the_endpoint_the_pool_cannot_reach() {
    let options = mysql_parse_dsn(&settings().dsn).unwrap();

    let failure = connect(options).err().unwrap();

    assert!(failure.to_string().contains("127.0.0.1:1"), "the driver names the endpoint it dialed: {failure}");
    assert!(failure.to_string().to_lowercase().contains("refused"), "a refused endpoint stays refused: {failure}");
}

#[test]
fn mysql_logs_a_pool_whose_driver_refuses_to_open() {
    let logged = Arc::new(Mutex::new(Vec::new()));
    let recorder = Arc::clone(&logged);
    let logger: logger::LogOnce = Arc::new(move |_, error, id, _| {
        recorder.lock().unwrap().push((id.to_string(), error.unwrap().to_string()));
    });
    let endpoints = Arc::new(Mutex::new(Vec::new()));
    let dialed = Arc::clone(&endpoints);
    let mut target = MySQLTarget::new("archive", settings(), logger, None);
    target.dial = Arc::new(move |options| {
        dialed.lock().unwrap().push(format!("{}:{}", options.get_ip_or_hostname(), options.get_tcp_port()));
        Err(anyhow::anyhow!("the driver refuses"))
    });

    assert_eq!(target.init().unwrap_err().to_string(), "the driver refuses");
    assert_eq!(*endpoints.lock().unwrap(), ["127.0.0.1:1"]);
    assert_eq!(*logged.lock().unwrap(), [("archive:mysql".to_string(), "the driver refuses".to_string())]);
}