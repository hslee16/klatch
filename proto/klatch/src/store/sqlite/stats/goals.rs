//! The shape of the goals stated in the window (#3070), from the first characters of `goal:` and `part:` messages
//! outside sealed labels. Counts only.

use super::*;
use crate::domain::{GoalShapes, goal_shapes};

/// Enough for `part: #<goal> after #<part>`; the rest of a body is not read.
const HEAD_CHARS: usize = 64;

pub(super) fn shapes(
    conn: &Connection,
    o: &StatsOptions,
    sealed: &HashSet<String>,
) -> Result<GoalShapes> {
    let words: Vec<(String, i64, i64, String, String)> = rows(
        conn,
        &format!(
            "SELECT room,seq,ts,label,substr(body,1,{HEAD_CHARS}) FROM messages \
             WHERE kind IS NOT 'archived' AND (?1 IS NULL OR room=?1) AND ?2>=0 \
             AND (body LIKE 'goal:%' OR body LIKE 'part:%') ORDER BY room,seq"
        ),
        o,
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get::<_, Option<String>>(4)?.unwrap_or_default(),
            ))
        },
    )?;
    let open = words.iter().filter(|w| !sealed.contains(&w.3));
    let lines: Vec<(&str, i64, &str)> = open
        .clone()
        .map(|w| (w.0.as_str(), w.1, w.4.as_str()))
        .collect();
    let since = o.since.unwrap_or(0);
    let recent: HashSet<(&str, i64)> = open
        .filter(|w| w.2 >= since)
        .map(|w| (w.0.as_str(), w.1))
        .collect();
    let (counted, pipeline) = goal_shapes(&lines, |room, seq| recent.contains(&(room, seq)));
    Ok(GoalShapes { counted, pipeline })
}
