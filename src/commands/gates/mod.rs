//! Verification gates: `test`, `check`, `build`, `verify`, `commit-gate`,
//! `release`.

pub mod build;
pub mod check;
pub mod commit;
pub mod release;
pub mod shared;
pub mod test;
pub mod verify;

pub use build::build;
pub use check::check;
pub use commit::commit_gate;
pub use release::release;
pub use test::test;
pub use verify::verify;
