use crate::bucket_replication::replication_worker_operation::ReplicationWorkerOperation;

pub(super) type WorkerSender = tokio::sync::mpsc::Sender<Box<dyn ReplicationWorkerOperation>>;
