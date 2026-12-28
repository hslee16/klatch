//! Which messages are mail for a member (#3248). A status line says where its sender is; the board derives that from
//! the log, so it is recorded and readable but is neither delivered nor woken for unless it is addressed to the member.

use crate::domain::{Message, dm_peer_in_room, mentions};

/// The name a mention uses for everyone in the room.
pub const BROADCAST: &str = "all";
/// The message kind of a broadcast.
pub const BROADCAST_KIND: &str = "broadcast";

/// The words whose lines only report state. `handoff:` is not one: it names who takes over.
const STATUS_LINES: [&str; 5] = ["pr:", "merged:", "working:", "parked:", "status:"];

/// Whether `m` is delivered to `member` in `room`: anything but a status line, and a status line only when it mentions
/// the member or everyone, is a broadcast, or is in a direct message with the member.
pub fn is_mail(m: &Message, member: &str, room: &str) -> bool {
    !STATUS_LINES.iter().any(|w| m.body.starts_with(w))
        || mentions(&m.body, member)
        || mentions(&m.body, BROADCAST)
        || m.kind.as_deref() == Some(BROADCAST_KIND)
        || dm_peer_in_room(member, room).is_some()
}
