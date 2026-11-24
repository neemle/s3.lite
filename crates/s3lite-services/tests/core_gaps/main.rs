//! Corners of the service core that its functions meet when they run inside the services (a function that the services
//! exercise has its coverage in the library as the services link it, so what is missing is told here, not in the unit tests of
//! the crate): requests and objects that are made wrong, a node that is not up, and sources that fail.
mod misc;
mod data_usage;
mod speed_test;
