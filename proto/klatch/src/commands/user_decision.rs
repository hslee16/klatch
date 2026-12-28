//! The `UserPromptSubmit` side of #3253: record the `D<N>:` lines a prompt opens with, and say what happened.
use klatch::domain::prompt_decisions;
use klatch::gateway::{Decided, Transport};
use serde_json::Value;

/// Lines for the hook's output, or `None` when the prompt carries no decision. No other word of the prompt is read
/// further or kept. A programmatic session (`sdk-*`, which is what `claude -p` is) has its prompt written by a
/// program, so it records nothing.
pub(super) fn capture(
    t: &dyn Transport,
    input: Option<&Value>,
    entry: Option<&str>,
) -> Option<String> {
    if entry.is_some_and(|e| e.starts_with("sdk")) {
        return None;
    }
    let prompt = input?.get("prompt")?.as_str()?;
    let lines: Vec<String> = prompt_decisions(prompt)
        .into_iter()
        .filter_map(|(n, words)| match t.record_user_decision(n, &words) {
            Ok(Decided::In(room)) => Some(format!(
                "[klatch] recorded your user's decision on #{n} in {room}"
            )),
            Ok(Decided::Ambiguous(rooms)) => Some(format!(
                "[klatch] #{n} is an open decision in more than one room ({}); nothing was recorded",
                rooms.join(", ")
            )),
            Ok(Decided::NotOpen) => None,
            // the error can carry the words, so it is not shown
            Err(_) => Some(format!("[klatch] could not record the decision on #{n}")),
        })
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}
