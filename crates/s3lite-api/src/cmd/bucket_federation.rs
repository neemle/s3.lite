//! The bucket federation: at start-up the buckets of this server are registered in the DNS store of the deployment (etcd),
//! and the registrations of buckets that no longer exist are removed.
use anyhow::anyhow;
use crate::cmd::bucket;
use s3lite_erasure::cmd::ReadAt;
use s3lite_erasure::support::is_err_ignored;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{
    AppState, BucketConfigUpdates, HostPorts, RemoteTargetAdministration, ReplicationStatsUpdates,
    ServerOptions, buckets, dns_log_if, get_hosts_slice, host, records,
};
use std::collections::{HashMap, HashSet};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::internal::config::dns;
use crate::pkg::set;
use crate::pkg::sync::errgroup;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;

// Check if there are buckets on server without corresponding entry in etcd backend and
// make entries. Here is the general flow
// - Range over all the available buckets
// - Check if a bucket has an entry in etcd backend
// -- If no, make an entry
// -- If yes, check if the entry matches local IP check if we
//
//	need to update the entry then proceed to update
//
// -- If yes, check if the IP of entry matches local IP.
//
//	This means entry is for this instance.
//
// -- If IP of the entry doesn't match, this means entry is
//
//	for another instance. Log an error to console.
pub async fn init_federator_backend(app: &'static AppState, buckets: Vec<String>) {
    if buckets.is_empty() {
        return;
    }
    BucketFederation { app, host: app.host_ports(), buckets }.register().await;
}

/// How a local bucket stands with the DNS store.
enum DnsRegistration {
    /// No entry, or an entry whose addresses differ from the local ones: the entry is (re)written.
    Update,
    /// An entry that matches this server.
    Unchanged,
    /// An entry of another deployment.
    Conflict,
}

/// The buckets to write to the DNS store and the buckets whose names another deployment holds.
#[derive(Default)]
struct RegistrationPlan {
    to_update: Vec<String>,
    in_conflict: Vec<String>,
}

/// The registration of the buckets of this server in the DNS store of the deployment, and the removal of the entries of
/// buckets that are gone.
struct BucketFederation {
    app: &'static AppState,
    host: HostPorts<'static>,
    buckets: Vec<String>,
}

impl BucketFederation {
    async fn register(&self) {
        // Get buckets in the DNS
        // A store that has nothing to list (or cannot list at all) has no entries: every local bucket is new to it.
        let (dns_buckets, error) = match self.host.dns.list_all().await {
            Ok(listed) => (listed, None),
            Err(error) => (HashMap::new(), Some(error)),
        };
        // A missing domain (the domain is updated) leaves no entries to compare with, so every bucket entry is written again
        // with the new domain name.
        if let Some(error) = error
            && !is_err_ignored(&error, &[&dns::DnsError::NoEntriesFound, &dns::DnsError::NotImplemented, &dns::DnsError::DomainMissing])
        {
            dns_log_if(&GLOBAL_CONTEXT, error, &[]);
            return;
        }
        let plan = self.plan(&dns_buckets);
        // Add/update buckets that are not registered with the DNS
        if !self.put_entries(&plan.to_update).await {
            return;
        }
        self.log_conflicts(&plan.in_conflict);
        // Remove buckets that are in DNS for this server, but aren't local
        self.remove_stale_entries(&dns_buckets).await;
    }

    fn registration_of(&self, records: Option<&Vec<dns::SrvRecord>>) -> DnsRegistration {
        let Some(records) = records else {
            return DnsRegistration::Update;
        };
        let domain_ips = self.app.host_ports().options.domain_ips();
        if domain_ips.intersection(set::create_string_set(get_hosts_slice(records))).is_blank() {
            // No IPs seem to intersect, this means that bucket exists but has
            // different IP addresses perhaps from a different deployment.
            // bucket names are globally unique in federation at a given
            // path prefix, name collision is not allowed. We simply log
            // an error and continue.
            return DnsRegistration::Conflict;
        }
        if domain_ips.difference(set::create_string_set(get_hosts_slice(records))).is_blank() {
            // No difference in terms of domainIPs and nothing
            // has changed so we don't change anything on the etcd.
            //
            // Additionally also check if domain is updated/missing with more
            // entries, if that is the case we should update the
            // new domain entries as well.
            return DnsRegistration::Unchanged;
        }
        // if domain IPs intersect then it won't be an empty set.
        // such an intersection means that bucket exists on etcd.
        // but if we do see a difference with local domain IPs with
        // hostSlice from etcd then we should update with newer
        // domainIPs, we proceed to do that here.
        DnsRegistration::Update
    }

    fn plan(&self, dns_buckets: &HashMap<String, Vec<dns::SrvRecord>>) -> RegistrationPlan {
        let mut plan = RegistrationPlan::default();
        for bucket in self.buckets.iter() {
            match self.registration_of(dns_buckets.get(bucket)) {
                DnsRegistration::Update => plan.to_update.push(bucket.clone()),
                DnsRegistration::Conflict => plan.in_conflict.push(bucket.clone()),
                DnsRegistration::Unchanged => {}
            }
        }
        plan
    }

    /// Writes the entries; false when one failed (it is logged, the rest of the start-up registration is skipped).
    async fn put_entries(&self, to_update: &[String]) -> bool {
        let group = errgroup::with_n_errs(to_update.len()).with_concurrency(50);
        for (index, bucket) in to_update.iter().cloned().enumerate() {
            let host = self.host;
            group.go(async move { host.dns.put(&bucket).await }, index);
        }
        let Some(error) = group.wait().await.into_iter().flatten().next() else {
            return true;
        };
        dns_log_if(&GLOBAL_CONTEXT, error, &[]);
        false
    }

    fn log_conflicts(&self, in_conflict: &[String]) {
        for bucket in in_conflict {
            dns_log_if(&GLOBAL_CONTEXT, anyhow!("Unable to add bucket DNS entry for bucket {}, an entry exists for the same bucket by a different tenant. This local bucket will be ignored. Bucket names are globally unique in federated deployments. Use path style requests on following addresses '{:?}' to access this bucket", bucket, self.app.host_ports().options.domain_ips().to_slice()), &[]);
        }
    }

    async fn remove_stale_entries(&self, dns_buckets: &HashMap<String, Vec<dns::SrvRecord>>) {
        let local: HashSet<&str> = self.buckets.iter().map(String::as_str).collect();
        let tasks = tokio_util::task::TaskTracker::new();
        for (bucket, records) in dns_buckets.iter() {
            // not for our server, or still a local bucket: nothing to remove
            if local.contains(bucket.as_str()) || self.app.host_ports().options.domain_ips().intersection(set::create_string_set(get_hosts_slice(records))).is_blank() {
                continue;
            }
            tasks.spawn(Self::delete_entry(self.host, bucket.clone()));
        }
        tasks.close();
        tasks.wait().await;
    }

    async fn delete_entry(host: HostPorts<'static>, bucket: String) {
        // We go to here, so we know the bucket no longer exists,
        // but is registered in DNS to this server
        if let Err(error) = host.dns.delete(&bucket).await {
            dns_log_if(&GLOBAL_CONTEXT, anyhow!("Failed to remove DNS entry for {} due to {}", bucket, error), &[]);
        }
    }
}
