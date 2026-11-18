//! Console output (`Info`, `Error`, `Warning`, `Startup`, `Fatal`) in pretty, quiet and JSON mode.
use crate::common::env;
use anyhow::anyhow;
use s3lite_logger::internal::logger::{self as logger};
use std::sync::atomic::Ordering;

#[test]
fn pretty_mode_prefixes_the_level_and_formats_the_arguments() {
    let e = env();
    logger::info("started %s on %d nodes", &[&"deploy", &4]);
    logger::error("lost %s", &[&"drive"]);
    logger::warning("slow %s", &[&"disk"]);
    logger::startup("API: %s", &[&"http://x"]);
    assert_eq!(e.out.text(), "INFO: started deploy on 4 nodes\nERRO: lost drive\nWARN: slow disk\nAPI: http://x\n");
}

#[test]
fn a_message_without_arguments_is_printed_verbatim() {
    let e = env();
    logger::info("100% done", &[]);
    assert_eq!(e.out.text(), "INFO: 100% done\n");
}

#[test]
fn quiet_mode_keeps_only_errors_and_warnings() {
    let e = env();
    logger::enable_quiet();
    assert!(logger::is_quiet() && !logger::is_json());
    logger::info("hidden", &[]);
    logger::startup("hidden", &[]);
    logger::error("shown %s", &[&"err"]);
    logger::warning("shown %s", &[&"warn"]);
    assert_eq!(e.out.text(), "ERRO: shown err\nWARN: shown warn\n");
}

#[test]
fn json_mode_prints_one_entry_per_line_with_the_level() {
    let e = env();
    logger::enable_json();
    assert!(logger::is_json() && logger::is_quiet(), "JSON implies quiet");
    logger::info("hello %s", &[&"json"]);
    logger::error("bad", &[]);
    let text = e.out.text();
    let lines: Vec<serde_json::Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 2);
    assert_eq!((lines[0]["level"].as_str(), lines[0]["message"].as_str()), (Some(logger::INFO_KIND), Some("hello json")));
    assert_eq!(lines[1]["level"], logger::ERROR_KIND);
    assert_eq!(lines[1]["error"]["message"], "bad");
}

#[test]
fn json_mode_strips_ansi_escapes_from_the_message() {
    let e = env();
    logger::enable_json();
    logger::info("\u{1b}[31mred\u{1b}[0m text", &[]);
    let v: serde_json::Value = serde_json::from_str(e.out.text().trim()).unwrap();
    assert_eq!(v["message"], "red text");
}

#[test]
fn disable_log_silences_the_console_functions() {
    let e = env();
    logger::DISABLE_LOG.store(true, Ordering::SeqCst);
    logger::info("a", &[]);
    logger::error("b", &[]);
    logger::warning("c", &[]);
    logger::startup("d", &[]);
    assert_eq!(e.out.text(), "");
}

#[test]
fn fatal_prints_the_banner_and_the_message_then_exits_with_status_1() {
    let e = env();
    logger::log_fatal(anyhow!("no drives"), "cannot start %s", &[&"server"]);
    let text = e.out.text();
    assert!(text.contains("FATAL"), "{text}");
    assert!(text.contains("msg: cannot start server"), "{text}");
    assert!(text.contains("err:no drives"), "{text}");
    assert_eq!(*e.exits.lock(), vec![1]);
}

#[test]
fn fatal_if_does_nothing_without_an_error() {
    let e = env();
    logger::fatal_if(None::<&anyhow::Error>, "unused", &[]);
    assert_eq!(e.out.text(), "");
    assert!(e.exits.lock().is_empty());
    logger::fatal_if(anyhow!("boom"), "", &[&"a", &"b"]);
    assert_eq!(*e.exits.lock(), vec![1]);
    assert!(e.out.text().contains("msg: ab"), "an empty message prints the data instead: {}", e.out.text());
}

#[test]
fn fatal_in_json_mode_is_one_fatal_entry() {
    let e = env();
    logger::enable_json();
    logger::log_fatal(anyhow!("x"), "stop", &[]);
    let first = e.out.text();
    let line = first.lines().next().unwrap();
    let v: serde_json::Value = serde_json::from_str(line).unwrap();
    assert_eq!(v["level"], logger::FATAL_KIND);
    assert!(v["message"].as_str().unwrap().contains("stop"));
    assert_eq!(*e.exits.lock(), vec![1]);
}

#[test]
fn a_custom_error_renderer_replaces_the_default_one() {
    let e = env();
    logger::register_error(std::sync::Arc::new(|intro, error, _json| format!("custom[{intro}|{error}]")));
    logger::log_fatal(anyhow!("why"), "what", &[]);
    assert!(e.out.text().contains("custom[what|why]"), "{}", e.out.text());
    logger::register_error(std::sync::Arc::new(|intro, error, _| format!("msg: {intro}\n err:{error}")));
}

#[test]
fn fmt_sprintf_supports_the_verbs_the_logger_uses() {
    assert_eq!(logger::fmt_sprintf("%s-%d-%v", &[&"a", &7, &true]), "a-7-true");
    assert_eq!(logger::fmt_sprintf("100%%", &[]), "100%");
    assert_eq!(logger::fmt_sprintf("%d", &[]), "%!d(MISSING)");
    assert_eq!(logger::fmt_sprint(&[&"a", &1]), "a1");
}
