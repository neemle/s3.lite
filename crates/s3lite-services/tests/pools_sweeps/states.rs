//! The scenarios of the object layer on drives that a crash or a failing disk left in a state: every scenario runs once on each
//! state, and with the k-th call of the operations that touch the metadata failing, for every k.
use crate::fixture::{BUCKET, Cluster, DRIVES};
use crate::scenarios::{self, set_up};
use s3lite_testkit::drive_faults::Op;
use s3lite_testkit::drive_states::{Damage, Drives};
use futures::future::BoxFuture;

/// What is done to the drives of every pool: the damage and the drives of the pool it is done to.
type Plan = &'static [(Damage, &'static [usize])];

pub(crate) const STATES: [(&str, Plan); 11] = [
    ("a cut xl.meta on one drive", &[(Damage::CutMeta, &[0])]),
    ("garbage on two drives", &[(Damage::GarbleMeta, &[0, 1])]),
    ("trailing bytes on one drive", &[(Damage::AppendToMeta, &[0])]),
    ("no xl.meta on one drive", &[(Damage::RemoveMeta, &[0])]),
    ("the object on three drives only gone", &[(Damage::RemoveEntry, &[0, 1, 2])]),
    ("the object gone from two drives", &[(Damage::RemoveEntry, &[0, 1])]),
    ("no parts on one drive", &[(Damage::RemoveParts, &[0])]),
    ("bitrot on two drives", &[(Damage::FlipPartBytes, &[0, 1])]),
    ("parts cut on one drive", &[(Damage::CutParts, &[0])]),
    ("garbage on every drive", &[(Damage::GarbleMeta, &[0, 1, 2, 3])]),
    ("a mix of damages", &[(Damage::CutMeta, &[0]), (Damage::RemoveEntry, &[1]), (Damage::FlipPartBytes, &[2])]),
];

/// The operations whose failure matters on top of a damaged state: those that read and write the metadata.
const SWEPT: [Op; 5] = [Op::ReadXl, Op::ReadVersion, Op::RenameData, Op::WriteMetadata, Op::DeleteVersion];

/// The state that the plan makes on the drives of every pool of the cluster.
fn apply(cluster: &Cluster, plan: Plan) {
    let drives = Drives::of(&cluster.drive_paths());
    for pool in 0..drives.len() / DRIVES {
        let pool_drives = drives.slice(pool * DRIVES, DRIVES);
        for (damage, which) in plan {
            pool_drives.damage_all(*damage, which, BUCKET);
        }
    }
}

pub(crate) async fn prepared(cluster: &Cluster, plan: Plan) {
    set_up(cluster).await;
    apply(cluster, plan);
}

type Scenario = for<'a> fn(&'a Cluster) -> BoxFuture<'a, ()>;

async fn on_every_state(tag: &str, scenario: Scenario) {
    let cluster = Cluster::start(tag, 2).await;
    for (name, plan) in STATES {
        prepared(&cluster, plan).await;
        scenario(&cluster).await;
        for op in SWEPT {
            let runs = cluster.faults.sweep_calls(op, || prepared(&cluster, plan), || scenario(&cluster)).await.len();
            eprintln!("{tag}: {name}: {op:?}: {runs} failing calls");
        }
    }
}

macro_rules! on_states {
    ($name:ident, $scenario:path) => {
        #[tokio::test(flavor = "multi_thread")]
        async fn $name() {
            on_every_state(stringify!($name), |cluster| Box::pin($scenario(cluster))).await;
        }
    };
}

on_states!(writes_on_damaged_drives, scenarios::writes);
on_states!(reads_on_damaged_drives, scenarios::reads);
on_states!(data_reads_on_damaged_drives, scenarios::data_reads);
on_states!(deletes_on_damaged_drives, scenarios::deletes);
on_states!(bulk_deletes_on_damaged_drives, scenarios::bulk_deletes);
on_states!(listings_on_damaged_drives, scenarios::listings);
on_states!(uploads_on_damaged_drives, scenarios::uploads);
on_states!(completed_uploads_on_damaged_drives, scenarios::completed_uploads);
on_states!(tagging_on_damaged_drives, scenarios::tagging);
on_states!(healing_on_damaged_drives, scenarios::healing);
on_states!(buckets_on_damaged_drives, scenarios::buckets);
on_states!(tier_history_on_damaged_drives, scenarios::tier_history);
on_states!(metadata_copies_on_damaged_drives, scenarios::metadata_copies);
on_states!(inputs_on_damaged_drives, scenarios::inputs);
on_states!(walks_on_damaged_drives, scenarios::walks);
