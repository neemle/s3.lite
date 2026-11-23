
/// Decision is an enum type representing the decision made by the policy for the given arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    NoDecision,
    AllowDecision,
    DenyDecision,
}
