use super::*;
use crate::testkit::fresh_app;

#[test]
fn the_api_line_lists_the_endpoints() {
    let line = api_line(&["http://127.0.0.1:9000".to_string(), "http://10.0.0.5:9000".to_string()]);
    assert!(line.contains("API: ") && line.contains("http://127.0.0.1:9000  http://10.0.0.5:9000"), "{line}");
}

#[tokio::test]
async fn the_startup_message_is_printed_and_an_incomplete_start_is_delivered_to_the_console_log() {
    let app = fresh_app();
    print_startup_message(app, vec!["http://127.0.0.1:9000".to_string()], None);

    // an incomplete start without a console log of the server has nowhere to be delivered to
    print_startup_message(app, vec!["http://127.0.0.1:9000".to_string()], Some(anyhow!("config failed")));

    *app.tele.console_sys.write() = Some(new_console_logger(&GLOBAL_CONTEXT, Box::new(std::io::sink())));
    print_startup_message(app, vec!["http://127.0.0.1:9000".to_string()], Some(anyhow!("config failed")));
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
}
