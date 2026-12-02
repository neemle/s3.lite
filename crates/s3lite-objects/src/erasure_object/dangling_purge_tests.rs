//! What the object layer does with a version the drives proved dangling: a restore read must
//! keep it, an ordinary read purges it from every slot and audits the answer of each slot.
use crate::admin_types::logger::audit::Entry;
use crate::cmd::StorageError;
use crate::erasure_object::dangling_evidence::DanglingEvidence;
use crate::erasure_object::info_version_dangling_audit_tests::AUDIT_REGISTRY;
use crate::internal::logger;
use crate::internal::logger::target::loggertypes::{TARGET_HTTP, TargetStats, TargetType};
use crate::prelude::*;
use crate::restore_generation_tests::{erasure_set, missing_version};
use crate::*;
use s3lite_ctx::Ctx;
use std::{
    any::Any,
    sync::{Arc, Mutex},
};

struct PurgeAuditSink {
    entries: Mutex<Vec<Entry>>,
}

#[async_trait::async_trait]
impl logger::Target for PurgeAuditSink {
    fn string(&self) -> String {
        "objects purge audit recorder".into()
    }
    fn endpoint(&self) -> String {
        "memory://objects-purge-audit".into()
    }
    fn stats(&self) -> TargetStats {
        TargetStats::default()
    }
    async fn initialize(&self, _: &Ctx) -> Result<()> {
        Ok(())
    }
    fn is_online(&self, _: &Ctx) -> bool {
        true
    }
    fn cancel(&self) {}
    fn deliver_entry(&self, _: &Ctx, entry: &dyn Any) -> Result<()> {
        if let Some(entry) = entry.downcast_ref::<Entry>()
            && entry.event == "DeleteDanglingObject"
        {
            self.entries.lock().unwrap().push(entry.clone());
        }
        Ok(())
    }
    fn type_(&self) -> TargetType {
        TARGET_HTTP
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Four slots that hold nothing of the object: three answer that the file is gone, one is offline.
fn lost_object_set() -> ErasureObjects {
    erasure_set(vec![missing_version(), None, missing_version(), missing_version()])
}

fn lost_object_errs() -> Vec<Option<Error>> {
    vec![
        Some(anyhow::Error::new(StorageError::FileNotFound)),
        Some(anyhow::Error::new(StorageError::DiskNotFound)),
        Some(anyhow::Error::new(StorageError::FileNotFound)),
        Some(anyhow::Error::new(StorageError::FileNotFound)),
    ]
}

#[tokio::test]
async fn a_restore_read_keeps_a_dangling_version_instead_of_purging_it() {
    let set = lost_object_set();
    let meta: Vec<FileInfo> = Vec::new();
    let errs = lost_object_errs();
    let evidence = DanglingEvidence {
        meta_arr: &meta,
        errs: &errs,
        data_errs_by_part: None,
    };

    let mut expiring = ObjectOptions::default();
    expiring.transition.expire_restored = true;
    let error = set
        .delete_if_dangling("reports", "report.csv", evidence, &expiring)
        .await
        .unwrap_err();
    assert!(
        s3lite_errkit::has(&error, &ErasureError::ReadQuorum),
        "the restore of a version must not be lost to a purge: {error:#}"
    );

    let mut restoring = ObjectOptions::default();
    restoring.transition.restore_request = Some(Arc::new(
        s3lite_types::reloc::ilm::RestoreObjectRequest::default(),
    ));
    let error = set
        .delete_if_dangling("reports", "report.csv", evidence, &restoring)
        .await
        .unwrap_err();
    assert!(
        s3lite_errkit::has(&error, &ErasureError::ReadQuorum),
        "a restore read may not delete what it could not read: {error:#}"
    );
}

#[tokio::test]
async fn a_dangling_version_is_purged_from_every_slot_and_each_answer_is_audited() {
    let _registry = AUDIT_REGISTRY.lock().unwrap();
    let set = lost_object_set();
    let sink = Arc::new(PurgeAuditSink {
        entries: Mutex::new(Vec::new()),
    });
    let target: Arc<dyn logger::Target> = sink.clone();
    assert!(logger::AUDIT_TARGETS.add_if_absent(target.clone()));
    let _remove_sink = scopeguard::guard(target, |own| {
        logger::AUDIT_TARGETS
            .mu
            .write()
            .retain(|target| !Arc::ptr_eq(target, &own));
    });

    let meta: Vec<FileInfo> = (0..4).map(|_| FileInfo::default()).collect();
    let errs = lost_object_errs();
    // The heal scan of the only part: three drives have no part file, the offline drive has no part at all.
    let parts: HashMap<i32, Vec<i32>> = HashMap::from([(
        0,
        vec![
            CHECK_PART_FILE_NOT_FOUND,
            CHECK_PART_DISK_NOT_FOUND,
            CHECK_PART_FILE_NOT_FOUND,
            CHECK_PART_FILE_NOT_FOUND,
        ],
    )]);
    let evidence = DanglingEvidence {
        meta_arr: &meta,
        errs: &errs,
        data_errs_by_part: Some(&parts),
    };

    let purged = set
        .delete_if_dangling("reports", "report.csv", evidence, &ObjectOptions::default())
        .await
        .unwrap();
    assert!(
        !purged.is_valid(),
        "the purge can only describe an object no drive still holds"
    );

    let entries = sink.entries.lock().unwrap();
    let [event] = entries.as_slice() else {
        panic!("exactly one audit for the purged dangling object")
    };
    assert_eq!(event.event, "DeleteDanglingObject");
    assert_eq!(
        (
            event.api.bucket.as_str(),
            event.api.objects[0].object_name.as_str()
        ),
        ("reports", "report.csv")
    );
    let tag = |name: &str| event.tags.get(name).map(ToString::to_string);
    assert_eq!(tag("invalid").as_deref(), Some("\"1\""), "no drive kept readable metadata");
    assert_eq!(
        tag("d:p").as_deref(),
        Some("\"2:2\""),
        "the layout of this set stands in for the lost one"
    );
    assert_eq!(tag("offline").as_deref(), Some("\"1\""), "one slot was not reachable");
    for slot in 0..4 {
        assert!(
            event.tags.contains_key(&format!("ddisk-{slot}")),
            "the answer of slot {slot} belongs to the audit"
        );
    }
}
