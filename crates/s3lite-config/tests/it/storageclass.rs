//! `storageclass`: parity parsing and validation, the lookup, inline blocks, the log hook.
use crate::common::{clean, env_with, kvs};
use s3lite_config::internal::config::{self, storageclass as sc, KVS};
use s3lite_testkit::catch_panic;

fn with(pairs: &[(&str, &str)]) -> KVS {
    let mut k = sc::DefaultKVS.clone();
    for (key, v) in pairs {
        k.Set(key, v);
    }
    k
}

#[test]
fn parse_storage_class_accepts_ec_scheme() {
    assert_eq!(sc::parseStorageClass("EC:4").unwrap().Parity, 4);
    assert_eq!(sc::parseStorageClass("EC:0").unwrap().Parity, 0);
    let cases = [
        ("EC", "Too few sections"),
        ("EC:1:2", "Too many sections"),
        ("XX:2", "Unsupported scheme XX"),
        ("EC:x", "invalid digit"),
        ("EC:-1", "Unsupported parity value -1"),
        ("", "Too few sections"),
    ];
    for (input, want) in cases {
        let err = sc::parseStorageClass(input).unwrap_err().to_string();
        assert!(err.contains(want), "{input:?}: {err}");
    }
}

#[test]
fn storage_class_text_forms() {
    let mut s = sc::StorageClass::default();
    assert_eq!(s.String(), "");
    assert_eq!(s.MarshalText().unwrap(), b"");
    s.UnmarshalText(b"").unwrap();
    assert_eq!(s.Parity, 0, "empty text is a no-op");
    s.UnmarshalText(b"EC:3").unwrap();
    assert_eq!(s.Parity, 3);
    assert_eq!(s.String(), "EC:3");
    assert_eq!(s.MarshalText().unwrap(), b"EC:3");
    assert!(s.UnmarshalText(b"EC:bad").is_err());
    assert_eq!(serde_json::to_string(&s).unwrap(), "\"EC:3\"");
    assert_eq!(serde_json::from_str::<sc::StorageClass>("\"EC:5\"").unwrap().Parity, 5);
    assert!(serde_json::from_str::<sc::StorageClass>("\"nope\"").is_err());
    assert_eq!(serde_json::from_str::<sc::StorageClass>("\"\"").unwrap().Parity, 0);
}

#[test]
fn parity_validation() {
    sc::ValidateParity(2, 8).unwrap();
    sc::ValidateParity(0, 8).unwrap();
    assert!(sc::ValidateParity(5, 8).unwrap_err().to_string().contains("less than or equal to 4"));
    sc::validateParity(4, 2, 8).unwrap();
    sc::validateParity(0, 0, 8).unwrap();
    sc::validateParity(5, 0, 2).unwrap(); // sets of two or fewer drives are not bounded
    assert!(sc::validateParity(5, 1, 8).unwrap_err().to_string().contains("Standard storage class parity 5"));
    assert!(sc::validateParity(2, 5, 8).unwrap_err().to_string().contains("Reduced redundancy storage class parity 5"));
    assert!(sc::validateParity(1, 2, 8).unwrap_err().to_string().contains("should be greater than or equal to"));
}

#[test]
fn storage_class_names_and_default_parity() {
    assert!(sc::IsValid("STANDARD") && sc::IsValid("REDUCED_REDUNDANCY"));
    assert!(!sc::IsValid("standard") && !sc::IsValid(""));
    let expect = [(1, 0), (2, 1), (3, 1), (4, 2), (5, 2), (6, 3), (7, 3), (8, 4), (16, 4)];
    for (drives, parity) in expect {
        assert_eq!(sc::DefaultParityBlocks(drives), parity, "{drives} drives");
    }
    assert!(sc::Enabled(&sc::DefaultKVS), "the rrs default is EC:1");
    assert!(sc::Enabled(&kvs(&[("standard", "EC:2")])));
    assert!(!sc::Enabled(&kvs(&[("standard", ""), ("rrs", "")])));
}

#[test]
fn lookup_config_defaults_and_values() {
    let _e = clean();
    let c = sc::LookupConfig(&sc::DefaultKVS, 8).unwrap();
    assert_eq!(c.Standard.Parity, 4, "an unset standard class takes the default parity of the set");
    assert_eq!(c.RRS.Parity, 1);
    assert_eq!(c.Optimize, "availability");
    assert_eq!(c.InlineBlock(), 128 * 1024, "an unconfigured config reports the default");
    let c = sc::LookupConfig(&with(&[("standard", "EC:3"), ("rrs", "EC:2"), ("optimize", "capacity"), ("inline_block", "64KiB")]), 8).unwrap();
    assert_eq!((c.Standard.Parity, c.RRS.Parity), (3, 2));
    assert_eq!(c.Optimize, "capacity");
    let mut live = sc::Config::default();
    live.Update(c);
    assert_eq!(live.InlineBlock(), 64 * 1024);
}

#[test]
fn lookup_config_env_overrides() {
    let _e = env_with(&[("MINIO_STORAGE_CLASS_STANDARD", "EC:4"), ("MINIO_STORAGE_CLASS_RRS", "EC:1"), ("MINIO_STORAGE_CLASS_OPTIMIZE", "capacity"), ("MINIO_STORAGE_CLASS_INLINE_BLOCK", "32KiB")]);
    let c = sc::LookupConfig(&sc::DefaultKVS, 16).unwrap();
    assert_eq!((c.Standard.Parity, c.RRS.Parity, c.Optimize.as_str()), (4, 1, "capacity"));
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
        let err = sc::LookupConfig(&with(&pairs), drives).err().map(|e| e.to_string());
        let err = err.unwrap_or_else(|| panic!("{pairs:?} should fail"));
        assert!(err.contains(want), "{pairs:?}: {err}");
    }
}

#[test]
fn big_inline_blocks_are_logged_through_the_hook() {
    let log = crate::common::log_capture();
    let _e = clean();
    let before = log.lines.lock().len();
    sc::LookupConfig(&with(&[("inline_block", "256KiB")]), 8).unwrap();
    let got = log.lines.lock().clone();
    assert_eq!(got.len(), before + 1);
    let last = got.last().unwrap();
    assert!(last.0.contains("bigger than recommended max of 128KiB"), "{}", last.0);
    assert_eq!(last.1, "256KiB");
    assert!(!sc::SetLogOnceHook(|_, _| {}), "the first hook stays");
    sc::configLogOnceIf(anyhow::anyhow!("direct"), "id");
    assert_eq!(log.lines.lock().len(), before + 2);
    // sizes up to 128KiB are not worth a message
    sc::LookupConfig(&with(&[("inline_block", "128KiB")]), 8).unwrap();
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
        sc::LookupConfig(&with(&[("inline_block", "256KiB")]), 8).unwrap();
    }
}

#[test]
fn a_panic_inside_a_locked_section_leaves_the_accessors_usable() {
    let _e = clean();
    let c = sc::Config::default();
    let r = catch_panic(|| {
        let _g = sc::ConfigLock.write();
        panic!("boom while holding the config lock");
    });
    assert_eq!(r.unwrap_err(), "boom while holding the config lock");
    assert_eq!(c.GetParityForSC("STANDARD"), -1, "parking_lot locks are not poisoned");
}

#[test]
fn config_accessors_before_and_after_update() {
    let c = sc::Config::default();
    assert_eq!(c.GetParityForSC("REDUCED_REDUNDANCY"), -1);
    assert_eq!(c.GetParityForSC(""), -1);
    assert!(!c.CapacityOptimized());
    assert!(c.AvailabilityOptimized());
    assert!(c.ShouldInline(1024, false));
    assert!(!c.ShouldInline(-1, false));
    assert!(c.ShouldInline(128 * 1024 / 8, true));
    assert!(!c.ShouldInline(128 * 1024 / 8 + 1, true));
    assert!(!c.ShouldInline(128 * 1024 + 1, false));

    let mut live = sc::Config::default();
    let mut new = sc::LookupConfig(&with(&[("standard", "EC:2"), ("rrs", "EC:1"), ("optimize", "capacity"), ("inline_block", "1000")]), 8).unwrap();
    new.Optimize = "capacity".into();
    live.Update(new);
    assert_eq!(live.GetParityForSC(" STANDARD "), 2);
    assert_eq!(live.GetParityForSC("REDUCED_REDUNDANCY"), 1);
    assert_eq!(live.GetParityForSC("anything else"), 2, "unknown classes use standard");
    assert!(live.CapacityOptimized() && !live.AvailabilityOptimized());
    assert!(live.ShouldInline(1000, false) && !live.ShouldInline(1001, false));
    assert!(live.ShouldInline(125, true) && !live.ShouldInline(126, true));
    let mut blank = sc::Config::default();
    blank.Optimize = String::new();
    live.Update(blank);
    assert!(live.AvailabilityOptimized(), "an empty optimize setting means availability");
}

#[test]
fn config_json_keeps_unset_fields() {
    let mut c = sc::Config::default();
    c.UnmarshalJSON(br#"{"standard":"EC:2","optimize":"capacity"}"#).unwrap();
    assert_eq!((c.Standard.Parity, c.RRS.Parity, c.Optimize.as_str()), (2, 0, "capacity"));
    c.UnmarshalJSON(br#"{"rrs":"EC:1"}"#).unwrap();
    assert_eq!((c.Standard.Parity, c.RRS.Parity), (2, 1), "absent fields keep their value");
    assert!(c.UnmarshalJSON(br#"{"standard":"bad"}"#).is_err());
    let json = serde_json::to_value(&c).unwrap();
    assert_eq!(json["standard"], "EC:2");
    assert!(json.get("inline_block").is_none());
}

#[test]
fn legacy_migration_writes_the_sub_system() {
    let mut c = config::Config::default();
    sc::SetStorageClass(&mut c, &sc::Config::default());
    assert!(c.is_empty(), "nothing is written for an unset storage class");
    let cfg = sc::LookupConfig(&with(&[("standard", "EC:2"), ("rrs", "EC:1")]), 8).unwrap();
    sc::SetStorageClass(&mut c, &cfg);
    assert_eq!(c.kv("storage_class", "_").Get("standard"), "EC:2");
    assert_eq!(c.kv("storage_class", "_").Get("rrs"), "EC:1");
    assert!(sc::Help.Lookup("standard").1);
}

#[test]
fn legacy_migration_creates_a_missing_sub_system() {
    // used to panic on a config that had no storage_class entry yet
    let cfg = sc::LookupConfig(&with(&[("standard", "EC:2")]), 8).unwrap();
    let mut empty = config::Config::default();
    sc::SetStorageClass(&mut empty, &cfg);
    assert_eq!(empty.kv("storage_class", "_").Get("standard"), "EC:2");
}
