//! The `MemberStore` area of the store seam; `Store` in the parent module combines every area.

use crate::domain::delivery::AttemptRow;
use crate::domain::{HookRun, MachineCheckpoint, MemberAttrs, MemberInfo, Parked, Result, Trail};
use crate::domain::{
    Message, RULE_NOT_SPAWNED, ReleaseOutcome, SeatClaim, SeatOutcome, SeatRecord, SpawnOutcome,
};
use crate::store::{HookEvent, Seat};

/// The notes the hook prints once per change (#1417).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteKind {
    /// The derived stop-waiting and ask-cycle notes of a room.
    Asks,
    /// The note that a room is refused (paused, clearance).
    Refused,
}

pub trait MemberStore {
    /// The seat record of `name` (#2771), if there is one. The default keeps no seats.
    fn seat_record(&self, _name: &str) -> Result<Option<SeatRecord>> {
        Ok(None)
    }

    /// Settle a claim on a seat in one write transaction and keep the audit row (and, for a refusal, the refusal) of
    /// it. The default keeps no seats: every claim finds the session already holding, at epoch 0.
    fn claim_seat(&self, _claim: &SeatClaim, _now: i64) -> Result<SeatOutcome> {
        Ok(SeatOutcome::Held { epoch: 0 })
    }

    /// The seat `name` when `session` is not its holder (the write of that session is superseded), else `None`. It also
    /// renews the holder's lease when `session` holds the seat. A name with no seat is nobody's: `None`.
    fn seat_superseded_by(
        &self,
        _name: &str,
        _session: &str,
        _now: i64,
    ) -> Result<Option<SeatRecord>> {
        Ok(None)
    }

    /// End the holding of `name` by `session`: only the holder releases, anyone else is refused quietly (`false`) and
    /// leaves one audit row. The seat stays, unheld.
    fn release_seat(&self, _name: &str, _session: &str, _now: i64) -> Result<bool> {
        Ok(false)
    }

    /// Spawn a dynamic seat named `name` for `parent` (#2771): a seat nobody holds yet, which a child session claims with
    /// `KLATCH_SEAT=dynamic` and the name. Refused (and audited) when the name is taken or `parent` holds the cap of
    /// unreleased children. The default keeps no seats.
    fn spawn_seat(&self, _name: &str, _parent: &str, _now: i64) -> Result<SpawnOutcome> {
        Ok(SpawnOutcome::Refused(RULE_NOT_SPAWNED))
    }

    /// `parent` releases its dynamic seat `name`: the holder is cleared, the child's claims are released, the seat is
    /// closed to every later claim, and the count of the child's unread messages is kept for `take_seat_forwards`.
    fn release_dynamic_seat(
        &self,
        _name: &str,
        _parent: &str,
        _now: i64,
    ) -> Result<ReleaseOutcome> {
        Ok(ReleaseOutcome::Refused(RULE_NOT_SPAWNED))
    }

    /// The parent ended: release every unreleased dynamic seat it spawned, as `release_dynamic_seat` does but with
    /// nothing forwarded (nobody is left to tell). The number released.
    fn release_children_of(&self, _parent: &str, _now: i64) -> Result<usize> {
        Ok(0)
    }

    /// The seats `parent` released that left unread mail, each name with its count, once: the answer clears them.
    fn take_seat_forwards(&self, _parent: &str) -> Result<Vec<(String, i64)>> {
        Ok(Vec::new())
    }

    /// Write one attempt row (#2769) unless that rung of that message and recipient already has one: `true` when it was
    /// written, so a rung falls due exactly once even when two checks run at the same time. The default keeps none.
    fn record_attempt(&self, _row: &AttemptRow) -> Result<bool> {
        Ok(false)
    }

    /// The attempt rows of one message and recipient, by attempt number.
    fn attempts_of(&self, _room: &str, _seq: i64, _recipient: &str) -> Result<Vec<AttemptRow>> {
        Ok(Vec::new())
    }

    /// Messages posted in `[from, to]` (seconds) that could be tracked: those of a direct message room, those that
    /// begin `question:` and those that contain an `@`, newest first, at most `limit`. Archived rows are left out.
    fn tracking_candidates(
        &self,
        _from: i64,
        _to: i64,
        _limit: usize,
    ) -> Result<Vec<(String, Message)>> {
        Ok(Vec::new())
    }

    /// Each member's `wait_seq` in a room: how far its own `wait` has returned messages (#2769).
    fn wait_cursors(&self, _room: &str) -> Result<Vec<(String, i64)>> {
        Ok(Vec::new())
    }

    /// Move a member's wake watcher cursor back to just before `seq`, so its watcher points at the message again. It
    /// never moves the cursor forward and moves no read cursor.
    fn rewind_wake(&self, _room: &str, _member: &str, _seq: i64) -> Result<()> {
        Ok(())
    }

    /// The time of the latest watcher or channel rung tried for `recipient` for any message but `(room, seq)`, if any:
    /// the rungs of one message are spaced by the ladder, the spacing between wakes is across messages.
    fn last_wake_attempt(&self, _recipient: &str, _except: (&str, i64)) -> Result<Option<i64>> {
        Ok(None)
    }

    /// The rows the member should be told about in a room and have not been: the closing rows of messages it sent
    /// (`resolved:`), and the hook rungs for messages sent to it, each with the message's sender and time.
    fn untold_attempts(
        &self,
        _room: &str,
        _member: &str,
    ) -> Result<Vec<(AttemptRow, String, i64)>> {
        Ok(Vec::new())
    }

    /// How many messages `sender` sent to `recipient` have a tracking that is open: attempt rows and no closing row
    /// (#2769). The default knows none.
    fn open_tracked_from(&self, _sender: &str, _recipient: &str) -> Result<usize> {
        Ok(0)
    }

    /// Delete the attempt rows of every message and recipient whose newest row is older than `before`; how many rows
    /// went (#2769). The default keeps none.
    fn prune_attempts(&self, _before: i64) -> Result<usize> {
        Ok(0)
    }

    /// Mark a row as told.
    fn mark_attempt_told(&self, _row: &AttemptRow) -> Result<()> {
        Ok(())
    }

    fn members(&self, room: &str) -> Result<Vec<MemberInfo>>;

    /// Remember that harness session `session_id` is member `member` (replacing an earlier entry), so a hook that
    /// runs after the harness has dropped its own record can still find its member. The default remembers nothing.
    ///
    /// A session is named inside `PolicyStore::atomically` (#2348): there, a lookup of this area must still hold when
    /// the note lands, so a store that keeps sessions and is shared between processes runs that as one write
    /// transaction.
    fn note_session(&self, _session_id: &str, _member: &str, _now: i64) -> Result<()> {
        Ok(())
    }

    /// The harness session that holds a member name, if any: the most recent one noted for it.
    fn session_of_member(&self, _member: &str) -> Result<Option<String>> {
        Ok(None)
    }

    /// The member remembered for a harness session, if any.
    fn member_of_session(&self, _session_id: &str) -> Result<Option<String>> {
        Ok(None)
    }

    /// Remove members of every room not seen for `older_than` seconds, with their per-member bookkeeping (claims
    /// seen, reported asks, hook runs). Messages and claims stay. Returns how many members were removed. The default
    /// removes nothing.
    fn prune_members(&self, _older_than: i64, _now: i64) -> Result<usize> {
        Ok(0)
    }

    /// Park a member (DESIGN section 32 item 45): until `parked.back_by` its live claims and ask leases run at
    /// least that long, it stays on the board however long since it was seen, and pruning spares it. Replaces an
    /// earlier park. The default stores nothing.
    fn park(&self, _member: &str, _parked: &Parked, _now: i64) -> Result<()> {
        Ok(())
    }

    /// The member's park, past or ahead. The default knows none.
    fn park_of(&self, _member: &str) -> Result<Option<Parked>> {
        Ok(None)
    }

    /// End a member's park on a sign of life: claims and leases it held that run past a normal lease are cut back
    /// to one from `now`. Does nothing for a member that is not parked.
    fn unpark(&self, _member: &str, _now: i64) -> Result<()> {
        Ok(())
    }

    /// Record the member's status in a room (replacing any earlier one); joins the member if needed. The default
    /// stores nothing.
    fn set_status(&self, _at: Seat, _status: &str, _now: i64) -> Result<()> {
        Ok(())
    }

    /// A member that is back (it posted or claimed) is no longer `done` (#260): clears a status that starts with
    /// `done`, leaving any other status alone. The default does nothing.
    fn clear_done(&self, _at: Seat, _now: i64) -> Result<()> {
        Ok(())
    }

    /// Whether a standing note should be printed to the member now (#1417): `kind` is `asks` or `refused`, `fp` a
    /// nonzero fingerprint of the note's stable text, or 0 when no note stands. Prints (true) when the fingerprint is
    /// not the one last printed or `force` is set (a session start), and remembers it; 0 clears the memory, so the
    /// note prints again if it comes back. A number is stored, never text. The default always prints.
    fn note_due(&self, _at: Seat, _kind: NoteKind, _fp: i64, _force: bool) -> Result<bool> {
        Ok(true)
    }

    /// The scope a member declared or was given, if any. The default knows none.
    fn member_scope(&self, _member: &str) -> Result<Option<String>> {
        Ok(None)
    }

    /// Remember a member's scope (replacing an earlier one). The default stores nothing.
    fn set_member_scope(&self, _member: &str, _scope: &str, _now: i64) -> Result<()> {
        Ok(())
    }

    /// Remember a member's scope only when it has none, in one statement, so a scope declared by another process
    /// between a caller's read and this write is never overwritten by a derived one (#2509). The default stores
    /// nothing.
    fn set_member_scope_if_absent(&self, _member: &str, _scope: &str, _now: i64) -> Result<()> {
        Ok(())
    }

    /// The attributes klatch observed for a member (#181), if any. The default knows none.
    fn member_attrs(&self, _member: &str) -> Result<Option<MemberAttrs>> {
        Ok(None)
    }

    /// Remember a member's observed attributes. The member id of the first record is kept for the member's whole life
    /// (a later call updates the repository and directory only); the id given then is ignored. The default stores
    /// nothing.
    fn note_member_attrs(&self, _member: &str, _attrs: &MemberAttrs, _now: i64) -> Result<()> {
        Ok(())
    }

    /// The members whose observed repository is `repository`, by name. The default knows none.
    fn members_in_repository(&self, _repository: &str) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    /// Remember that `parent` is the member whose session started `member`'s; an empty `parent` records that it was
    /// looked for and there is none. The first one noted is kept. The default stores nothing.
    fn note_parent(&self, _member: &str, _parent: &str, _now: i64) -> Result<()> {
        Ok(())
    }

    /// What was noted for `member`: `None` if nothing, `Some("")` if it was looked for and there is no parent.
    fn parent_of(&self, _member: &str) -> Result<Option<String>> {
        Ok(None)
    }

    /// Mute or unmute a room for a member: a muted member's hook shows only messages that mention it (#20). The
    /// default stores nothing.
    fn set_muted(&self, _at: Seat, _muted: bool, _now: i64) -> Result<()> {
        Ok(())
    }

    /// Each member's read cursor, hook shown-mark and mute flag in a room (#675), for the sender's receipt. The
    /// default reports none, so a store without cursors claims nothing about shown or read.
    fn member_cursors(&self, _room: &str) -> Result<Vec<crate::domain::MemberCursor>> {
        Ok(Vec::new())
    }

    /// How many live messages `member` has sent in `room` (#1411). The default says none, so a store without it
    /// never reports a first post.
    fn own_post_count(&self, _room: &str, _member: &str) -> Result<i64> {
        Ok(0)
    }

    /// Whether the member muted the room. The default says no.
    fn is_muted(&self, _at: Seat) -> Result<bool> {
        Ok(false)
    }

    /// Refuse every operation of `member` in `room` (or in every room for `*`) until it is allowed again.
    /// The four block and removal methods default to errors (#485): a store that cannot keep a block must not answer
    /// "not blocked".
    fn block_member(&self, _room: &str, _member: &str, _now: i64) -> Result<()> {
        super::unsupported("blocks")
    }

    /// Lift a block; whether there was one.
    fn unblock_member(&self, _room: &str, _member: &str) -> Result<bool> {
        super::unsupported("blocks")
    }

    /// Whether `member` is blocked in `room`, by a block on that room or on every room.
    fn is_blocked(&self, _room: &str, _member: &str) -> Result<bool> {
        super::unsupported("blocks")
    }

    /// Take `member` out of `room` and release its claims there; returns how many claims were released.
    fn remove_member(&self, _room: &str, _member: &str, _now: i64) -> Result<usize> {
        super::unsupported("member removal")
    }

    /// Record that a hook event ran for `member`: the time, and how many bytes it printed (never the content).
    /// The default records nothing.
    fn record_hook_run(&self, _run: &HookEvent, _now: i64) -> Result<()> {
        Ok(())
    }

    /// The latest run of each hook event recorded for `member`, ordered by event name.
    fn hook_runs(&self, _member: &str) -> Result<Vec<HookRun>> {
        Ok(Vec::new())
    }

    /// Remember the permission mode a member's session last reported in a hook input (#553); the last report wins.
    /// The default remembers nothing.
    fn note_member_mode(&self, _member: &str, _mode: &str, _now: i64) -> Result<()> {
        Ok(())
    }

    /// Every member's last reported permission mode as (member, mode, time), ordered by member.
    fn member_modes(&self) -> Result<Vec<(String, String, i64)>> {
        Ok(Vec::new())
    }

    /// What a member has done since its trail was cleared (#1408): repo-relative paths it edited or wrote and the
    /// classes of its latest tool calls. The default holds nothing.
    fn trail_of(&self, _member: &str) -> Result<Trail> {
        Ok(Trail::default())
    }

    /// Keep `trail` as the member's working trail, replacing the earlier one. The default keeps nothing.
    fn save_trail(&self, _member: &str, _trail: &Trail, _now: i64) -> Result<()> {
        Ok(())
    }

    /// Forget the member's working trail.
    fn clear_trail(&self, _member: &str) -> Result<()> {
        Ok(())
    }

    /// Replace the member's machine checkpoint in the room (never append); whether one was replaced. The default
    /// keeps nothing.
    fn put_machine_checkpoint(
        &self,
        _at: (&str, &str),
        _body: &str,
        _last: bool,
        _now: i64,
    ) -> Result<bool> {
        Ok(false)
    }

    /// Set the member's machine status (#1403) in the room if it is due: the member has no status, or its status is
    /// one of `owned` (a text the machine wrote), and, when it is the same text, the `window` has passed. A status the
    /// member set itself stays. Counts the update by `class`. Returns whether it was written. The default writes
    /// nothing.
    fn put_machine_status(
        &self,
        _at: Seat,
        _status: (&str, &str),
        _owned: &[&str],
        _when: (i64, i64),
    ) -> Result<bool> {
        Ok(false)
    }

    /// The machine checkpoints of a room, ordered by member.
    fn machine_checkpoints(&self, _room: &str) -> Result<Vec<MachineCheckpoint>> {
        Ok(Vec::new())
    }

    /// Rooms a member has joined, ordered by name.
    fn rooms_of(&self, member: &str) -> Result<Vec<String>>;

    /// `rooms_of` without the working rooms the member left when their ask closed (#2973): what a hook walks. The
    /// membership row stays, with its cursors, so this narrows no access. The default leaves no room.
    fn rooms_in(&self, member: &str) -> Result<Vec<String>> {
        self.rooms_of(member)
    }

    /// The working rooms `member` is waiting to leave: their ask closed while something of the member's was there.
    /// The default has none.
    fn ask_exits_due(&self, _member: &str) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    /// Every member of the working room `room`. The default has none, so a store without it leaves nothing.
    fn ask_room_members(&self, _room: &str) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    /// The members that left or are waiting to leave `room`. The default has none.
    fn ask_exits_of(&self, _room: &str) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    /// Remember that `member` is to leave `room` once nothing of theirs is left there.
    fn await_ask_exit(&self, _room: &str, _member: &str) -> Result<()> {
        Ok(())
    }

    /// Leave a room that is awaited, unless a message arrived after `head` or the member holds a live claim there.
    fn leave_ask_room(&self, _room: &str, _member: &str, _head: i64, _now: i64) -> Result<()> {
        Ok(())
    }

    /// Forget that `member` left or is to leave `room`: it is in the room as before.
    fn drop_ask_exit(&self, _room: &str, _member: &str) -> Result<()> {
        Ok(())
    }

    /// The rooms that have a message numbered `seq`: where ask `seq` may be. The default knows none.
    fn rooms_with_seq(&self, _seq: i64) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
}
