use crate::cmd::subsys_log::enc_log_if;
use crate::prelude::Error;
use crate::reloc::replication::REPL_STATUS_REGEX;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::internal::bucket::replication;
use crate::internal::crypto;

// The status the internal replication status text (`arn1=COMPLETED;arn2=FAILED;`) records for the target `arn`, empty when
// the target is not in it.
pub(super) fn target_replication_status_of(replication_status_internal: &str, arn: &str) -> replication::StatusType {
    REPL_STATUS_REGEX
        .captures_iter(replication_status_internal)
        .find(|target| &target[1] == arn)
        .map(|target| replication::StatusType(target[2].to_string()))
        .unwrap_or_default()
}

// logChecksumDecryptError - logs why the object checksum could not be opened, a mismatching
// secret key is the caller's mistake and not logged.
pub(super) fn log_checksum_decrypt_error(err: Error) {
    if !s3lite_errkit::has(&err, &crypto::SseError::SecretKeyMismatch) {
        enc_log_if(&GLOBAL_CONTEXT, err, &[]);
    }
}
