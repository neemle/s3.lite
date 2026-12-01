//! Direct tests of signing methods and JSON Web Key decoding.
// Assertion tables count every `assert!` as a branch for the complexity lint; the tests are long on purpose.
#![expect(
    clippy::cognitive_complexity,
    clippy::too_many_lines,
    clippy::excessive_nesting,
    reason = "test tables"
)]

pub(crate) mod jwt_algs;
pub(crate) mod jwks;
