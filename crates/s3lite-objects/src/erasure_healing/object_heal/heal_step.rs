use crate::erasure_healing::object_heal::heal_exit::HealExit;

pub(super) type HealStep<T> = std::result::Result<T, HealExit>;
