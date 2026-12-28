//! The hosted judge and the two-stage cascade (#53, #928), moved out of the `klatch` library (#3262): no shipped binary
//! linked them, and the judge evaluation here is their one user. The rules screen, the `Judge` trait and the opt-in
//! Claude judge of `klatch judge run` stay in `klatch`.

mod cascade_judge;
mod hosted_judge;

pub use cascade_judge::*;
pub use hosted_judge::{HostedConfig, HostedJudge, HostedTransport};
