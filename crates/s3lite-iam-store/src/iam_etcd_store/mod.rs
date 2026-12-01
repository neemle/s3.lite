//! PORT OF go-src/cmd/iam-etcd-store.go (500 lines)

#![warn(unused_must_use)]

mod etcd_kvs;
mod iam_etcd_store;
mod iam_etcd_store_watch;
mod user_ref;
mod user_key_space;
mod iam_etcd_store_load_identities;

#[cfg(test)]
mod tests;

pub use etcd_kvs::{etcd_kvs_to_set, extract_path_prefix_and_suffix, new_iam_etcd_store};
pub use iam_etcd_store::IAMEtcdStore;

