use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::internal::logger;
use crate::iam_object_store::iam_object_store::IAMObjectStore;
use crate::iam_object_store::constants::MAX_IAM_LOAD_OP_TIME;
use crate::iam_object_store::config_item_lister::ConfigItemLister;

pub fn new_iam_object_store(obj_api: Option<Arc<dyn ObjectLayer>>, users_sys_type: UsersSysType, auth: AuthCtx<'static>) -> IAMObjectStore {
    let mut cache = new_iam_cache();
    let index = Arc::new(IamRevisionIndex::default());
    // store.revisions = &store.index
    cache.revisions = Some(index.clone());
    
    IAMObjectStore {
        iam_cache: Arc::new(parking_lot::RwLock::new(cache)),
        index: index,
        obj_api: obj_api,
        slow_load_after: s3lite_kernel::pkg::env::get_value("_S3LITE_IAM_SLOW_LOAD_AFTER_MS", "").parse().map_or(MAX_IAM_LOAD_OP_TIME, Duration::from_millis),
        users_sys_type: users_sys_type,
        auth,
    }
}

// iamConfigNameUnstorable identifies valid keys with an ASCII component that
// cannot be stored. Normalized LDAP DNs escape non-ASCII bytes. Byte length
// alone is insufficient for Unicode filenames, and a
// total-path limit can make an existing record unreadable after a move.
//
// The drives must not be asked about such a key: on an erasure set each one
// fails with its own ENAMETOOLONG path error, the errors never agree, and the
// object layer reports a read or write quorum failure instead of the length.
pub fn iam_config_name_unstorable(obj_path: &str, sys_dirs: &SysDirs) -> bool {
    if check_bucket_and_object_names(&Ctx::background(), sys_dirs, sys_dirs.meta(), obj_path).is_err() {
        return false;
    }
    for component in obj_path.split(SLASH_SEPARATOR) { // strings.SplitSeq
        if component.len() > 255 && component.chars().count() == component.len() {
            return true;
        }
    }
    false
}

// A config record that is not there reads as the absence of the identity or policy it would hold; any other error stays.
pub fn absent_as(err: Error, absent: IamError) -> Error {
    if s3lite_errkit::has(&err, &ConfigError::NotFound) {
        return anyhow::Error::new(absent);
    }
    err
}

// An identity whose parent was revoked or deleted meanwhile is not there for the readers; any other error stays.
pub fn absent_when_stale(err: Error) -> Error {
    if s3lite_errkit::has(&err, &IamRevisionError::StaleUpdate) {
        return anyhow::Error::new(IamError::NoSuchUser);
    }
    err
}

// The config prefix below which the users of a type are stored.
pub fn iam_users_prefix(user_type: IAMUserType) -> &'static str {
    if user_type == SVC_USER {
        IAM_CONFIG_SERVICE_ACCOUNTS_PREFIX
    } else if user_type == STS_USER {
        IAM_CONFIG_STS_PREFIX
    } else {
        IAM_CONFIG_USERS_PREFIX
    }
}

// The config prefix below which the policy mappings of a user type, or of the groups, are stored.
pub fn policy_db_prefix(user_type: IAMUserType, is_group: bool) -> &'static str {
    if is_group {
        IAM_CONFIG_POLICY_DB_GROUPS_PREFIX
    } else if user_type == SVC_USER {
        IAM_CONFIG_POLICY_DB_SERVICE_ACCOUNTS_PREFIX
    } else if user_type == STS_USER {
        IAM_CONFIG_POLICY_DBSTS_USERS_PREFIX
    } else {
        IAM_CONFIG_POLICY_DB_USERS_PREFIX
    }
}

pub fn find_second_index(text: &str, substr: &str) -> isize {
    let Some(first) = text.find(substr) else { return -1 };
    let Some(second) = text[first + 1..].find(substr) else {
        return -1;
    };
    (first + second + 1) as isize
}

// splitPath splits a path into a top-level directory and a child item. The
// parent directory retains the trailing slash.
pub fn split_path(text: &str, second_index: bool) -> (String, String) {
    let i: isize;
    if second_index {
        i = find_second_index(text, "/");
    } else {
        i = match text.find('/') { Some(i) => i as isize, None => -1 };
    }
    if i == -1 {
        return (text.to_string(), String::new());
    }
    // Include the trailing slash in the parent directory.
    let i = i as usize;
    (text[..i + 1].to_string(), text[i + 1..].to_string())
}

// Logs a load phase that took longer than the slow-load threshold; `describe` gets the seconds it took.
pub(super) fn log_if_slow(threshold: Duration, started: std::time::Instant, describe: impl FnOnce(f64) -> String) {
    let took = started.elapsed();
    if took > threshold {
        logger::info(&describe(took.as_secs_f64()), &[]);
    }
}

// The name a record is stored under, without its `.json` suffix.
pub(super) fn record_name(item: &str) -> String {
    item.strip_suffix(".json").unwrap_or(item).to_string()
}

// Lists objects in the sysMetaBucket at the given path prefix. All returned
// items have the pathPrefix removed from their names.
pub fn list_iam_config_items(ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, path_prefix: &str) -> tokio::sync::mpsc::Receiver<ItemOrErr<String>> {
    let (sender, receiver) = tokio::sync::mpsc::channel::<ItemOrErr<String>>(1);
    let lister = ConfigItemLister { ctx: ctx.clone(), obj_api, path_prefix: path_prefix.to_string(), sender };
    tokio::spawn(lister.run());
    receiver
}

#[cfg(test)]
#[path = "iam_config_tests.rs"]
mod iam_config_tests;
