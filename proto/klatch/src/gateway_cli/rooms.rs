//! `join`, `board`, `claims` and `stats --me` over the gateway (#2853, #3066): those wire methods and `my_rooms`,
//! printed as the direct commands print them. The daemon checks the credential and the clearance on each request.

use super::Call;
use crate::client::Client;
use crate::domain::{Claim, safe_line};
use anyhow::{Result, bail};
use std::io::Write;

/// The calls of this module.
pub(super) fn run(client: &mut Client, call: &Call, now: i64, out: &mut dyn Write) -> Result<()> {
    match call {
        Call::Join { room } => {
            client.join(room)?;
            writeln!(
                out,
                "{} joined {}",
                safe_line(&client.member),
                safe_line(room)
            )?;
        }
        Call::Board { room } => for_rooms(client, room.as_deref(), out, |client, room, out| {
            // the daemon renders the board as the direct command does
            write!(out, "{}", client.board(room)?)?;
            Ok(())
        })?,
        Call::Claims { room, json } => {
            for_rooms(client, room.as_deref(), out, |client, room, out| {
                for c in client.claims(room)? {
                    let claim = Claim {
                        path: c.path,
                        owner: c.owner,
                        reason: c.reason,
                        expires: c.expires,
                        scope: c.scope.unwrap_or_default(),
                        since: c.since,
                    };
                    writeln!(
                        out,
                        "{}",
                        if *json {
                            claim.json_row(now)
                        } else {
                            claim.row(now)
                        }
                    )?;
                }
                Ok(())
            })?
        }
        Call::SelfStats { room, json } => {
            let (stats, text) = client.self_stats(room.as_deref())?;
            if *json {
                writeln!(out, "{stats}")?;
            } else {
                write!(out, "{text}")?;
            }
        }
        _ => bail!("not a room command"),
    }
    Ok(())
}

/// `show` for the named room, or with none for every joined room under its own heading.
fn for_rooms(
    client: &mut Client,
    room: Option<&str>,
    out: &mut dyn Write,
    show: impl Fn(&mut Client, &str, &mut dyn Write) -> Result<()>,
) -> Result<()> {
    if let Some(room) = room {
        return show(client, room, out);
    }
    let rooms = client.my_rooms()?;
    if rooms.is_empty() {
        writeln!(out, "you have not joined any room (klatch join <room>)")?;
    }
    for room in rooms {
        writeln!(out, "[{}]", safe_line(&room))?;
        show(client, &room, out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::Call;
    use super::super::tests::{World, call, claim, post};

    fn board(room: Option<&str>) -> Call {
        Call::Board {
            room: room.map(Into::into),
        }
    }

    fn claims(room: Option<&str>) -> Call {
        Call::Claims {
            room: room.map(Into::into),
            json: false,
        }
    }

    #[test]
    fn join_names_the_member_and_the_room_and_adds_the_room_to_those_listed() {
        let w = World::new("gwcli-join");
        let mut alice = w.member("alice");
        let (none, _) = call(&mut alice, board(None)).unwrap();
        assert_eq!(none, "you have not joined any room (klatch join <room>)\n");
        let (said, _) = call(&mut alice, Call::Join { room: "r".into() }).unwrap();
        assert_eq!(said, "alice joined r\n");
        let (every, _) = call(&mut alice, board(None)).unwrap();
        assert!(every.starts_with("[r]\n[board r]\n"), "{every}");
    }

    #[test]
    fn the_board_of_a_room_shows_its_open_ask() {
        let w = World::new("gwcli-board");
        let (mut alice, mut bob) = (w.member("alice"), w.member("bob"));
        call(&mut alice, post("r", "seeking: a reviewer")).unwrap();
        let (one, _) = call(&mut bob, board(Some("r"))).unwrap();
        assert!(one.starts_with("[board r]\n"), "{one}");
        assert!(one.contains("a reviewer"), "{one}");
    }

    #[test]
    fn claims_json_through_the_daemon_prints_one_object_per_claim() {
        let w = World::new("gwcli-claims-json");
        let (mut alice, mut bob) = (w.member("alice"), w.member("bob"));
        call(&mut alice, Call::Join { room: "r".into() }).unwrap();
        call(&mut alice, claim("r", "src/a.rs")).unwrap();
        let (out, _) = call(
            &mut bob,
            Call::Claims {
                room: Some("r".into()),
                json: true,
            },
        )
        .unwrap();
        assert!(
            out.starts_with("{\"path\":\"src/a.rs\",\"owner\":\"alice\","),
            "{out:?}"
        );
        assert!(out.contains("\"seconds_left\":"), "{out:?}");
        assert!(out.contains("\"held_seconds\":"), "{out:?}");
        assert_eq!(out.lines().count(), 1, "{out:?}");
    }

    #[test]
    fn claims_lists_each_live_claim_in_one_room_and_in_every_joined_room() {
        let w = World::new("gwcli-claims");
        let (mut alice, mut bob) = (w.member("alice"), w.member("bob"));
        for room in ["r", "s"] {
            call(&mut alice, Call::Join { room: room.into() }).unwrap();
        }
        call(&mut alice, claim("r", "src/a.rs")).unwrap();
        call(&mut alice, claim("s", "src/b.rs")).unwrap();
        let (one, _) = call(&mut bob, claims(Some("r"))).unwrap();
        assert!(one.starts_with("src/a.rs\talice\t"), "{one:?}");
        assert!(one.contains("s left\t"), "{one:?}");
        assert!(
            one.contains("\theld: "),
            "the row says how long it has been held: {one:?}"
        );
        let (every, _) = call(&mut alice, claims(None)).unwrap();
        assert!(every.contains("[r]\nsrc/a.rs\t"), "{every:?}");
        assert!(every.contains("[s]\nsrc/b"), "{every:?}");
    }
}
