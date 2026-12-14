use s3lite_ctx::Ctx;
use s3lite_iam_store::IAMObjectStore;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::{MappedPolicy, REG_USER, get_mapped_policy_path};
use s3lite_iam_store::internal::kms;

async fn store_mapping(store: &IAMObjectStore, ctx: &Ctx, name: &str, deleted: bool) {
    let mapping = MappedPolicy {
        version: 1,
        policies: if deleted { String::new() } else { "audit".to_owned() },
        deleted,
        updated_at: Timestamp::from_secs_nanos(1_700_000_000, 0),
    };
    let path = get_mapped_policy_path(name, REG_USER, false);
    store.save_iam_config(ctx, &mapping, &path, Vec::new()).await.unwrap();
}

mod rows_concurrent_tests;
mod object_backed_tests;
