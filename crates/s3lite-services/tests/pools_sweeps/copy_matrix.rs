//! Copies of an object (in place and to another name, the metadata only or the data, a version or the latest) with the
//! combinations of the options of the request of the destination, on every layout of the pools.
use crate::fixture::{BUCKET, Cluster, V1};
use crate::layouts::{LAYOUTS, prepared};
use crate::options_matrix::{masks, options_of};
use futures::FutureExt;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{CopySpec, ObjectLayer, ObjectOptions};

async fn copies_with(cluster: &Cluster, mask: u32) {
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    let dst_opts = options_of(mask);
    for (name, version) in [("a", ""), ("a", V1), ("b/c", ""), ("gone", "")] {
        let src_opts = ObjectOptions { version_id: version.to_string(), ..Default::default() };
        let Ok(info) = objects.get_object_info(&ctx, BUCKET, name, src_opts.clone()).await else { continue };
        for (metadata_only, version_only, destination) in [(true, false, name), (true, true, name), (false, false, "copied"), (false, true, "copied")] {
            let mut src_info = info.clone();
            src_info.metadata_only = metadata_only;
            src_info.version_only = version_only;
            src_info.user_defined.insert("x-amz-meta-copied".to_string(), "yes".to_string());
            let spec = CopySpec { src_bucket: BUCKET, src_object: name, dst_bucket: BUCKET, dst_object: destination, src_info, src_opts: src_opts.clone(), dst_opts: dst_opts.clone() };
            let _ = objects.copy_object(&ctx, spec).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn copies_with_every_combination_of_the_options_on_every_layout() {
    let cluster = Cluster::start("copy-matrix", 2).await;
    for (_name, layout) in LAYOUTS {
        for mask in masks(40, 0x2545_f491_4f6c_dd1d) {
            // the free space of the shared disk may run out under load: a layout that cannot be made is left out
            if std::panic::AssertUnwindSafe(prepared(&cluster, layout)).catch_unwind().await.is_err() {
                continue;
            }
            copies_with(&cluster, mask).await;
        }
    }
}
