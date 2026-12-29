//! Which running coding-agent session is this process part of? Reads the harness registry and the process
//! table, never connects to anything, never reads a key file and never touches the environment, which holds
//! the session's messaging token (DESIGN section 20 rule 15, RESEARCH-NOTES section 17).
//!
//! This is same-user evidence: anything running as the user can read the registry, so a session found here
//! stays unattributed.

mod ancestry;
mod capability;
pub mod channel_flag;
mod codex_record;
pub mod conformance;
pub mod hooks_pointer;
mod host;
#[cfg(test)]
#[cfg(target_os = "linux")]
mod linux_real;
#[cfg(test)]
mod linux_shaped;
mod liveness;
mod negotiate;
mod own_records;
pub(crate) mod piomp_record;
mod probe;
mod proc_stat;
mod process;
mod ps_snapshot;
mod pstime;
mod record;
mod selftest;
mod sessions;
mod wake_default;

pub use ancestry::{Found, Miss, find_parent, find_session, unregistered_agent_below};
pub use capability::{
    ASYNC_REWAKE_FLOOR, ClaudeProbe, INBOX_WAKE_FLOOR, Support, Version, parse_version,
    probe_bound, probe_claude, probe_claude_version, wake_support, wake_support_cached,
    wake_support_here, wake_support_of,
};
pub use codex_record::{
    CODEX_PROGRAM, CodexRecorded, NotRecorded, OwnRegistry, SessionFacts, codex_registry_dir,
    is_codex, this_uid, verified_session, write_session_record,
};
pub use host::SysHost;
pub use liveness::{Liveness, check, pid_domain_for, this_pid_domain};
pub use negotiate::{
    Admission, Capability, ClaudeCode, Codex, Generic, Harness, HookTrust, Level, Mode, Omp, Pi,
    Requirement, negotiate,
};
pub use piomp_record::{
    NotRecorded as NotRecordedPiOmp, SessionFacts as SessionFactsPiOmp, is_above as piomp_is_above,
    write_session_record as write_piomp_record,
};
pub use probe::{
    Evidence, FileMeta, Host, LAYERS, Probe, ProcRow, Sample, Status, Thresholds, Turn, Verdict,
    parse_turn, probe, probe_recorded,
};
pub use process::{Lookup, ProcInfo, ProcessTable, PsTable};
pub use ps_snapshot::{
    NO_PROCESS_TABLE, PS_CANDIDATES, process_table_notice, process_table_notice_in,
};
pub use pstime::parse_cpu_time;
pub use record::{FsRegistry, Interactive, Record, Registry, parse_record};
pub use selftest::{LayerReport, SelfTest, self_test};
pub use sessions::{Sessions, list};
pub use wake_default::{
    CLAUDE_CODE_BETA, CLAUDE_CODE_CHANNELS, CLAUDE_CODE_CHANNELS_DEFAULT, CODEX as CODEX_WAKE,
    GENERIC as GENERIC_WAKE, WakePath, WakeRow, wake_row,
};
