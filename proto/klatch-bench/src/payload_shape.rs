//! What a `PreToolUse` hook input looks like on disk and on the pipe (#2560): how many bytes it is, in what order its
//! top-level keys come, and how large Claude Code transcripts say tool inputs get. Measurement only: nothing here
//! changes what klatch allows, and nothing of a payload's text is kept or printed, only sizes and key names.

use serde_json::Value;

/// The top-level keys of one JSON object in the order they were written, each with the byte length of its value
/// (the text between the colon and the comma, without surrounding spaces). An input that is not an object, or is cut,
/// gives the keys whose value was whole.
pub fn key_order(bytes: &[u8]) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let mut i = skip_ws(bytes, 0);
    if bytes.get(i) != Some(&b'{') {
        return out;
    }
    i += 1;
    loop {
        i = skip_ws(bytes, i);
        if bytes.get(i) != Some(&b'"') {
            return out;
        }
        let Some(key_end) = string_end(bytes, i) else {
            return out;
        };
        let Ok(key) = serde_json::from_slice::<String>(&bytes[i..key_end]) else {
            return out;
        };
        i = skip_ws(bytes, key_end);
        if bytes.get(i) != Some(&b':') {
            return out;
        }
        i = skip_ws(bytes, i + 1);
        let Some(end) = value_end(bytes, i) else {
            return out;
        };
        out.push((key, end - i));
        i = skip_ws(bytes, end);
        match bytes.get(i) {
            Some(b',') => i += 1,
            _ => return out,
        }
    }
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while b.get(i).is_some_and(u8::is_ascii_whitespace) {
        i += 1;
    }
    i
}

/// The index just past the string that starts at `i` (a quote), or None when it is cut.
fn string_end(b: &[u8], mut i: usize) -> Option<usize> {
    i += 1;
    while let Some(&c) = b.get(i) {
        match c {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

/// The index just past the value that starts at `i`, or None when it is cut or empty.
fn value_end(b: &[u8], mut i: usize) -> Option<usize> {
    match b.get(i)? {
        b'"' => string_end(b, i),
        b'{' | b'[' => {
            let mut depth = 0usize;
            while let Some(&c) = b.get(i) {
                match c {
                    b'"' => {
                        i = string_end(b, i)?;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(i + 1);
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            None
        }
        _ => {
            let n = b[i..]
                .iter()
                .position(|c| matches!(c, b',' | b'}' | b']') || c.is_ascii_whitespace());
            Some(i + n?)
        }
    }
}

/// Whether, among the top-level keys written before `key`, one has a value larger than `limit` bytes: a reader that
/// must cut the input at `limit` bytes would then not reach `key`. None when `key` is not there.
pub fn bigger_before(order: &[(String, usize)], key: &str, limit: usize) -> Option<bool> {
    let at = order.iter().position(|(k, _)| k == key)?;
    Some(order[..at].iter().any(|(_, size)| *size > limit))
}

/// The byte length of the `input` object of each `tool_use` block in one transcript line, with the tool's name.
pub fn tool_use_sizes(line: &str) -> Vec<(String, usize)> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    let Some(blocks) = v.pointer("/message/content").and_then(Value::as_array) else {
        return Vec::new();
    };
    blocks
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"))
        .map(|b| {
            let name = b.get("name").and_then(Value::as_str).unwrap_or("?");
            let size = b.get("input").map_or(0, |i| i.to_string().len());
            (name.to_string(), size)
        })
        .collect()
}

/// The nearest-rank percentile (`p` in 0..=100) of a list of sizes; 0 for an empty list.
pub fn percentile(sizes: &mut [usize], p: usize) -> usize {
    if sizes.is_empty() {
        return 0;
    }
    sizes.sort_unstable();
    let rank = (p * sizes.len()).div_ceil(100).clamp(1, sizes.len());
    sizes[rank - 1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_come_back_in_written_order_with_their_value_sizes() {
        let text = br#"{"session_id":"s-1","tool_input":{"a":1},"agent_id":"a-1"}"#;
        let order = key_order(text);
        let names: Vec<&str> = order.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(names, ["session_id", "tool_input", "agent_id"]);
        assert_eq!(order[0].1, r#""s-1""#.len());
        assert_eq!(order[1].1, r#"{"a":1}"#.len());
    }

    #[test]
    fn a_key_inside_a_nested_value_is_not_top_level() {
        let order = key_order(br#"{"tool_input":{"agent_id":"x"}}"#);
        assert_eq!(order.len(), 1);
    }

    #[test]
    fn not_json_has_no_keys() {
        assert!(key_order(b"nope").is_empty());
        assert!(key_order(b"[1]").is_empty());
    }

    #[test]
    fn a_big_value_before_a_key_is_told_and_a_big_value_after_it_is_not() {
        let late = br#"{"agent_id":"a","tool_input":{"c":"0123456789"}}"#;
        let early = br#"{"tool_input":{"c":"0123456789"},"agent_id":"a"}"#;
        assert_eq!(bigger_before(&key_order(late), "agent_id", 5), Some(false));
        assert_eq!(bigger_before(&key_order(early), "agent_id", 5), Some(true));
        assert_eq!(bigger_before(&key_order(late), "absent", 5), None);
    }

    #[test]
    fn tool_use_input_sizes_are_read_from_a_transcript_line() {
        let line = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"hi"},{"type":"tool_use","name":"Write","input":{"file_path":"/a","content":"xyz"}}]}}"#;
        let got = tool_use_sizes(line);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, "Write");
        assert_eq!(got[0].1, r#"{"file_path":"/a","content":"xyz"}"#.len());
        assert!(tool_use_sizes("not json").is_empty());
        assert!(tool_use_sizes(r#"{"type":"user","message":{"content":"x"}}"#).is_empty());
    }

    #[test]
    fn percentiles_use_the_nearest_rank() {
        let mut v = vec![5, 1, 4, 2, 3];
        assert_eq!(percentile(&mut v, 50), 3);
        assert_eq!(percentile(&mut v, 100), 5);
        assert_eq!(percentile(&mut v, 0), 1);
        assert_eq!(percentile(&mut [], 90), 0);
    }
}
