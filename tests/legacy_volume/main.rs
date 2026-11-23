//! DOS-83: volumes written by old s3.lite releases. The expected values in tests/fixtures/go_legacy/vectors.json come from the
//! real Go code (scripts/go_oracle/legacy_vectors.sh, scratch test zz_oracle_legacyvec_test.go compiled into package cmd of
//! go-src with `go test -overlay`):
//!   * xl.json (pre-2020 object metadata): how getFileInfo / getAllFileInfoVersions decode the document written by the
//!     legacy conversion of the oracle volume, what Go answers for invalid documents (StorageError::FileCorrupt), and the xl.meta bytes Go
//!     persists for it;
//!   * format.json V1 -> V2 -> V3 migration (formatErasureMigrate), including what it refuses (the "fs" backend);
//! plus the Rust side of the legacy xl.json file layout (readers for a volume whose format.json has the CRCMOD algorithm are
//! covered end to end by scripts/go_oracle/oracle_run.sh legacy-ops / rust-on-go, which need Docker).

mod constants;
mod fi_canon;
mod undecodable_sections;
mod drive;
mod legacy_host;

use constants::{VECTORS};
use fi_canon::{rand_suffix, undecodable_notify_targets};
use drive::{Drive};
use legacy_host::{LegacyHost};
