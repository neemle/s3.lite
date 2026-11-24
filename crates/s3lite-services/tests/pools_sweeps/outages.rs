//! The scenarios of the object layer with the drives of the node (all of them, or those of one pool) lost for good from the
//! n-th call of one kind on, or lost for four calls and back: the failures that the single-call sweeps cannot make, because
//! a quorum survives one failing drive but not the loss of the pool.
use crate::fixture::{Cluster, DRIVES};
use crate::scenarios::*;
use s3lite_testkit::drive_faults::Op;

const ALL_OPS: [Op; 20] = [
    Op::AppendFile, Op::CheckParts, Op::CreateFile, Op::Delete, Op::DeleteBulk, Op::DeleteVersion, Op::DiskInfo, Op::ListDir, Op::ReadAll, Op::ReadFile,
    Op::ReadFileStream, Op::ReadVersion, Op::ReadXl, Op::RenameData, Op::RenameFile, Op::UpdateMetadata, Op::WalkDir, Op::WriteAll, Op::WriteMetadata, Op::CheckPartsCorrupt,
];

macro_rules! outage {
    ($name:ident, $scenario:ident) => {
        #[tokio::test(flavor = "multi_thread")]
        async fn $name() {
            let cluster = Cluster::start(stringify!($name), 2).await;
            let mut runs = 0;
            for op in ALL_OPS {
                runs += cluster.faults.sweep_loss(op, None, None, 1, || set_up(&cluster), || $scenario(&cluster)).await.len();
                runs += cluster.faults.sweep_loss(op, Some(DRIVES..2 * DRIVES), None, 2, || set_up(&cluster), || $scenario(&cluster)).await.len();
                runs += cluster.faults.sweep_loss(op, Some(0..DRIVES), None, 2, || set_up(&cluster), || $scenario(&cluster)).await.len();
                runs += cluster.faults.sweep_loss(op, None, Some(DRIVES), 1, || set_up(&cluster), || $scenario(&cluster)).await.len();
            }
            eprintln!("{}: {runs} losses of the drives swept", stringify!($name));
        }
    };
}

outage!(writes_survive_the_loss_of_the_drives, writes);
outage!(reads_survive_the_loss_of_the_drives, reads);
outage!(data_reads_survive_the_loss_of_the_drives, data_reads);
outage!(tagging_survives_the_loss_of_the_drives, tagging);
outage!(bulk_deletes_survive_the_loss_of_the_drives, bulk_deletes);
outage!(deletes_survive_the_loss_of_the_drives, deletes);
outage!(listings_survive_the_loss_of_the_drives, listings);
outage!(uploads_survive_the_loss_of_the_drives, uploads);
outage!(completed_uploads_survive_the_loss_of_the_drives, completed_uploads);
outage!(foreign_uploads_survive_the_loss_of_the_drives, foreign_uploads);
outage!(tier_history_survives_the_loss_of_the_drives, tier_history);
outage!(metadata_copies_survive_the_loss_of_the_drives, metadata_copies);
outage!(inputs_survive_the_loss_of_the_drives, inputs);
outage!(walks_survive_the_loss_of_the_drives, walks);
outage!(healing_survives_the_loss_of_the_drives, healing);
outage!(buckets_survive_the_loss_of_the_drives, buckets);
