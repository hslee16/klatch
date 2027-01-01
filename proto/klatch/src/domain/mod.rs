//! The domain module (the `klatch-core` crate before the crates became modules): the types and pure logic every other crate shares.
//! No I/O and no dependencies, so it can be tested without a database.

mod activity;
mod ask_bounds;
mod ask_cycle;
mod ask_find;
mod ask_refs;
mod ask_routing;
mod asker_gone;
mod asks;
mod asks_notes;
mod board;
mod briefing;
mod card;
mod claim_age;
mod claim_holder;
mod convention;
mod convention_words;
mod could_answer;
mod credential_urls;
mod credential_words;
mod credentials;
mod cycle_notice;
mod declared_harness;
pub mod delivery;
mod dm;
mod error;
mod evidence;
mod fact;
mod feed_fold;
mod mention_notes;
mod question_hint;
mod questions;
mod wake_why;
pub use feed_fold::{
    FEED_MARK, FEED_SENDER, FEED_TITLE, FeedFact, fed_words, feed_fact, interleave,
};
mod hook;
mod invisible;
mod judge;
mod judge_loop;
mod kind;
mod labels;
mod machine_checkpoint;
mod machine_status;
mod mediator;
mod merge_claim;
mod passive_claim;
pub(crate) mod pre_edit;
mod priority;
mod seat;
mod seat_dynamic;
mod session_budget;
pub use claim_holder::{Holder, STALE_HOLDER_SECS, holder_of};
pub use merge_claim::{MERGE_CLAIM, MERGE_CLAIM_MAX_SECS, MERGE_PARK_MAX_SECS, is_merge_claim};
pub use passive_claim::{
    PASSIVE_CLAIM_SECS, PASSIVE_REASON, PassiveOutcome, PassiveRefusal, PassiveTaken, covers,
    never_claimed, passive_path, refusal_line,
};
pub use pre_edit::{overlap_line, pre_edit_holders, pre_edit_refusal_line, pre_edit_warning};
mod merge_queue;
pub use merge_queue::{
    CHECKING_PREFIX, DROPPED_PREFIX, DropReason, HALTED_PREFIX, Halt, HaltReason,
    INTEGRATING_PREFIX, QUEUE_ENDED_SHOWN, QUEUE_WORDS, QueueEntry, QueueState, READY_PREFIX,
    REVERTED_PREFIX, claim_text, merge_halt, merge_queue,
};
pub mod bundle_form;
mod main_log;
mod model;
mod model_bin;
pub(crate) mod parked;
mod pr_lifecycle;
mod prefinish;
mod quiet;
mod receipt;
mod room_stats;
mod router;
mod scope;
mod screen;
mod self_stats;
mod stats_check;
mod stats_scope;
mod stuck;
mod subagent_name;
mod summary;
mod tasks;
mod text;
pub mod time_left;
mod toolguard;
#[cfg(test)]
mod toolguard_tests;
mod usage_stats;
mod user_decision;
mod wait_filter;
mod wake_cap;
mod wake_path;

pub use ask_bounds::{ASK_GIVE_UP_SECS, give_up_notes};
pub use ask_cycle::{AskCycle, ask_cycles, cycle_notes};
pub use ask_find::{AnsweredAsk, answered_line, find_answered};
pub use ask_refs::{
    AskRef, KNOWN_KINDS, MAX_LABEL_BYTES, MAX_REFS, MAX_SNIPPET_BYTES, MAX_TOTAL_BYTES,
    MAX_VALUE_BYTES, RefProblem, check_refs, inert, named_room, ref_lines, refs_mark,
    valid_ref_kind,
};
pub use ask_routing::{
    AskRoute, Candidate, ESCALATED, LAPSED, ROUTE_MAX, ROUTED, RouteKind, RoutingCounts, TAKEN,
    affinity as route_affinity, pick as pick_routes,
};
pub use asker_gone::{Served, exited_served, gone_asker_notes, served_by};
pub use asks::{
    ASK_LEASE_DEFAULT_SECS, ASK_LEASE_MAX_SECS, ASK_PREFIX, ASK_WORDS, AskRoom, CLAIM_DEFAULT_SECS,
    CLAIM_MAX_SECS, Clarification, CloseOutcome, HUMAN_CLOSER, MovedDm, NO_CAPABLE_AFTER, OpenAsk,
    Outcome, OutcomeKind, ROOM_ACTIVE_SECS, STALE_AFTER_SECS, answer_target, claim_ttl,
    close_counts, close_outcome, closed_target, ended_at, helper_word_target, is_ask, latest_close,
    moved_target, open_asks, parse_clarification, parse_outcome, reopen_target, review_close_note,
    still_ended, unknown_ask_note, word_target,
};
pub use asks_notes::{
    AsksView, NOTES_PER_KIND, SERVED_WINDOW, derived_asks_notes, notes_fingerprint,
};
pub use board::{
    BOARD_LIST_LIMIT, BOARD_WORDS, Board, BoardMember, DIRECTIVE_PREFIX, DIRECTIVE_WORDS,
    Directive, GOAL_PREFIX, Goal, GoalTimes, HandoffChain, HandoffWord, Link, MEMBER_ACTIVE_SECS,
    MEMBER_RETENTION_SECS, MemberStatus, OFFER_PREFIX, OFFER_TTL_SECS, Offer, PART_DONE_PREFIX,
    PART_PREFIX, Part, PartState, PartStep, PartTimes, PartWatch, PathReport, STATUS_PREFIX,
    WITHDRAW_PREFIX, age_hm, ask_reach_note, critical_path, current_offers, directives,
    dm_wake_note, goal_body, goal_shapes, goal_times, handoff_chain, is_directive, is_offer,
    is_quiet, lint_goal, nudge_skipped_note, open_goals, part_body, part_done_body, question_line,
    render_board, render_board_all, render_path, render_who, render_who_json, render_who_probed,
    short_dir_name, statuses,
};
pub use briefing::{
    BRIEFING_MAX_BYTES, BRIEFING_RECENT_MESSAGES, BriefingInput, Standing, StartSource, headline,
    other_rooms_line, render_briefing,
};
pub use card::{Card, card_of, render_card};
pub use machine_checkpoint::{
    MACHINE_MARK, MACHINE_MAX_BYTES, MachineCheckpoint, MachineState, TRAIL_PATH_MAX_BYTES,
    ToolClass, Trail, end_word, is_plain_repo_path, machine_body, repo_relative, status_word,
};
pub use machine_status::{
    MACHINE_STATUS_WINDOW_SECS, MachineClass, SESSION_END_STATUS, is_machine_status, machine_owned,
};
pub use parked::{PARKED_DEFAULT_SECS, PARKED_MAX_SECS, PARKED_PREFIX, Parked, parse_parked};
pub use pr_lifecycle::{
    MERGED_PREFIX, OpenPr, PR_PREFIX, PR_WORDS, claimed_words, is_merged_note, last_opened,
    open_prs, pr_claim_number, untracked_hint,
};
pub use prefinish::{RoomOwed, prefinish_lines};
pub use question_hint::{
    HINT_QUIET_SECS, PostHint, classify as classify_post, hint_note, post_hint,
};
pub use questions::{
    OpenQuestion, QUESTION_OPEN_SECS, QUESTION_PREFIX, QUESTION_QUIET_SECS, QUESTION_WORDS,
    QuestionText, is_question, open_questions, parse_question, promoted_from, question_body,
    sort_questions, valid_topic,
};
pub use quiet::{BROADCAST, BROADCAST_KIND, is_mail};
pub use seat::{
    ClaimMode, KIND_PERSISTENT, POLICY_CREDENTIAL, POLICY_SAME_USER, RULE_CREDENTIAL, RULE_HELD,
    RULE_SUPERSEDED, SEAT_LEASE_SECS, SEAT_NUMBERS, SeatClaim, SeatOutcome, SeatRecord, SeatShown,
    holder_alive, numbered_name, numbered_of, seat_phrase, settle, valid_session_id,
};
pub use seat_dynamic::{
    KIND_DYNAMIC, MAX_DYNAMIC_PER_PARENT, RULE_CAP, RULE_EXISTS, RULE_NOT_PARENT, RULE_NOT_SPAWNED,
    RULE_RELEASED, ReleaseOutcome, SpawnOutcome, forwarded_line, release_rule, spawn_rule,
};
pub use stats_check::{CheckRoom, CheckRules, check_room};
pub use tasks::{
    CHECKPOINT_PREFIX, Checkpoint, FINISHED_PREFIX, HANDOFF_PREFIX, TASK_HOLD_SECS, TASK_WORDS,
    Task, WORKING_PREFIX, is_finished_line, open_tasks,
};
pub use user_decision::{
    AskClaimants, MAX_DECISION_CHARS, USER_DECISION_KIND, decisions_waiting, is_decision_ask,
    is_open_decision, prompt_decisions, user_decided,
};
pub mod budget;
pub use claim_age::{AgedClaim, FIRST_MILESTONE_SECS, due_milestone, milestone};
pub use convention::{
    COMPACT_MARKER, CONVENTION_MARKER, FEED_ROOM, PART_BRIEF_REMINDER, TEAM_MARKER, compact_brief,
    convention, convention_in, subagent_brief, team_convention, team_launch_convention,
};
pub use convention_words::{CONVENTION_WORDS, ConventionWord, TAUGHT_WORDS};
pub use could_answer::{Blocker, CouldAnswer};
pub use credentials::credential_kind;
pub use cycle_notice::CycleNotice;
pub use declared_harness::DeclaredHarness;
pub use dm::{
    DM_NUDGE_MESSAGES, DM_NUDGE_THRESHOLDS, DM_NUDGE_WINDOW, DM_PREFIX, DmTrigger,
    clarification_round, crossing_exchange, dm_nudge, dm_peer_in_room, dm_reply_hint, dm_room,
    exchange_run, move_to_dm_nudge,
};
pub use error::{Error, NEXT_STEP, Result};
pub use evidence::EvidenceLevel;
pub use hook::{
    RoomDigest, STILL_ANSWER, bare_context_json, cut_lines_to_fit, hook_context_json,
    hook_output_json, json_text, outside_view_line, printed_len, refused_lines_within, render_hook,
    render_hook_at, render_hook_within,
};
pub use judge::{Judge, NullJudge, ReviewItem, Verdict, label_below_ceiling};
pub use judge_loop::{Breaker, Narrowed, RulesJudge};
pub use kind::{KIND_KEY, MemberKind};
#[cfg(kani)]
pub(crate) use labels::{ChainError, check_chain, default_cap_in, dominates_in, min_in};
pub use labels::{DEFAULT_LABELS, LabelChain};
pub use main_log::{
    MAIN_LOG_MAX_BYTES, MAIN_MERGES, MAIN_SCAN_MAX_BYTES, MainLog, parse_main_log, render_main,
};
pub use mediator::{MAX_PROPOSALS, Proposal, View as MediatorView, plan as plan_proposals};
pub use model::{
    Attribution, AuditRecord, Claim, ClaimChanges, ClaimWait, CrossingStatus, HookRun, MemberInfo,
    MemberPlace, Message, NEVER_SEEN, Posted, Principal, RefusalRecord, ReleaseNote, ReleasedClaim,
    last_seen_phrase,
};
pub use priority::{Importance, REORDERED_NOTE, is_reordered, order_by_importance};
pub use receipt::{
    MemberCursor, Receipt, Receipts, Taken, receipt_of, receipts_of, render_receipts, taken_of,
};
pub use router::{
    AskFacts, MAX_INVITES, Route, Rule, View as RouterView, plan as plan_routes, topic_room,
};
#[cfg(kani)]
pub(crate) use scope::scope_bytes_ok;
pub use scope::{
    MemberAttrs, SHARED_SCOPE, WORK_ITEM_NOUNS, canonical_claim_path, claim_scope, names_a_path,
    scopes_collide, valid_scope, work_item_name,
};
pub(crate) use screen::FloorText;
pub use screen::{MAX_SCREEN_BYTES, Screened, injection_excerpt, match_fold, screen};
pub use session_budget::{BudgetLevel, PROMPT_BUDGET_BYTES, SESSION_BUDGET_BYTES};
pub use stuck::{
    LAPSE_RECORD_CAP, LAPSE_TOTAL_CAP, LAPSED_CLAIM_MAX, LAPSED_WINDOW_SECS, StuckEvent,
    YIELD_WINDOW_SECS, claim_label, stuck_events,
};
pub use subagent_name::invokes_klatch_unnamed;
pub use summary::{
    SUMMARY_LINE, SUMMARY_MAX_BYTES, SUMMARY_MAX_LINES, SUMMARY_ROOMS, SummaryRoom, gather,
    render_summary,
};
#[cfg(test)]
pub(crate) mod claim_chars_corpus;
#[cfg(test)]
#[allow(dead_code)]
pub(crate) mod path_echo_fixture;
pub use activity::{ActivityTime, COMPACTION, Gap, gap, marks_time};
pub use fact::{fact_body, is_fact};
pub use mention_notes::{
    GONE_QUIET_SECS, QUIET_SECS, absent_names, addressee_state, gone_mentions, gone_note, is_gone,
    mention_notes,
};
pub use model_bin::{model_bin, model_bin_here};
pub use room_stats::{ROOM_STATS_TOP, RoomStats};
pub use self_stats::{
    Recent, SELF_LOOK_BACK, SelfClaim, SelfReport, SelfRoom, owed_line, own_posts, recent,
    render_self, render_self_json, self_room, state_word,
};
pub use stats_scope::{SCOPE_STATS_VERSION, STATS_SCOPE_MAX_ROOMS, ScopeStats};
#[cfg(kani)]
pub(crate) use text::safe_name_bytes;
pub use text::{
    CLAIM_ALLOWED_HIDDEN, MAX_AUDIT_TARGET, MAX_PAYLOAD_BYTES, RESERVED_NAMES, TRUNCATED,
    body_flat, body_pieces, claim_key, claim_overlaps, claim_refused, edge_space, flat,
    hidden_format, is_reserved_name, mentions, norm, overlaps, reserved_with_invisible, safe_clip,
    safe_line, safe_pieces, secs_between, shown, shown_full, shown_path, unshowable, valid_kind,
    valid_name,
};
#[cfg(kani)]
pub(crate) use toolguard::clean_bytes;
pub use toolguard::{
    Asker, EDIT_TOOLS, Held, ToolCall, ToolVerdict, clean_path, command_words, judge_tool,
    patch_targets,
};
pub use usage_stats::{
    AskCounts, ClaimCounts, ClaimHistory, Counts, GoalShapes, MachineCheckpointCounts,
    MachineStatusCounts, MemberCounts, MentionCounts, PassiveClaimCounts, RoomClass, RoomCount,
    STATUS_LINE_WORDS, StatsOptions, UsageStats, claim_class, day_of, median_and_p90, start_of_day,
    vocab,
};
pub use wait_filter::{Filter as WaitFilter, resolve_dm_targets, room_filters};
pub use wake_cap::{cut_to, fit_prefix, mentioning};
pub use wake_path::{PROMPTING_MODES, WakePath, wake_path};
pub use wake_why::WakeWhy;
