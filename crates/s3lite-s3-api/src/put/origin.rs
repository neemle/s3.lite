use s3lite_services::internal::event;

/// The API a write answers as: the name the request log and the audit record carry, and the event it announces.
#[derive(Clone, Copy)]
pub(crate) struct Origin {
    pub api: &'static str,
    pub event: event::Name,
}

impl Origin {
pub(crate) const PUT: Origin = Origin { api: "PutObject", event: event::OBJECT_CREATED_PUT };

/// A browser form upload: the same write, announced as ObjectCreated:Post.
    pub(crate) const POST: Origin = Origin { api: "PostPolicyBucket", event: event::OBJECT_CREATED_POST };
}
