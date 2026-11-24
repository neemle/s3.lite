//! Console output (`Info`, `Error`, `Warning`, `Startup`, `Fatal`) in pretty, quiet and JSON mode.
use crate::it_tests::common::env;
use anyhow::anyhow;
use crate::internal::logger::{self as logger};
use std::sync::atomic::Ordering;

#[test]
fn pretty_mode_prefixes_the_level_and_formats_the_arguments() {
    let test_env = env();
    logger::info("started %s on %d nodes", &[&"deploy", &4]);
    logger::error("lost %s", &[&"drive"]);
    logger::warning("slow %s", &[&"disk"]);
    logger::startup("API: %s", &[&"http://x"]);
    assert_eq!(test_env.out.text(), "INFO: started deploy on 4 nodes\nERRO: lost drive\nWARN: slow disk\nAPI: http://x\n");
}

#[test]
fn a_message_without_arguments_is_printed_verbatim() {
    let test_env = env();
    logger::info("100% done", &[]);
    assert_eq!(test_env.out.text(), "INFO: 100% done\n");
}

#[test]
fn quiet_mode_keeps_only_errors_and_warnings() {
    let test_env = env();
    logger::enable_quiet();
    assert!(!logger::is_json());
    logger::info("hidden", &[]);
    logger::startup("hidden", &[]);
    logger::error("shown %s", &[&"err"]);
    logger::warning("shown %s", &[&"warn"]);
    assert_eq!(test_env.out.text(), "ERRO: shown err\nWARN: shown warn\n");
}

#[test]
fn json_mode_prints_one_entry_per_line_with_the_level() {
    let test_env = env();
    logger::enable_json();
    assert!(logger::is_json());
    logger::info("hello %s", &[&"json"]);
    logger::error("bad", &[]);
    let text = test_env.out.text();
    let lines: Vec<serde_json::Value> = text.lines().map(|item| serde_json::from_str(item).unwrap()).collect();
    assert_eq!(lines.len(), 2);
    assert_eq!((lines[0]["level"].as_str(), lines[0]["message"].as_str()), (Some(logger::INFO_KIND), Some("hello json")));
    assert_eq!(lines[1]["level"], logger::ERROR_KIND);
    assert_eq!(lines[1]["error"]["message"], "bad");
}

#[test]
fn json_mode_strips_ansi_escapes_from_the_message() {
    let test_env = env();
    logger::enable_json();
    logger::info("\u{1b}[31mred\u{1b}[0m text", &[]);
    let parsed: serde_json::Value = serde_json::from_str(test_env.out.text().trim()).unwrap();
    assert_eq!(parsed["message"], "red text");
}

#[test]
fn disable_log_silences_the_console_functions() {
    let test_env = env();
    logger::DISABLE_LOG.store(true, Ordering::SeqCst);
    logger::info("a", &[]);
    logger::error("b", &[]);
    logger::warning("c", &[]);
    logger::startup("d", &[]);
    assert_eq!(test_env.out.text(), "");
}

#[test]
fn fatal_prints_the_banner_and_the_message_then_exits_with_status_1() {
    let test_env = env();
    logger::log_fatal(anyhow!("no drives"), "cannot start %s", &[&"server"]);
    let text = test_env.out.text();
    assert!(text.contains("FATAL"), "{text}");
    assert!(text.contains("msg: cannot start server"), "{text}");
    assert!(text.contains("err:no drives"), "{text}");
    assert_eq!(*test_env.exits.lock(), vec![1]);
}

#[test]
fn fatal_if_does_nothing_without_an_error() {
    let test_env = env();
    logger::fatal_if(None::<&anyhow::Error>, "unused", &[]);
    assert_eq!(test_env.out.text(), "");
    assert!(test_env.exits.lock().is_empty());
    logger::fatal_if(anyhow!("boom"), "", &[&"a", &"b"]);
    assert_eq!(*test_env.exits.lock(), vec![1]);
    assert!(test_env.out.text().contains("msg: ab"), "an empty message prints the data instead: {}", test_env.out.text());
}

#[test]
fn fatal_in_json_mode_is_one_fatal_entry() {
    let test_env = env();
    logger::enable_json();
    logger::log_fatal(anyhow!("x"), "stop", &[]);
    let first = test_env.out.text();
    let line = first.lines().next().unwrap();
    let parsed: serde_json::Value = serde_json::from_str(line).unwrap();
    assert_eq!(parsed["level"], logger::FATAL_KIND);
    assert!(parsed["message"].as_str().unwrap().contains("stop"));
    assert_eq!(*test_env.exits.lock(), vec![1]);
}

#[test]
fn a_custom_error_renderer_replaces_the_default_one() {
    let test_env = env();
    logger::register_error(std::sync::Arc::new(|intro, error, _json| format!("custom[{intro}|{error}]")));
    logger::log_fatal(anyhow!("why"), "what", &[]);
    assert!(test_env.out.text().contains("custom[what|why]"), "{}", test_env.out.text());
    logger::register_error(std::sync::Arc::new(logger::default_error_format));
}

#[test]
fn fmt_sprintf_supports_the_verbs_the_logger_uses() {
    assert_eq!(logger::fmt_sprintf("%s-%d-%v", &[&"a", &7, &true]), "a-7-true");
    assert_eq!(logger::fmt_sprintf("100%%", &[]), "100%");
    assert_eq!(logger::fmt_sprintf("%d", &[]), "%!d(MISSING)");
    assert_eq!(logger::fmt_sprint(&[&"a", &1]), "a1");
}

#[test]
fn an_empty_message_prints_the_prefix_only_whatever_the_arguments() {
    let test_env = env();
    logger::error("", &[&"a", &"b"]);
    logger::info("", &[&1, &2]);
    assert_eq!(test_env.out.text(), "ERRO: \nINFO: \n");
}

#[test]
fn json_mode_names_the_source_of_errors_and_warnings_but_not_of_info_and_startup() {
    let test_env = env();
    logger::enable_json();
    logger::warning("careful %d", &[&1]);
    logger::error("", &[&"joined", &"args"]);
    logger::startup("up", &[]);
    logger::info("fine", &[]);
    let text = test_env.out.text();
    let lines: Vec<serde_json::Value> = text.lines().map(|item| serde_json::from_str(item).unwrap()).collect();
    assert_eq!(lines.len(), 4);
    assert_eq!((lines[0]["level"].as_str(), lines[0]["message"].as_str()), (Some(logger::WARNING_KIND), Some("careful 1")));
    assert_eq!(lines[0]["error"]["message"], "careful 1");
    assert_eq!(lines[0]["error"]["source"].as_array().unwrap().len(), 1);
    assert_eq!(lines[1]["message"], "joinedargs");
    assert_eq!(lines[2]["level"], logger::INFO_KIND);
    assert!(lines[2].get("error").is_none());
    assert!(lines[3].get("error").is_none());
}

#[test]
fn an_escape_sequence_without_an_end_stays_in_the_json_message() {
    let test_env = env();
    logger::enable_json();
    logger::info("keep \u{1b}[31 open", &[]);
    logger::info("\u{1b}[1mbold\u{1b}[0m and \u{1b}[32mgreen\u{1b}[0m", &[]);
    let text = test_env.out.text();
    let lines: Vec<serde_json::Value> = text.lines().map(|item| serde_json::from_str(item).unwrap()).collect();
    assert_eq!(lines[0]["message"], "keep \u{1b}[31 open");
    assert_eq!(lines[1]["message"], "bold and green");
}

#[test]
fn fatal_messages_are_shown_in_quiet_mode_and_every_line_gets_the_banner() {
    let test_env = env();
    logger::enable_quiet();
    logger::log_fatal(anyhow!("first\nsecond"), "stop", &[]);
    let text = test_env.out.text();
    assert!(text.contains("FATAL"), "{text}");
    assert!(text.contains("err:first"), "{text}");
    assert!(text.contains("second"), "{text}");
    assert_eq!(*test_env.exits.lock(), vec![1]);
    logger::log_fatal(None::<&anyhow::Error>, "", &[]);
    assert!(test_env.out.text().contains("msg: a fatal error"), "{}", test_env.out.text());
}

#[test]
fn fmt_sprintf_handles_flags_quoting_and_a_dangling_percent() {
    assert_eq!(logger::fmt_sprintf("[%5d]", &[&42]), "[42]", "width and flags are accepted and ignored");
    assert_eq!(logger::fmt_sprintf("%q", &[&"quoted"]), "\"quoted\"");
    assert_eq!(logger::fmt_sprintf("50%", &[]), "50%!(NOVERB)");
    assert_eq!(logger::fmt_sprintf("%s %s", &[&"only"]), "only %!s(MISSING)");
}

#[test]
fn errors_are_matched_by_the_text_of_any_cause() {
    let error = anyhow!("disk gone").context("while healing");
    assert!(logger::error_matches(&error, &anyhow!("disk gone")));
    assert!(logger::error_matches(&error, &anyhow!("while healing")));
    assert!(!logger::error_matches(&error, &anyhow!("other")));
    assert!(logger::errors_is_msg(&error, "disk gone") && !logger::errors_is_msg(&error, "other"));
}
