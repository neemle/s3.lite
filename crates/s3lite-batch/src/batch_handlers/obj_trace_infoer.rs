use crate::{ObjectInfo, ObjectToDelete};

pub trait ObjTraceInfoer {
    fn trace_obj_name(&self) -> String;
    fn trace_version_id(&self) -> String;
}

// TraceObjName returns name of object being traced
// TraceVersionID returns version-id of object being traced
impl ObjTraceInfoer for ObjectToDelete {
    fn trace_obj_name(&self) -> String {
        self.object_name.clone()
    }

    fn trace_version_id(&self) -> String {
        self.version_id.clone()
    }
}

// TraceObjName returns name of object being traced
// TraceVersionID returns version-id of object being traced
impl ObjTraceInfoer for ObjectInfo {
    fn trace_obj_name(&self) -> String {
        self.name.clone()
    }

    fn trace_version_id(&self) -> String {
        self.version_id.clone()
    }
}
#[cfg(test)]
#[path = "obj_trace_infoer_tests.rs"]
mod obj_trace_infoer_tests;
