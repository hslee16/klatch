//! The tests of the command line, the stdio channel and the source layout, in one test binary (#2945: cargo links one
//! binary per target, so each file here is a module). Only `channel_stdio` changes this process's environment; a test
//! added here that reads or changes it takes that lock or gets its own file in `tests/`.

#[path = "../../../klatch/tests/common/orphan_guard.rs"]
mod orphan_guard;

mod channel_check;
mod channel_stdio;
mod cli;
mod files_stay_split;
