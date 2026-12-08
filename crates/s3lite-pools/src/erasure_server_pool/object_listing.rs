use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::internal::logger;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;
use crate::erasure_server_pool::delete_marker::{next_list_marker, split_listing, truncate_to};

// ObjectListing lists the objects of a bucket, and answers the probes of some clients without listing.
pub(super) struct ObjectListing<'a> {
    pub(super) pools: &'a ErasureServerPools,
    pub(super) ctx: &'a Ctx,
    pub(super) args: ListObjectsArgs<'a>,
    pub(super) options: ListPathOptions,
}

impl ObjectListing<'_> {
pub(super) async fn run(&self) -> Result<ListObjectsInfo> {
        let ListObjectsArgs { prefix, marker, delimiter, max_keys, .. } = self.args;
        let ri = logger::get_req_info(self.ctx);
        let hadoop = ri.as_ref().is_some_and(|ri| ri.user_agent.contains("Hadoop ") && ri.user_agent.contains("scala/"));

        if hadoop && delimiter == SLASH_SEPARATOR && max_keys == 2 && marker.is_empty() {
            // Optimization for Spark/Hadoop workload where spark sends a garbage
            // request of this kind
            //
            // GET /testbucket/?list-type=2&delimiter=%2F&max-keys=2&prefix=parquet%2F_SUCCESS%2F&fetch-owner=false
            //
            // Here spark is expecting that the List() return empty instead, so from s3.lite's point
            // of view if we simply do a GetObjectInfo() on this prefix by treating it as an object
            // We save a lot of calls over the network.
            //
            // This happens repeatedly for all objects that are created concurrently() avoiding this
            // as a List() call is an important performance improvement.
            //
            // Spark based s3a committers are a  big enough use-case to have this optimization.
            //
            // A sample code to see the improvements is as follows, this sample code is
            // simply a read on JSON from s3.lite and write it back as "parquet".
            //
            // import org.apache.spark.sql.SparkSession
            // import org.apache.spark.sql.types.{IntegerType, StringType, StructField, StructType}
            // object SparkJSONRead {
            //   def main(args: Array[String]): Unit = {
            //     val spark:SparkSession = SparkSession.builder()
            //       .appName("SparkByExample")
            //       .master("local[1]").getOrCreate()
            //
            //     spark.sparkContext.setLogLevel("ERROR")
            //     spark.sparkContext.hadoopConfiguration.set("fs.s3a.endpoint", "http://s3.lite-lb:9000")
            //     spark.sparkContext.hadoopConfiguration.set("fs.s3a.path.style.access", "true")
            //     spark.sparkContext.hadoopConfiguration.set("fs.s3a.access.key", "<vendor>admin")
            //     spark.sparkContext.hadoopConfiguration.set("fs.s3a.secret.key", "<vendor>admin")
            //
            //     val df = spark.read.json("s3a://testbucket/s3.json")
            //
            //     df.write.parquet("s3a://testbucket/parquet/")
            //   }
            // }
            if let Some(page) = self.hadoop_probe().await? {
                return Ok(page);
            }
        }

        if !prefix.is_empty() && max_keys == 1 && marker.is_empty() {
            // Optimization for certain applications like
            // - Cohesity
            // - Actifio, Splunk etc.
            // which send ListObjects requests where the actual object
            // itself is the prefix and max-keys=1 in such scenarios
            // we can simply verify locally if such an object exists
            // to avoid the need for ListObjects().
            if let Some(page) = self.single_object_probe().await? {
                return Ok(page);
            }
        }
        self.list_page(self.options.clone(), max_keys).await
    }

async fn hadoop_probe(&self) -> Result<Option<ListObjectsInfo>> {
        if self.is_s3a_directory_object() {
            if let Some(page) = self.directory_object_probe().await? {
                return Ok(Some(page));
            }
        }
        // Hadoop makes the max-keys=2 listing call just to find if the directory is empty or not, or in the case
        // of an object to check for object existence. For versioned buckets, s3.lite's non-recursive
        // call will report top level prefixes in deleted state, whereas spark/hadoop interpret this as non-empty
        // and throw a 404 exception. This is especially a problem for spark jobs overwriting the same partition
        // repeatedly. This workaround recursively lists the top 3 entries including delete markers to reflect the
        // correct state of the directory in the list results.
        if self.options.prefix.ends_with(SLASH_SEPARATOR) {
            return self.list_directory().await.map(Some);
        }
        Ok(None)
    }

// List of standard files supported by s3a
    // that involves a List() on a directory
    // where directory is actually an object on
    // namespace.
    fn is_s3a_directory_object(&self) -> bool {
        let prefix = self.args.prefix;
        // Add any other files in future
        !prefix.is_empty() && ["_SUCCESS/", ".parquet/", ".csv/", ".json/", ".avro/", ".orc/", ".txt/"].iter().any(|suffix| prefix.ends_with(suffix))
    }

// An empty page when the directory is an object, none when the listing has to answer.
    async fn directory_object_probe(&self) -> Result<Option<ListObjectsInfo>> {
        let bucket = self.args.bucket;
        // The prefix of an s3a directory object ends with a slash; the object is named without it.
        let object = self.args.prefix.trim_end_matches(SLASH_SEPARATOR);
        let read = self.pools.get_object_info(self.ctx, bucket, object, ObjectOptions { no_lock: true, ..Default::default() }).await;
        // The reference reads objInfo.IsLatest && objInfo.DeleteMarker together with a non-nil err
        let (obj_info, err) = match read {
            Ok(object_info) => (object_info, None),
            Err(err) => (object_info_of_err(&err).unwrap_or_default(), Some(err)),
        };
        let Some(err) = err else {
            self.expired_by_ilm(&obj_info).await;
            return Ok(Some(ListObjectsInfo::default()));
        };
        // The read names no version, so the only error that carries an object is the marker that is the latest version.
        if obj_info.delete_marker {
            self.expired_by_ilm(&obj_info).await;
            return Ok(Some(ListObjectsInfo::default()));
        }
        if is_err_bucket_not_found(&err) {
            return Err(err);
        }
        if context_canceled(self.ctx) {
            return Err(anyhow::Error::from(s3lite_ctx::CtxError::Canceled));
        }
        Ok(None)
    }

// The success marker of a directory. A marker that is the latest version answers with an error that carries it: the marker
    // is what the error tells, and nothing at all when the read failed for another reason.
    async fn success_marker(&self, object: &str) -> ObjectInfo {
        let read = self.pools.get_object_info(self.ctx, self.args.bucket, object, ObjectOptions { no_lock: true, ..Default::default() }).await;
        read.unwrap_or_else(|err| object_info_of_err(&err).unwrap_or_default())
    }

// Lists the directory recursively, including delete markers.
    async fn list_directory(&self) -> Result<ListObjectsInfo> {
        let mut page = self.list_page(self.options.clone(), self.args.max_keys).await?;
        if !page.objects.is_empty() {
            return Ok(page);
        }
        let mut prefixes: Vec<String> = Vec::new();
        for prefix in page.prefixes.iter() {
            let marker = self.success_marker(&path_join(&[prefix, "_SUCCESS"])).await;
            if !(marker.is_latest && marker.delete_marker) {
                prefixes.push(prefix.clone());
            }
        }
        if !prefixes.is_empty() {
            let marker = self.success_marker(&path_join(&[&self.options.prefix, "_SUCCESS"])).await;
            // The prefix ends with a slash, so a live _SUCCESS of the directory is a name of the page, which is empty here;
            // what the read answers is the marker that deletes it, or nothing.
            if marker.delete_marker {
                return Ok(ListObjectsInfo::default());
            }
        }
        page.prefixes = prefixes;
        Ok(page)
    }

// The page for an object that is the prefix itself; none when the listing has to answer.
    async fn single_object_probe(&self) -> Result<Option<ListObjectsInfo>> {
        match self.pools.get_object_info(self.ctx, self.args.bucket, self.args.prefix, ObjectOptions { no_lock: true, ..Default::default() }).await {
            Ok(obj_info) => {
                let mut page = ListObjectsInfo::default();
                if !self.expired_by_ilm(&obj_info).await {
                    page.objects.push(obj_info);
                }
                Ok(Some(page))
            }
            Err(err) if is_err_bucket_not_found(&err) => Err(err),
            Err(_) if context_canceled(self.ctx) => Err(anyhow::Error::from(s3lite_ctx::CtxError::Canceled)),
            Err(_) => Ok(None),
        }
    }

// Whether ILM expires the object, which then is skipped; the expiry is queued.
    async fn expired_by_ilm(&self, obj_info: &ObjectInfo) -> bool {
        let Some(lifecycle) = &self.options.lifecycle else {
            return false;
        };
        let event = eval_action_from_lifecycle(self.ctx, (**lifecycle).clone(), self.options.retention.clone(), self.options.replication.config.as_ref(), obj_info.clone()).await;
        if !event.action.delete() {
            return false;
        }
        if let Some(expiry_state) = self.pools.deps.ilm.expiry_state_now() {
            expiry_state.enqueue_by_days(obj_info.clone(), event.clone(), LC_EVENT_SRC_S3_LIST_OBJECTS);
        }
        // Skip entry if ILM action was DeleteVersionAction or DeleteAction
        !event.action.delete_restored()
    }

// One page of the listing, of at most limit_to entries.
    async fn list_page(&self, options: ListPathOptions, limit_to: i32) -> Result<ListObjectsInfo> {
        let ListObjectsArgs { bucket, prefix, delimiter, .. } = self.args;
        let mut options = options;
        let (mut merged, err) = self.pools.engine().list_path(self.ctx, &mut options).await;
        let listed_all = err.is_none();
        if let Some(err) = err
            && !s3lite_errkit::is_stream_end(&err)
        {
            if !is_err_bucket_not_found(&err) {
                storage_log_once_if(self.ctx, Some(&err), &format!("erasure-list-objects-path-{bucket}"), &[]);
            }
            return Err(to_object_err(err, &[bucket]));
        }
        merged.forward_past(&options.marker);
        // defer merged.truncate(0) // Release when returning

        if context_canceled(self.ctx) {
            merged.truncate(0);
            return Err(anyhow::Error::from(s3lite_ctx::CtxError::Canceled));
        }

        // Default is recursive, if delimiter is set then list non recursive.
        let mut entries = merged.file_infos(&ListScope { host: &*self.pools.deps.metacache.host, bucket, prefix, delimiter }).await;
        let mut page = ListObjectsInfo { is_truncated: listed_all && !entries.is_empty(), ..Default::default() };
        if truncate_to(&mut entries, limit_to) {
            page.is_truncated = true;
        }
        (page.objects, page.prefixes) = split_listing(delimiter, &entries);
        if page.is_truncated {
            page.next_marker = next_list_marker(&entries[entries.len() - 1], &merged.last_skipped_entry, &options);
        }
        merged.truncate(0);
        Ok(page)
    }
}
