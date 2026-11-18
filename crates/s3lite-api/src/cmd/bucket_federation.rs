//! The bucket federation: at start-up the buckets of this server are registered in the DNS store of the deployment (etcd),
//! and the registrations of buckets that no longer exist are removed.
use super::*;
use crate::internal::config::dns;
use crate::pkg::set;
use crate::pkg::sync::errgroup;
use crate::prelude::*;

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
pub async fn init_federator_backend(app: &'static AppState, buckets: Vec<String>, _obj_layer: Arc<dyn ObjectLayer>) {
    if buckets.len() == 0 {
        return;
    }

    // Get buckets in the DNS
    let (dns_buckets, error) = match app.cfg.dns_config.list_all().await {
        Ok(v) => (Some(v), None),
        Err(e) => (None, Some(e)),
    };
    if error.is_some() && !is_err_ignored(error.as_ref().unwrap(), &[&dns::DnsError::NoEntriesFound, &dns::DnsError::NotImplemented, &dns::DnsError::DomainMissing]) {
        dns_log_if(&GLOBAL_CONTEXT, error.unwrap(), &[]);
        return;
    }

    let mut buckets_set = set::new_string_set();
    let mut buckets_to_be_updated = set::new_string_set();
    let mut buckets_in_conflict = set::new_string_set();

    // This means that domain is updated, we should update
    // all bucket entries with new domain name.
    let domain_missing = match &error { Some(e) => s3lite_errkit::has(e, &dns::DnsError::DomainMissing), None => false };
    if let Some(dns_buckets) = &dns_buckets {
        for bucket in buckets.iter() {
            buckets_set.add_entry(bucket.clone());
            let r = dns_buckets.get(bucket);
            if r.is_none() {
                buckets_to_be_updated.add_entry(bucket.clone());
                continue;
            }
            let r = r.unwrap();
            if !app.rt.domain_i_ps.read().intersection(set::create_string_set(get_hosts_slice(r))).is_blank() {
                if app.rt.domain_i_ps.read().difference(set::create_string_set(get_hosts_slice(r))).is_blank() && !domain_missing {
                    // No difference in terms of domainIPs and nothing
                    // has changed so we don't change anything on the etcd.
                    //
                    // Additionally also check if domain is updated/missing with more
                    // entries, if that is the case we should update the
                    // new domain entries as well.
                    continue;
                }

                // if domain IPs intersect then it won't be an empty set.
                // such an intersection means that bucket exists on etcd.
                // but if we do see a difference with local domain IPs with
                // hostSlice from etcd then we should update with newer
                // domainIPs, we proceed to do that here.
                buckets_to_be_updated.add_entry(bucket.clone());
                continue;
            }

            // No IPs seem to intersect, this means that bucket exists but has
            // different IP addresses perhaps from a different deployment.
            // bucket names are globally unique in federation at a given
            // path prefix, name collision is not allowed. We simply log
            // an error and continue.
            buckets_in_conflict.add_entry(bucket.clone());
        }
    }

    // Add/update buckets that are not registered with the DNS
    let buckets_to_be_updated_slice = buckets_to_be_updated.to_slice();
    let g = errgroup::with_n_errs(buckets_to_be_updated_slice.len()).with_concurrency(50);

    for index in 0..buckets_to_be_updated_slice.len() {
        let buckets_to_be_updated_slice = buckets_to_be_updated_slice.clone();
        g.go(async move {
            return app.cfg.dns_config.put(&buckets_to_be_updated_slice[index]).await;
        }, index);
    }

    let ctx = GLOBAL_CONTEXT.clone();
    for error in g.wait().await.into_iter().flatten() {
        dns_log_if(&ctx, error, &[]);
        return;
    }

    for bucket in buckets_in_conflict.to_slice() {
        dns_log_if(&ctx, anyhow!("Unable to add bucket DNS entry for bucket {}, an entry exists for the same bucket by a different tenant. This local bucket will be ignored. Bucket names are globally unique in federated deployments. Use path style requests on following addresses '{:?}' to access this bucket", bucket, app.rt.domain_i_ps.read().to_slice()), &[]);
    }

    let tasks = tokio_util::task::TaskTracker::new();
    // Remove buckets that are in DNS for this server, but aren't local
    if let Some(dns_buckets) = &dns_buckets {
        for (bucket, records) in dns_buckets.iter() {
            if buckets_set.includes(bucket) {
                continue;
            }

            if app.rt.domain_i_ps.read().intersection(set::create_string_set(get_hosts_slice(records))).is_blank() {
                // This is not for our server, so we can continue
                continue;
            }

            let bucket = bucket.clone();
            tasks.spawn(async move {
                // We go to here, so we know the bucket no longer exists,
                // but is registered in DNS to this server
                if let Err(error) = app.cfg.dns_config.delete(&bucket).await {
                    dns_log_if(&GLOBAL_CONTEXT, anyhow!("Failed to remove DNS entry for {} due to {}",
                        bucket, error), &[]);
                }
            });
        }
    }
    tasks.close();
    tasks.wait().await;
}
