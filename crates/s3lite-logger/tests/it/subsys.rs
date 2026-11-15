//! `Subsys*` entry points: the subsystem is a parameter, the entries are those of the plain `LogIf` family.
use crate::common::{ctx, env, system, MemSink};
use anyhow::anyhow;
use s3lite_logger::internal::logger::{self as logger, Subsys, SubsysLogAlwaysIf, SubsysLogIf, SubsysLogOnceIf};

#[test]
fn the_subsystem_names_are_the_go_spellings() {
    let names = [
        (Subsys::ADMIN, "admin"), (Subsys::AUTHN, "authN"), (Subsys::AUTHZ, "authZ"), (Subsys::BATCH, "batch"),
        (Subsys::BOOTSTRAP, "bootstrap"), (Subsys::CONFIG, "config"), (Subsys::DECOM, "decom"), (Subsys::DNS, "dns"),
        (Subsys::ENCRYPTION, "encryption"), (Subsys::ETCD, "etcd"), (Subsys::HEALING, "healing"), (Subsys::IAM, "iam"),
        (Subsys::ILM, "ilm"), (Subsys::INTERNAL, "internal"), (Subsys::KMS, "kms"), (Subsys::METRICS, "metrics"),
        (Subsys::PEERS, "peers"), (Subsys::PROXY, "proxy"), (Subsys::REBALANCE, "rebalance"),
        (Subsys::REPLICATION, "replication"), (Subsys::S3, "s3"), (Subsys::SCANNER, "scanner"), (Subsys::SFTP, "sftp"),
        (Subsys::SHUTDOWN, "shutdown"), (Subsys::STORAGE, "storage"), (Subsys::STS, "sts"), (Subsys::TIER, "tier"),
        (Subsys::TRANSITION, "transition"),
    ];
    for (s, want) in names {
        assert_eq!(s.as_str(), want);
    }
}

#[test]
fn log_if_names_the_api_after_the_subsystem() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    SubsysLogIf(&ctx(), Subsys::STORAGE, anyhow!("disk failed"), &[]);
    let logs = sink.logs.lock();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].API.as_ref().unwrap().Name, "SYSTEM.storage");
}

#[test]
fn log_if_ignores_no_error_and_ignored_errors_but_log_always_if_does_not() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    SubsysLogIf(&ctx(), Subsys::STORAGE, None::<&anyhow::Error>, &[]);
    SubsysLogIf(&ctx(), Subsys::STORAGE, anyhow!("context canceled"), &[]);
    assert!(sink.logs.lock().is_empty());
    SubsysLogAlwaysIf(&ctx(), Subsys::STORAGE, anyhow!("context canceled"), &[]);
    SubsysLogAlwaysIf(&ctx(), Subsys::STORAGE, None::<&anyhow::Error>, &[]);
    assert_eq!(sink.logs.lock().len(), 1);
}

#[test]
fn log_once_if_logs_one_entry_per_id_and_error() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    for _ in 0..3 {
        SubsysLogOnceIf(&ctx(), Subsys::BOOTSTRAP, anyhow!("peer down"), "boot-1", &[]);
    }
    assert_eq!(sink.logs.lock().len(), 1);
    assert_eq!(logger::logOnce.IDMap.lock()["boot-1"].Count, 3);
    assert_eq!(sink.logs.lock()[0].API.as_ref().unwrap().Name, "SYSTEM.bootstrap");
}
