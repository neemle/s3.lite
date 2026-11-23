use std::collections::HashMap;

// The uid index of the lock table: which resources each uid holds an entry on. The table methods keep it in step with
// the holders (an entry is added with its holder and goes with it), so an index entry always names a held resource.
#[derive(Default)]
pub struct UidIndex {
    pub resources_by_uid: HashMap<String, Vec<String>>,
}

impl UidIndex {
pub fn with_capacity(capacity: usize) -> Self {
        Self { resources_by_uid: HashMap::with_capacity(capacity) }
    }

pub fn add(&mut self, uid: &str, resource: &str) {
        self.resources_by_uid.entry(uid.to_string()).or_default().push(resource.to_string());
    }

// The uid no longer holds the resource (nothing to do when it never did).
    pub fn remove(&mut self, uid: &str, resource: &str) {
        let resources = self.resources_by_uid.entry(uid.to_string()).or_default();
        resources.retain(|held| held != resource);
        if resources.is_empty() {
            self.resources_by_uid.remove(uid);
        }
    }

pub fn resources_of(&self, uid: &str) -> Option<&Vec<String>> {
        self.resources_by_uid.get(uid)
    }

pub fn take(&mut self, uid: &str) -> Option<Vec<String>> {
        self.resources_by_uid.remove(uid)
    }
}
