//! Console output (`Info`, `Error`, `Warning`, `Startup`, `Fatal`) in pretty, quiet and JSON mode.
use crate::common::env;
use anyhow::anyhow;
use s3lite_logger::internal::logger::{self as logger};
use std::sync::atomic::Ordering;

#[test]
fn pretty_mode_prefixes_the_level_and_formats_the_arguments() {
    let e = env();
    logger::Info("started %s on %d nodes", &[&"deploy", &4]);
    logger::Error("lost %s", &[&"drive"]);
    logger::Warning("slow %s", &[&"disk"]);
    logger::Startup("API: %s", &[&"http://x"]);
    assert_eq!(e.out.text(), "INFO: started deploy on 4 nodes\nERRO: lost drive\nWARN: slow disk\nAPI: http://x\n");
}

#[test]
fn a_message_without_arguments_is_printed_verbatim() {
    let e = env();
    logger::Info("100% done", &[]);
    assert_eq!(e.out.text(), "INFO: 100% done\n");
}

#[test]
fn quiet_mode_keeps_only_errors_and_warnings() {
    let e = env();
    logger::EnableQuiet();
    assert!(logger::IsQuiet() && !logger::IsJSON());
    logger::Info("hidden", &[]);
    logger::Startup("hidden", &[]);
    logger::Error("shown %s", &[&"err"]);
    logger::Warning("shown %s", &[&"warn"]);
    assert_eq!(e.out.text(), "ERRO: shown err\nWARN: shown warn\n");
}

#[test]
fn json_mode_prints_one_entry_per_line_with_the_level() {
    let e = env();
    logger::EnableJSON();
    assert!(logger::IsJSON() && logger::IsQuiet(), "JSON implies quiet");
    logger::Info("hello %s", &[&"json"]);
    logger::Error("bad", &[]);
    let text = e.out.text();
    let lines: Vec<serde_json::Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 2);
    assert_eq!((lines[0]["level"].as_str(), lines[0]["message"].as_str()), (Some(logger::InfoKind), Some("hello json")));
    assert_eq!(lines[1]["level"], logger::ErrorKind);
    assert_eq!(lines[1]["error"]["message"], "bad");
}

#[test]
fn json_mode_strips_ansi_escapes_from_the_message() {
    let e = env();
    logger::EnableJSON();
    logger::Info("\u{1b}[31mred\u{1b}[0m text", &[]);
    let v: serde_json::Value = serde_json::from_str(e.out.text().trim()).unwrap();
    assert_eq!(v["message"], "red text");
}

#[test]
fn disable_log_silences_the_console_functions() {
    let e = env();
    logger::DisableLog.store(true, Ordering::SeqCst);
    logger::Info("a", &[]);
    logger::Error("b", &[]);
    logger::Warning("c", &[]);
    logger::Startup("d", &[]);
    assert_eq!(e.out.text(), "");
}

#[test]
fn fatal_prints_the_banner_and_the_message_then_exits_with_status_1() {
    let e = env();
    logger::Fatal(anyhow!("no drives"), "cannot start %s", &[&"server"]);
    let text = e.out.text();
    assert!(text.contains("FATAL"), "{text}");
    assert!(text.contains("msg: cannot start server"), "{text}");
    assert!(text.contains("err:no drives"), "{text}");
    assert_eq!(*e.exits.lock(), vec![1]);
}

#[test]
fn fatal_if_does_nothing_without_an_error() {
    let e = env();
    logger::FatalIf(None::<&anyhow::Error>, "unused", &[]);
    assert_eq!(e.out.text(), "");
    assert!(e.exits.lock().is_empty());
    logger::FatalIf(anyhow!("boom"), "", &[&"a", &"b"]);
    assert_eq!(*e.exits.lock(), vec![1]);
    assert!(e.out.text().contains("msg: ab"), "an empty message prints the data instead: {}", e.out.text());
}

#[test]
fn fatal_in_json_mode_is_one_fatal_entry() {
    let e = env();
    logger::EnableJSON();
    logger::Fatal(anyhow!("x"), "stop", &[]);
    let first = e.out.text();
    let line = first.lines().next().unwrap();
    let v: serde_json::Value = serde_json::from_str(line).unwrap();
    assert_eq!(v["level"], logger::FatalKind);
    assert!(v["message"].as_str().unwrap().contains("stop"));
    assert_eq!(*e.exits.lock(), vec![1]);
}

#[test]
fn a_custom_error_renderer_replaces_the_default_one() {
    let e = env();
    logger::RegisterError(std::sync::Arc::new(|intro, err, _json| format!("custom[{intro}|{err}]")));
    logger::Fatal(anyhow!("why"), "what", &[]);
    assert!(e.out.text().contains("custom[what|why]"), "{}", e.out.text());
    logger::RegisterError(std::sync::Arc::new(|intro, err, _| format!("msg: {}\n err:{}", intro, err)));
}

#[test]
fn fmt_sprintf_supports_the_verbs_the_logger_uses() {
    assert_eq!(logger::fmt_Sprintf("%s-%d-%v", &[&"a", &7, &true]), "a-7-true");
    assert_eq!(logger::fmt_Sprintf("100%%", &[]), "100%");
    assert_eq!(logger::fmt_Sprintf("%d", &[]), "%!d(MISSING)");
    assert_eq!(logger::fmt_Sprint(&[&"a", &1]), "a1");
}
