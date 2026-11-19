//! The peer calls of a node (locks, metrics, service signals, tier statistics, the metacache) over a real grid: two grid managers
//! in one process dial each other over loopback, the "peer" answers with canned values and the client of the product asks it.
#![recursion_limit = "512"]
mod bed;
mod calls;
