use crate::cmd::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::internal::config::storageclass;

// stringsHasPrefixFold tests whether the string s begins with prefix ignoring case.
pub fn strings_has_prefix_fold(text: &str, prefix: &str) -> bool {
    // Test match with case first.
    text.len() >= prefix.len()
        && (text.get(0..prefix.len()) == Some(prefix) || text.get(0..prefix.len()).is_some_and(|candidate| candidate.to_lowercase() == prefix.to_lowercase())) // strings.EqualFold
}

// sleepContext sleeps for d duration or until ctx is done.
pub async fn sleep_context(ctx: &Ctx, duration: Duration) -> Result<()> {
    tokio::select! {
        _ = ctx.cancelled() => {
            return Err(anyhow!("context canceled")); // ctx.Err()
        }
        _ = tokio::time::sleep(duration) => {}
    }
    Ok(())
}

pub fn filter_storage_class(life: &LifeState, ctx: &Ctx, text: &str) -> String {
    // Veeam 14.0 and later clients are not compatible with custom storage classes.
    if !(*life.veeam_force_sc).is_empty() && text != storageclass::STANDARD && text != storageclass::RRS && is_veeam_client(ctx) {
        return life.veeam_force_sc.clone();
    }
    text.to_string()
}
