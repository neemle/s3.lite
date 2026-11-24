//! The administration of the pools that the other tests of this binary leave: the calls through the engine, the rebalance that is
//! stopped or refused, and the paths of the decommission, the heal and the purge of all versions that end in an error.
mod decom_calls;
mod delete_all_calls;
mod engine_rebalance;
mod heal_set_calls;
mod heal_calls;
mod moves_calls;
mod races;
mod spoiled;
mod purge_races;
mod restored;
mod heal_paths;
mod cancels;
mod spawn_paths;
