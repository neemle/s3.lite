//! The string valued enums of the wire contract (Go `type X string`): constructors, conversions, comparisons, serde.
use s3lite_admin_types::*;
use std::borrow::Cow;

fn text<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap()
}

/// One owned-string newtype: every conversion and comparison the contract offers.
macro_rules! owned_newtype {
    ($t:ty, $known:expr_2021) => {{
        let k: $t = <$t>::from_static($known);
        assert_eq!(k.as_str(), $known);
        assert_eq!(k.String(), $known);
        assert_eq!(k.to_string(), $known);
        assert!(!k.is_empty() && <$t>::default().is_empty());
        assert_eq!(<$t>::from($known), k);
        assert_eq!(<$t>::from(&String::from($known)), k);
        assert_eq!(<$t>::from(String::from($known)), k);
        assert_eq!(<$t>::from(Cow::Borrowed($known)), k);
        assert_eq!(String::from(k.clone()), $known);
        assert_eq!(AsRef::<str>::as_ref(&k), $known);
        assert!(k == *$known && k == $known && k == String::from($known));
        assert!(k != *"other" && k != "other" && k != String::from("other"));
        assert_eq!(text(&k), format!("\"{}\"", $known));
        assert_eq!(serde_json::from_str::<$t>(&text(&k)).unwrap(), k);
        assert_eq!(serde_json::from_str::<$t>("\"free-form\"").unwrap().as_str(), "free-form");
        assert!(serde_json::from_str::<$t>("1").is_err());
        assert!(<$t>::default() < k);
    }};
}

#[test]
fn owned_string_newtypes() {
    owned_newtype!(ServiceType, "replication");
    owned_newtype!(QuotaType, "hard");
    owned_newtype!(ServiceAction, "restart");
    owned_newtype!(SyncStatus, "enable");
    owned_newtype!(BktOp, "make-with-versioning");
    owned_newtype!(SiteResyncOp, "start");
    owned_newtype!(SREntityType, "bucket");
    owned_newtype!(AccountStatus, "enabled");
    owned_newtype!(GroupStatus, "disabled");
}

/// One `&'static str` newtype with known values.
macro_rules! static_newtype {
    ($t:ty, $k:expr_2021) => {{
        let k: $t = $k;
        let known: &str = k.as_str();
        assert_eq!(k.String(), known);
        assert_eq!(k.to_string(), known);
        assert_eq!(<$t>::default().as_str(), "");
        assert!(k == *known && k == known && k == String::from(known));
        assert!(k != "other");
        assert_eq!(text(&k), format!("\"{}\"", known));
        assert_eq!(serde_json::from_str::<$t>(&text(&k)).unwrap(), k);
        assert_eq!(serde_json::from_str::<$t>("\"unheard-of\"").unwrap().as_str(), "unheard-of");
        assert!(serde_json::from_str::<$t>("null").is_err());
    }};
}

#[test]
fn static_string_newtypes() {
    static_newtype!(ItemState, ItemOnline);
    static_newtype!(backendType, FsType);
    static_newtype!(ProfilerType, ProfilerCPUIO);
    assert_eq!(serde_json::from_str::<ItemState>("\"offline\"").unwrap(), ItemOffline);
    assert_eq!(serde_json::from_str::<ItemState>("\"initializing\"").unwrap(), ItemInitializing);
}

#[test]
fn profiler_types_convert_from_names() {
    for (n, p) in [
        ("cpu", ProfilerCPU),
        ("cpuio", ProfilerCPUIO),
        ("mem", ProfilerMEM),
        ("block", ProfilerBlock),
        ("mutex", ProfilerMutex),
        ("trace", ProfilerTrace),
        ("threads", ProfilerThreads),
        ("goroutines", ProfilerGoroutines),
    ] {
        assert_eq!(ProfilerType::from(n), p);
        assert_eq!(ProfilerType::from(n.to_string()), p);
        assert_eq!(serde_json::from_str::<ProfilerType>(&format!("\"{n}\"")).unwrap(), p);
    }
    assert_eq!(ProfilerType::from("heap").as_str(), "heap");
    assert_eq!(ProfilerType::from(String::from("heap2")).as_str(), "heap2");
}
