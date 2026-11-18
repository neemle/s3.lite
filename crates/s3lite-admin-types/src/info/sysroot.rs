//! Root of the pseudo file systems the node collectors read (`/proc`, `/sys`, `/etc`, `/run`). Production code reads the
//! real paths; unit tests point the collectors at a fixture directory (per thread, so tests run in parallel).

#[cfg(not(test))]
pub(super) fn sys_path(path: &str) -> String {
    path.to_string()
}

#[cfg(test)]
thread_local! {
    static ROOT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Maps an absolute path into the fixture root of this thread; paths that already live there stay as they are.
#[cfg(test)]
pub(super) fn sys_path(path: &str) -> String {
    ROOT.with(|stored_root| match stored_root.borrow().as_deref() {
        Some(root) if !path.starts_with(root) => format!("{root}{path}"),
        _ => path.to_string(),
    })
}

/// Reads below `root` (a directory) on this thread until the guard is dropped.
#[cfg(test)]
pub(super) struct RootGuard;

#[cfg(test)]
pub(super) fn use_root(root: &std::path::Path) -> RootGuard {
    ROOT.with(|stored_root| *stored_root.borrow_mut() = Some(root.to_string_lossy().to_string()));
    RootGuard
}

#[cfg(test)]
impl Drop for RootGuard {
    fn drop(&mut self) {
        ROOT.with(|stored_root| *stored_root.borrow_mut() = None);
    }
}

/// A fixture tree below the system temp dir that the collectors of this thread read instead of the real system.
#[cfg(test)]
pub(super) struct Fixture {
    pub root: std::path::PathBuf,
    _guard: RootGuard,
}

#[cfg(test)]
impl Fixture {
    pub fn new(name: &str) -> Fixture {
        let root = std::env::temp_dir().join(format!("s3lite-admin-types-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Fixture { _guard: use_root(&root), root }
    }

    /// Writes `content` to `rel` (an absolute-looking path such as `/proc/cpuinfo`), creating the directories.
    pub fn write(&self, rel: &str, content: &str) -> &Fixture {
        let path = self.root.join(rel.trim_start_matches('/'));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
        self
    }

    pub fn mkdir(&self, rel: &str) -> &Fixture {
        std::fs::create_dir_all(self.root.join(rel.trim_start_matches('/'))).unwrap();
        self
    }

    pub fn remove(&self, rel: &str) -> &Fixture {
        let path = self.root.join(rel.trim_start_matches('/'));
        let _ = std::fs::remove_file(&path).or_else(|_| std::fs::remove_dir_all(&path));
        self
    }
}

#[cfg(test)]
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Runs a future of a collector to completion on this thread (the fixture root is thread local).
#[cfg(test)]
pub(super) fn block_on<T>(f: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(f)
}
