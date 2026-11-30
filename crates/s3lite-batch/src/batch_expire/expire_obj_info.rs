use crate::{ObjTraceInfoer, ObjectInfo};

#[derive(Clone, Default)]
pub struct ExpireObjInfo {
    pub object_info: ObjectInfo,
    pub expire_all: bool,
    pub delete_marker_count: i64,
}

// embedded ObjectInfo
impl std::ops::Deref for ExpireObjInfo {
    type Target = ObjectInfo;
    fn deref(&self) -> &ObjectInfo {
        &self.object_info
    }
}

impl std::ops::DerefMut for ExpireObjInfo {
    fn deref_mut(&mut self) -> &mut ObjectInfo {
        &mut self.object_info
    }
}

impl ObjTraceInfoer for ExpireObjInfo {
    fn trace_obj_name(&self) -> String {
        self.object_info.name.clone()
    }

    fn trace_version_id(&self) -> String {
        self.object_info.version_id.clone()
    }
}
#[cfg(test)]
#[path = "expire_obj_info_tests.rs"]
mod expire_obj_info_tests;
