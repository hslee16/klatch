//! The text and log parsers (#3239): URL passwords that are only references, the one-line text forms, and the two folds
//! of the log, the merge queue and the open pull requests, each against a few lines of reference model.

use hegel::TestCase;
use hegel::generators as gs;
use klatch::domain::{
    Attribution, MAX_AUDIT_TARGET, Message, QueueState, body_flat, credential_kind, flat,
    merge_queue, norm, open_prs, shown,
};

fn pick(tc: &TestCase, n: usize) -> usize {
    tc.draw(gs::integers::<usize>().max_value(n - 1))
}

/// Characters that matter to the text forms: plain, a path separator, line breaks, an escape, hidden and reordering
/// ones, a backslash, emoji and its joiner.
const CHARS: [char; 18] = [
    'a', '/', ' ', '.', '\\', '"', '\n', '\r', '\t', '\u{1b}', '\u{85}', '\u{2028}', '\u{202e}',
    '\u{200b}', '\u{200d}', '\u{a0}', 'ä', '😀',
];

fn text(tc: &TestCase) -> String {
    let picks = tc.draw(gs::vecs(gs::integers::<usize>().max_value(CHARS.len() - 1)).max_size(60));
    let s: String = picks.iter().map(|&i| CHARS[i]).collect();
    // long enough, sometimes, to reach the cut of `shown`
    s.repeat(1 + pick(tc, 4)) + &"/".repeat(pick(tc, 4))
}

fn breaks_a_line(s: &str) -> bool {
    s.chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

#[hegel::test]
fn the_text_forms_stay_on_one_line_and_a_second_pass_changes_nothing(tc: TestCase) {
    let s = text(&tc);
    let flattened = flat(&s);
    assert!(!breaks_a_line(&flattened), "{flattened:?}");
    assert_eq!(flattened.chars().count(), s.chars().count());
    assert_eq!(flat(&flattened), flattened);

    let body = body_flat(&s);
    assert!(!breaks_a_line(&body), "{body:?}");
    assert!(!body.contains(['\u{202e}', '\u{200b}']), "{body:?}");
    assert_eq!(body_flat(&body), body);

    let path = norm(&s);
    assert!(
        path == "/" || (!path.ends_with('/') && s.starts_with(&path)),
        "{path:?} from {s:?}"
    );
    assert_eq!(norm(&path), path);

    let out = shown(&s);
    assert!(out.bytes().all(|b| (0x20..0x7f).contains(&b)), "{out:?}");
    assert!(out.len() <= MAX_AUDIT_TARGET, "{}", out.len());
    if s.len() <= 40 && s.bytes().all(|b| (0x20..0x7f).contains(&b) && b != b'\\') {
        assert_eq!(out, s);
    }
}

/// A made-up password: never a word the rules know as a placeholder.
fn literal(tc: &TestCase) -> String {
    const PART: [char; 8] = ['k', 'z', 'Q', 'W', '4', '9', '7', 'x'];
    let picks = tc.draw(gs::vecs(gs::integers::<usize>().max_value(PART.len() - 1)).max_size(12));
    let tail: String = picks.iter().map(|&i| PART[i]).collect();
    format!("Zq7vK2mX{tail}")
}

#[hegel::test]
fn a_url_password_that_is_only_a_reference_is_not_a_credential_and_one_with_text_of_its_own_is(
    tc: TestCase,
) {
    let scheme = ["postgres", "redis", "amqp", "https"][pick(&tc, 4)];
    let user = ["app", "svc.user", "${DB_USER}"][pick(&tc, 3)];
    let name = ["DB_PASSWORD", "API_TOKEN", "SECRET_KEY"][pick(&tc, 3)];
    let reference = match pick(&tc, 6) {
        0 => format!("${{{name}}}"),
        1 => format!("${{{name}:-}}"),
        2 => format!("${{{name}-}}"),
        3 => format!("${{{name}:?}}"),
        4 => format!("${name}!"),
        _ => "$config['password']".to_string(),
    };
    let host = ["db", "db.internal:5432", "${DB_HOST}"][pick(&tc, 3)];
    let url =
        |password: &str| format!("set the url to {scheme}://{user}:{password}@{host}/main please");
    assert_eq!(
        credential_kind(&url(&reference)),
        None,
        "{}",
        url(&reference)
    );

    let secret = literal(&tc);
    // not here: text after a reference (`${X}secret`) is not judged yet (#3298)
    let own = [
        secret.clone(),
        format!("${{{name}:-{secret}}}"),
        format!("{secret}{reference}"),
    ];
    // nor this: with a reference for the user, a password holding `?` or `#` is not seen (#3298)
    let cut = |p: &str| user.starts_with('$') && p.contains(['?', '#']);
    for password in own.iter().filter(|p| !cut(p)) {
        assert!(
            credential_kind(&url(password)).is_some(),
            "{}",
            url(password)
        );
    }
    // a reference URL earlier in the text does not excuse a literal one after it
    let both = format!("{} and {}", url(&reference), url(&secret));
    assert!(credential_kind(&both).is_some(), "{both}");
}

// the integrator, and the words that move the queue, come up more than once: an order shows only after several of them
const SENDERS: [&str; 4] = ["ivy", "ivy", "cred", "bob"];
// each fold has its own words, so that few draws are spent on ones it does not read
const QUEUE: [&str; 9] = [
    "ready:",
    "ready:",
    "ready:",
    "dropped:",
    "dropped:",
    "integrating:",
    "checking:",
    "merged:",
    "reverted:",
];
const OPENED: [&str; 3] = ["pr:", "pr:", "merged:"];

/// A log of words about a few pull requests, as (word, number, sender).
fn log(tc: &TestCase, words: &[&'static str]) -> Vec<(&'static str, u64, &'static str)> {
    let picks = tc.draw(
        gs::vecs(gs::integers::<usize>().max_value(words.len() * 8 * SENDERS.len() - 1))
            .min_size(8)
            .max_size(40),
    );
    // few PRs in some logs, so that one is dropped and readied again behind others; more than the board keeps in others
    let prs = tc.draw(gs::integers::<u64>().min_value(2).max_value(8));
    picks
        .iter()
        .map(|&i| {
            (
                words[i % words.len()],
                (i / words.len() % 8) as u64 % prs,
                SENDERS[i / (words.len() * 8)],
            )
        })
        .collect()
}

fn messages(log: &[(&str, u64, &str)]) -> Vec<Message> {
    log.iter()
        .enumerate()
        .map(|(i, (word, n, who))| Message {
            id: format!("m{i}"),
            seq: i as i64 + 1,
            sender: who.to_string(),
            attribution: Attribution::Unattributed,
            label: "public".into(),
            body: format!("{word} #{n} x"),
            ts: 100 + i as i64,
            kind: None,
            payload: None,
            advisory: false,
            scope: None,
            refs: Vec::new(),
        })
        .collect()
}

/// `ivy` is the integrator; `cred` may confirm a `merged:` word but post no other state.
fn trusted(m: &Message) -> bool {
    m.sender == "ivy"
}

fn confirms(m: &Message) -> bool {
    m.sender == "cred"
}

#[hegel::test]
fn the_merge_queue_is_first_in_first_out_holds_each_pr_once_and_an_ended_one_holds_no_place(
    tc: TestCase,
) {
    let log = log(&tc, &QUEUE);
    let mut said = messages(&log);
    let queue = merge_queue(&said, &trusted, &confirms);

    // the model: the waiting line, and the PRs that left it (`true` once merged, which no word undoes into the line)
    let (mut line, mut left) = (Vec::new(), std::collections::BTreeMap::new());
    for &(word, n, who) in &log {
        let vouched = who == "ivy";
        match word {
            "ready:" if !line.contains(&n) && left.get(&n) != Some(&true) => {
                left.remove(&n);
                line.push(n);
            }
            "merged:"
                if (vouched || who == "cred") && (line.contains(&n) || left.contains_key(&n)) =>
            {
                line.retain(|&x| x != n);
                left.insert(n, true);
            }
            "dropped:" if vouched && line.contains(&n) => {
                line.retain(|&x| x != n);
                left.insert(n, false);
            }
            _ => {}
        }
    }

    let active: Vec<u64> = queue
        .iter()
        .filter(|e| e.state.is_active())
        .map(|e| e.number)
        .collect();
    assert_eq!(active, line, "{log:?}");
    for (i, e) in queue.iter().enumerate() {
        assert_eq!(e.position, (i < line.len()).then_some(i + 1), "{log:?}");
        assert_eq!(
            queue.iter().filter(|o| o.number == e.number).count(),
            1,
            "{log:?}"
        );
        if !e.state.is_active() {
            let merged = matches!(e.state, QueueState::Merged | QueueState::Reverted);
            assert_eq!(left.get(&e.number), Some(&merged), "{log:?}");
        }
    }
    assert_eq!(queue.len() - line.len(), left.len().min(5), "{log:?}");
    // the log is read in `seq` order, however it was handed over
    said.reverse();
    assert_eq!(merge_queue(&said, &trusted, &confirms), queue);
}

#[hegel::test]
fn an_open_pr_is_listed_once_in_the_order_opened_until_a_confirming_merged_word(tc: TestCase) {
    let log = log(&tc, &OPENED);
    let prs = open_prs(&messages(&log), &|m| trusted(m) || confirms(m));

    // the model: number, opener and first unconfirmed claimant, oldest first
    let mut open: Vec<(u64, &str, Option<&str>)> = Vec::new();
    for &(word, n, who) in &log {
        let at = open.iter().position(|p| p.0 == n);
        match (word, at) {
            ("pr:", None) => open.push((n, who, None)),
            ("merged:", Some(i)) if who != "bob" => {
                open.remove(i);
            }
            ("merged:", Some(i)) => open[i].2 = open[i].2.or(Some(who)),
            _ => {}
        }
    }
    let got: Vec<(u64, &str, Option<&str>)> = prs
        .iter()
        .map(|p| (p.number, p.opener.as_str(), p.merged_claim.as_deref()))
        .collect();
    assert_eq!(got, open, "{log:?}");
}
