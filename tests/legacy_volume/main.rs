//! DOS-83: volumes written by old s3.lite releases. The expected values in tests/fixtures/reference_legacy/vectors.json come from
//! the reference code (scripts/reference_oracle/legacy_vectors.sh, scratch test zz_oracle_legacyvec_test.go compiled into package
//! cmd of the reference tree):
//!   * xl.json (pre-2020 object metadata): how getFileInfo / getAllFileInfoVersions decode the document written by the legacy
//!     conversion of the oracle volume, what the reference answers for invalid documents (StorageError::FileCorrupt), and the
//!     xl.meta bytes the reference persists for it;
//!   * format.json V1 -> V2 -> V3 migration (formatErasureMigrate), including what it refuses (the "fs" backend);
//! plus the Rust side of the legacy xl.json file layout (readers for a volume whose format.json has the CRCMOD algorithm are
//! covered end to end by scripts/reference_oracle/oracle_run.sh of the legacy volume operations, which need Docker).

#[path = "../golden_common/compat.rs"]
mod compat;
mod constants;
mod fi_canon;
mod undecodable_sections;
mod drive;
mod legacy_host;

