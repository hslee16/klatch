//! The wire `find` (#2853): the lines `klatch find` prints, for the connection's member, with the text bounded on the way
//! in and the lines on the way out. No parameter names a member.

use crate::domain::budget::{FIND_MAX_BYTES, FIND_MAX_SHOWN, FIND_MAX_TEXT_BYTES};
use crate::domain::{Error, Principal, answered_line, cut_to, fit_prefix};
use crate::gateway::Gateway;
use crate::store::Store;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FindParams {
    room: String,
    text: String,
}

/// `{matches, more, searched}`, and `from` when older messages were not searched.
pub(crate) fn find<S: Store>(
    g: &Gateway<S>,
    who: &Principal,
    p: &FindParams,
) -> Result<Value, Error> {
    if p.text.trim().is_empty() || p.text.len() > FIND_MAX_TEXT_BYTES {
        return Err(Error::Invalid(format!(
            "find takes a text of 1 to {FIND_MAX_TEXT_BYTES} bytes"
        )));
    }
    let found = g.find_answered_in(who, &p.room, &p.text)?;
    let mut lines: Vec<String> = found
        .matches
        .iter()
        .take(FIND_MAX_SHOWN)
        .map(|a| {
            let line = answered_line(a);
            let marker = |n: usize| {
                format!(
                    " [cut, {n} more bytes; history since {} and since {} returns all of it]",
                    a.seq - 1,
                    a.answer_seq - 1
                )
            };
            // half the budget for one line, so that escaping it as JSON still fits
            cut_to(&line, FIND_MAX_BYTES / 2 - 2, marker)
        })
        .collect();
    let sizes: Vec<usize> = lines.iter().map(|l| json!(l).to_string().len()).collect();
    lines.truncate(fit_prefix(&sizes, FIND_MAX_SHOWN, FIND_MAX_BYTES));
    let mut v = json!({
        "more": found.matches.len() - lines.len(),
        "searched": found.searched,
        "matches": lines,
    });
    if let Some(seq) = found.from {
        v["from"] = json!(seq);
    }
    Ok(v)
}
