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
pub async fn initFederatorBackend(app: &'static AppState, buckets: Vec<String>, objLayer: Arc<dyn ObjectLayer>) {
    if buckets.len() == 0 {
        return;
    }

    // Get buckets in the DNS
    let (dnsBuckets, err) = match app.cfg.dns_config.List().await {
        Ok(v) => (Some(v), None),
        Err(e) => (None, Some(e)),
    };
    if err.is_some() && !IsErrIgnored(err.as_ref().unwrap(), &[&dns::DnsError::NoEntriesFound, &dns::DnsError::NotImplemented, &dns::DnsError::DomainMissing]) {
        dnsLogIf(&GlobalContext, err.unwrap(), &[]);
        return;
    }

    let mut bucketsSet = set::NewStringSet();
    let mut bucketsToBeUpdated = set::NewStringSet();
    let mut bucketsInConflict = set::NewStringSet();

    // This means that domain is updated, we should update
    // all bucket entries with new domain name.
    let domainMissing = match &err { Some(e) => s3lite_errkit::has(e, &dns::DnsError::DomainMissing), None => false };
    if let Some(dnsBuckets) = &dnsBuckets {
        for bucket in buckets.iter() {
            bucketsSet.Add(bucket.clone());
            let r = dnsBuckets.get(bucket);
            if r.is_none() {
                bucketsToBeUpdated.Add(bucket.clone());
                continue;
            }
            let r = r.unwrap();
            if !app.rt.domain_i_ps.read().Intersection(set::CreateStringSet(getHostsSlice(r))).IsEmpty() {
                if app.rt.domain_i_ps.read().Difference(set::CreateStringSet(getHostsSlice(r))).IsEmpty() && !domainMissing {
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
                bucketsToBeUpdated.Add(bucket.clone());
                continue;
            }

            // No IPs seem to intersect, this means that bucket exists but has
            // different IP addresses perhaps from a different deployment.
            // bucket names are globally unique in federation at a given
            // path prefix, name collision is not allowed. We simply log
            // an error and continue.
            bucketsInConflict.Add(bucket.clone());
        }
    }

    // Add/update buckets that are not registered with the DNS
    let bucketsToBeUpdatedSlice = bucketsToBeUpdated.ToSlice();
    let mut g = errgroup::WithNErrs(bucketsToBeUpdatedSlice.len()).WithConcurrency(50);

    for index in 0..bucketsToBeUpdatedSlice.len() {
        let bucketsToBeUpdatedSlice = bucketsToBeUpdatedSlice.clone();
        g.Go(async move {
            return app.cfg.dns_config.Put(&bucketsToBeUpdatedSlice[index]).await;
        }, index);
    }

    let ctx = GlobalContext.clone();
    for err in g.Wait().await.into_iter().flatten() {
        dnsLogIf(&ctx, err, &[]);
        return;
    }

    for bucket in bucketsInConflict.ToSlice() {
        dnsLogIf(&ctx, anyhow!("Unable to add bucket DNS entry for bucket {}, an entry exists for the same bucket by a different tenant. This local bucket will be ignored. Bucket names are globally unique in federated deployments. Use path style requests on following addresses '{:?}' to access this bucket", bucket, app.rt.domain_i_ps.read().ToSlice()), &[]);
    }

    let tasks = tokio_util::task::TaskTracker::new();
    // Remove buckets that are in DNS for this server, but aren't local
    if let Some(dnsBuckets) = &dnsBuckets {
        for (bucket, records) in dnsBuckets.iter() {
            if bucketsSet.Contains(bucket) {
                continue;
            }

            if app.rt.domain_i_ps.read().Intersection(set::CreateStringSet(getHostsSlice(records))).IsEmpty() {
                // This is not for our server, so we can continue
                continue;
            }

            let bucket = bucket.clone();
            tasks.spawn(async move {
                // We go to here, so we know the bucket no longer exists,
                // but is registered in DNS to this server
                if let Err(err) = app.cfg.dns_config.Delete(&bucket).await {
                    dnsLogIf(&GlobalContext, anyhow!("Failed to remove DNS entry for {} due to {}",
                        bucket, err), &[]);
                }
            });
        }
    }
    tasks.close();
    tasks.wait().await;
}
