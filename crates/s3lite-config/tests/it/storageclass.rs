//! `storageclass`: parity parsing and validation, the lookup, inline blocks, the log hook.
use crate::common::{clean, env_with, kvs};
use s3lite_config::internal::config::{self, storageclass as sc, KVS};

fn with(pairs: &[(&str, &str)]) -> KVS {
    let mut k = sc::DEFAULT_KVS.clone();
    for (key, value) in pairs {
        k.set(key, value);
    }
    k
}

#[test]
fn parse_storage_class_accepts_ec_scheme() {
    assert_eq!(sc::parse_storage_class("EC:4").unwrap().parity, 4);
    assert_eq!(sc::parse_storage_class("EC:0").unwrap().parity, 0);
    let cases = [
        ("EC", "Too few sections"),
        ("EC:1:2", "Too many sections"),
        ("XX:2", "Unsupported scheme XX"),
        ("EC:x", "invalid digit"),
        ("EC:-1", "Unsupported parity value -1"),
        ("", "Too few sections"),
    ];
    for (input, want) in cases {
        let error = sc::parse_storage_class(input).unwrap_err().to_string();
        assert!(error.contains(want), "{input:?}: {error}");
    }
}

#[test]
fn storage_class_text_forms() {
    let mut storage_class = sc::StorageClass::default();
    assert_eq!(storage_class.string(), "");
    assert_eq!(storage_class.marshal_text().unwrap(), b"");
    storage_class.unmarshal_text(b"").unwrap();
    assert_eq!(storage_class.parity, 0, "empty text is a no-op");
    storage_class.unmarshal_text(b"EC:3").unwrap();
    assert_eq!(storage_class.parity, 3);
    assert_eq!(storage_class.string(), "EC:3");
    assert_eq!(storage_class.marshal_text().unwrap(), b"EC:3");
    assert!(storage_class.unmarshal_text(b"EC:bad").is_err());
    assert_eq!(serde_json::to_string(&storage_class).unwrap(), "\"EC:3\"");
    assert_eq!(serde_json::from_str::<sc::StorageClass>("\"EC:5\"").unwrap().parity, 5);
    assert!(serde_json::from_str::<sc::StorageClass>("\"nope\"").is_err());
    assert_eq!(serde_json::from_str::<sc::StorageClass>("\"\"").unwrap().parity, 0);
}

#[test]
fn parity_validation() {
    sc::validate_parity(2, 8).unwrap();
    sc::validate_parity(0, 8).unwrap();
    assert!(sc::validate_parity(5, 8).unwrap_err().to_string().contains("less than or equal to 4"));
    sc::validate_both_parities(4, 2, 8).unwrap();
    sc::validate_both_parities(0, 0, 8).unwrap();
    sc::validate_both_parities(5, 0, 2).unwrap(); // sets of two or fewer drives are not bounded
    assert!(sc::validate_both_parities(5, 1, 8).unwrap_err().to_string().contains("Standard storage class parity 5"));
    assert!(sc::validate_both_parities(2, 5, 8).unwrap_err().to_string().contains("Reduced redundancy storage class parity 5"));
    assert!(sc::validate_both_parities(1, 2, 8).unwrap_err().to_string().contains("should be greater than or equal to"));
}

#[test]
fn storage_class_names_and_default_parity() {
    assert!(sc::is_valid("STANDARD") && sc::is_valid("REDUCED_REDUNDANCY"));
    assert!(!sc::is_valid("standard") && !sc::is_valid(""));
    let expect = [(1, 0), (2, 1), (3, 1), (4, 2), (5, 2), (6, 3), (7, 3), (8, 4), (16, 4)];
    for (drives, parity) in expect {
        assert_eq!(sc::default_parity_blocks(drives), parity, "{drives} drives");
    }
    assert!(sc::enabled(&sc::DEFAULT_KVS), "the rrs default is EC:1");
    assert!(sc::enabled(&kvs(&[("standard", "EC:2")])));
    assert!(!sc::enabled(&kvs(&[("standard", ""), ("rrs", "")])));
}

#[test]
fn lookup_config_defaults_and_values() {
    let _e = clean();
    let config = sc::lookup_config(&sc::DEFAULT_KVS, 8).unwrap();
    assert_eq!(config.standard.parity, 4, "an unset standard class takes the default parity of the set");
    assert_eq!(config.rrs.parity, 1);
    assert_eq!(config.optimize, "availability");
    assert_eq!(config.inline_block(), 128 * 1024, "an unconfigured config reports the default");
    let config = sc::lookup_config(&with(&[("standard", "EC:3"), ("rrs", "EC:2"), ("optimize", "capacity"), ("inline_block", "64KiB")]), 8).unwrap();
    assert_eq!((config.standard.parity, config.rrs.parity), (3, 2));
    assert_eq!(config.optimize, "capacity");
    let mut live = sc::Config::default();
    live.update(config);
    assert_eq!(live.inline_block(), 64 * 1024);
}

#[test]
fn lookup_config_env_overrides() {
    let _e = env_with(&[("S3LITE_STORAGE_CLASS_STANDARD", "EC:4"), ("S3LITE_STORAGE_CLASS_RRS", "EC:1"), ("S3LITE_STORAGE_CLASS_OPTIMIZE", "capacity"), ("S3LITE_STORAGE_CLASS_INLINE_BLOCK", "32KiB")]);
    let config = sc::lookup_config(&sc::DEFAULT_KVS, 16).unwrap();
    assert_eq!((config.standard.parity, config.rrs.parity, config.optimize.as_str()), (4, 1, "capacity"));
}

#[test]
fn lookup_config_rejects_bad_values() {
    let _e = clean();
    let cases = [
        (vec![("standard", "EC:9")], 8, "Standard storage class parity 9"),
        (vec![("standard", "bogus")], 8, "Too few sections"),
        (vec![("rrs", "bogus")], 8, "Too few sections"),
        (vec![("standard", "EC:2"), ("rrs", "EC:3")], 8, "Standard storage class parity drives"),
        (vec![("inline_block", "lots")], 8, ""),
        (vec![("nokey", "1")], 8, "invalid keys"),
    ];
    for (pairs, drives, want) in cases {
        let error = sc::lookup_config(&with(&pairs), drives).err().map(|test_error| test_error.to_string());
        let error = error.unwrap_or_else(|| panic!("{pairs:?} should fail"));
        assert!(error.contains(want), "{pairs:?}: {error}");
    }
}

#[test]
fn big_inline_blocks_are_logged_through_the_hook() {
    let log = crate::common::log_capture();
    let _e = clean();
    let before = log.lines.lock().len();
    sc::lookup_config(&with(&[("inline_block", "256KiB")]), 8).unwrap();
    let got = log.lines.lock().clone();
    assert_eq!(got.len(), before + 1);
    let last = got.last().unwrap();
    assert!(last.0.contains("bigger than recommended max of 128KiB"), "{}", last.0);
    assert_eq!(last.1, "256KiB");
    assert!(!sc::set_log_once_hook(|_, _| {}), "the first hook stays");
    sc::config_log_once_if(anyhow::anyhow!("direct"), "id");
    assert_eq!(log.lines.lock().len(), before + 2);
    // sizes up to 128KiB are not worth a message
    sc::lookup_config(&with(&[("inline_block", "128KiB")]), 8).unwrap();
    assert_eq!(log.lines.lock().len(), before + 2);
}

#[test]
fn without_a_hook_the_message_goes_to_stderr() {
    let out = crate::common::run_child("storageclass::child_entry", "nohook");
    assert_eq!(out.code, Some(0), "{}", out.stderr);
    assert!(out.stderr.contains("config: 256KiB: inline block value bigger than recommended max"), "{}", out.stderr);
}

/// Entry point of the child process (ignored in normal runs): no hook is installed in it.
#[test]
#[ignore]
fn child_entry() {
    if crate::common::child_case().as_deref() == Some("nohook") {
        let _e = clean();
        sc::lookup_config(&with(&[("inline_block", "256KiB")]), 8).unwrap();
    }
}

#[test]
fn config_accessors_before_and_after_update() {
    let config = sc::Config::default();
    assert_eq!(config.get_parity_for_sc("REDUCED_REDUNDANCY"), -1);
    assert_eq!(config.get_parity_for_sc(""), -1);
    assert!(!config.capacity_optimized());
    assert!(config.availability_optimized());
    assert!(config.should_inline(1024, false));
    assert!(!config.should_inline(-1, false));
    assert!(config.should_inline(128 * 1024 / 8, true));
    assert!(!config.should_inline(128 * 1024 / 8 + 1, true));
    assert!(!config.should_inline(128 * 1024 + 1, false));

    let mut live = sc::Config::default();
    let mut new = sc::lookup_config(&with(&[("standard", "EC:2"), ("rrs", "EC:1"), ("optimize", "capacity"), ("inline_block", "1000")]), 8).unwrap();
    new.optimize = "capacity".into();
    live.update(new);
    assert_eq!(live.get_parity_for_sc(" STANDARD "), 2);
    assert_eq!(live.get_parity_for_sc("REDUCED_REDUNDANCY"), 1);
    assert_eq!(live.get_parity_for_sc("anything else"), 2, "unknown classes use standard");
    assert!(live.capacity_optimized() && !live.availability_optimized());
    assert!(live.should_inline(1000, false) && !live.should_inline(1001, false));
    assert!(live.should_inline(125, true) && !live.should_inline(126, true));
    let mut blank = sc::Config::default();
    blank.optimize = String::new();
    live.update(blank);
    assert!(live.availability_optimized(), "an empty optimize setting means availability");
}

#[test]
fn config_json_keeps_unset_fields() {
    let mut config = sc::Config::default();
    config.unmarshal_json(br#"{"standard":"EC:2","optimize":"capacity"}"#).unwrap();
    assert_eq!((config.standard.parity, config.rrs.parity, config.optimize.as_str()), (2, 0, "capacity"));
    config.unmarshal_json(br#"{"rrs":"EC:1"}"#).unwrap();
    assert_eq!((config.standard.parity, config.rrs.parity), (2, 1), "absent fields keep their value");
    assert!(config.unmarshal_json(br#"{"standard":"bad"}"#).is_err());
    let json = serde_json::to_value(&config).unwrap();
    assert_eq!(json["standard"], "EC:2");
    assert!(json.get("inline_block").is_none());
}

#[test]
fn legacy_migration_writes_the_sub_system() {
    let mut test_config = config::Config::default();
    sc::set_storage_class(&mut test_config, &sc::Config::default());
    assert!(test_config.is_empty(), "nothing is written for an unset storage class");
    let cfg = sc::lookup_config(&with(&[("standard", "EC:2"), ("rrs", "EC:1")]), 8).unwrap();
    sc::set_storage_class(&mut test_config, &cfg);
    assert_eq!(test_config.kv("storage_class", "_").get_value("standard"), "EC:2");
    assert_eq!(test_config.kv("storage_class", "_").get_value("rrs"), "EC:1");
    assert!(sc::HELP.lookup("standard").1);
}

#[test]
fn legacy_migration_creates_a_missing_sub_system() {
    // used to panic on a config that had no storage_class entry yet
    let cfg = sc::lookup_config(&with(&[("standard", "EC:2")]), 8).unwrap();
    let mut empty = config::Config::default();
    sc::set_storage_class(&mut empty, &cfg);
    assert_eq!(empty.kv("storage_class", "_").get_value("standard"), "EC:2");
}
