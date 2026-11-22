//! Items lowered out of `cmd/namespace_lock/part_02_impl_rw_locker_local_lock_instance` so that the crates form a DAG (services split, phase A).



// TODO(port): runtime.Caller(n)/FuncForPC have no direct equivalent; reports the immediate
// caller's file:line via #[track_caller] and leaves the function name empty.
#[track_caller]
pub fn get_source(_n: usize) -> String {
    let loc = std::panic::Location::caller();
    let func_name = "";
    let filename = std::path::Path::new(loc.file())
        .file_name()
        .map_or_else(|| "<unknown>".to_string(), |f| f.to_string_lossy().to_string());
    let line_num = loc.line();

    format!("[{filename}:{line_num}:{func_name}()]")
}
