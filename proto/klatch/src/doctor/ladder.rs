//! Which rung of the wake ladder a session is on (#3251): the channel, else the inbox wake, else the hooks alone.

use super::{Report, Status};
use klatch::harness::PsTable;

/// The one line, from what the settings install and, inside a Claude Code session, whether it has the channel.
pub(super) fn line(hooks: Option<bool>, channel: bool) -> &'static str {
    match (channel, hooks) {
        (true, _) => "wake ladder: channel (an idle session is woken by the klatch channel)",
        (false, Some(true)) => {
            "wake ladder: inbox wake (an idle session is woken through its own inbox socket)"
        }
        (false, Some(false)) => {
            "wake ladder: hooks only (mail is seen at the next prompt or tool call; an idle session is not woken)"
        }
        (false, None) => {
            "wake ladder: none (no klatch hooks or channel: mail is seen only by `klatch read`, `wait` or MCP)"
        }
    }
}

/// `hooks` is `None` with no klatch hooks installed, else whether the inbox wake is among them.
pub(super) fn report(r: &mut Report, hooks: Option<bool>, this_machine: bool) {
    r.add(Status::Ok, line(hooks, this_machine && has_channel()), None);
}

fn has_channel() -> bool {
    let Ok(found) = klatch::member::discover_session() else {
        return false;
    };
    let Some((registry, domain)) = klatch::member::registry_and_domain() else {
        return false;
    };
    let live = klatch::harness::list(&registry, &PsTable, domain).live;
    let Some(rec) = live.iter().find(|rec| rec.session_id == found.session_id) else {
        return false;
    };
    klatch::harness::channel_flag::read_table()
        .is_some_and(|table| klatch::harness::channel_flag::has_channel(&table, rec.pid))
}

#[cfg(test)]
mod tests {
    use super::line;

    #[test]
    fn the_highest_rung_that_is_there_is_named() {
        assert!(line(Some(true), true).contains("ladder: channel"));
        assert!(line(None, true).contains("ladder: channel"));
        assert!(line(Some(true), false).contains("ladder: inbox wake"));
        assert!(line(Some(false), false).contains("ladder: hooks only"));
        assert!(line(None, false).contains("ladder: none"));
    }
}
