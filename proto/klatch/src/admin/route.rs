//! Which family handles each admin command, decided once and checked by the compiler (#686). `Route::from` is the
//! only match over every `AdminCmd`; each family then matches its own enum, so a new command fails to compile until
//! it is routed and a family function can never be handed a command it has no arm for.

use super::{AdminCmd, RoomPolicy};
use clap::ValueEnum;
use std::path::PathBuf;

/// A command and the family that handles it.
pub(super) enum Route {
    /// Needs only the gateway.
    Gateway(Act),
    /// Acts on the key or the store file, so needs the keystore as well.
    Keystore(Keystore),
    /// The passphrase itself and the shell that holds its unlock window (#1233).
    Gate(GateAct),
}

pub(super) enum GateAct {
    /// Set or change it: asks for the old one itself, so it is the one act that runs before a proof.
    Init,
    /// Reset it with the recovery code: also before a proof, because the passphrase is what is forgotten.
    Reset,
    Window {
        secs: Option<i64>,
        off: bool,
    },
    Shell,
}

pub(super) enum Act {
    Room(RoomAct),
    Member(MemberAct),
    Role(RoleAct),
    Policy(PolicyAct),
    Scrub(ScrubAct),
    Listing(ListingAct),
}

pub(super) enum Keystore {
    Key(KeyAct),
    Archive(ArchiveAct),
}

pub(super) enum RoomAct {
    Pause,
    Resume,
    Close { room: String },
    Reopen { room: String },
    Label { room: String, label: String },
    Canary { room: String },
    CanaryRetire { room: String },
    ReleaseClaim { room: String, path: String },
    CloseAsk { room: String, n: i64 },
    Directive { room: String, text: String },
}

pub(super) enum MemberAct {
    Remove {
        member: String,
        room: Option<String>,
        all_rooms: bool,
    },
    Allow {
        member: String,
        room: Option<String>,
        all_rooms: bool,
    },
    Clear {
        member: String,
        label: String,
    },
    GrantRooms {
        member: String,
        off: bool,
    },
    Grantor {
        room: String,
        member: String,
        off: bool,
    },
    RoomClear {
        room: String,
        member: String,
        label: Option<String>,
    },
    SshKey {
        label: String,
        member: String,
        off: bool,
    },
}

pub(super) enum RoleAct {
    Librarian { member: String, off: bool },
    Reviewer { member: String, off: bool },
    Facilitator { member: String, off: bool },
    Integrator { member: String, off: bool },
    AdminAgent { member: String, off: bool },
}

pub(super) enum PolicyAct {
    RoomCreation {
        policy: RoomPolicy,
    },
    RateLimit {
        posts: Option<usize>,
        secs: Option<i64>,
        off: bool,
        list: bool,
        member: Option<String>,
    },
    LeaseCap {
        secs: Option<i64>,
        off: bool,
    },
    LeaseGrace {
        secs: Option<i64>,
        off: bool,
    },
    CrossingCap {
        cap: Option<i64>,
        off: bool,
    },
    RoomStale {
        room: String,
        secs: Option<i64>,
        off: bool,
    },
    RoomAskLease {
        room: String,
        secs: Option<i64>,
        off: bool,
    },
    RoomAskRouting {
        room: String,
        /// `None` reads the switch back (#1716).
        state: Option<RoutingState>,
    },
    RoomRequire {
        room: String,
        spec: Option<String>,
        off: bool,
    },
    Cap {
        label: String,
    },
    Chain {
        levels: String,
    },
}

pub(super) enum ScrubAct {
    Add { name: String },
    Remove { name: String },
    List,
}

pub(super) enum ListingAct {
    Refusals { limit: usize },
    Audit { limit: usize, only: Option<String> },
    ReviewQueue { limit: usize },
}

pub(super) enum KeyAct {
    Recovery,
    Recover {
        /// Read from the terminal or standard input by the caller, never from arguments (#2246)
        code: Option<zeroize::Zeroizing<String>>,
        label: Option<String>,
    },
    SealLabel {
        label: String,
        keep_plain: bool,
    },
    RotateKey,
    RotateLabelKey {
        label: String,
    },
    Backup {
        file: PathBuf,
    },
    Restore {
        file: PathBuf,
    },
    RunArchive {
        file: PathBuf,
        run: String,
    },
    Export {
        room: String,
        json: bool,
    },
    Stats {
        room: Option<String>,
        since: Option<String>,
        top: usize,
        json: bool,
    },
}

pub(super) enum ArchiveAct {
    Retention {
        room: String,
        days: String,
    },
    Archive {
        room: Option<String>,
        all_rooms: bool,
    },
    RestoreArchive {
        file: PathBuf,
    },
    Archives,
}

impl From<AdminCmd> for Route {
    fn from(cmd: AdminCmd) -> Self {
        use AdminCmd as C;
        match cmd {
            C::Pause => Route::room(RoomAct::Pause),
            C::Resume => Route::room(RoomAct::Resume),
            C::Close { room } => Route::room(RoomAct::Close { room }),
            C::Reopen { room } => Route::room(RoomAct::Reopen { room }),
            C::ReleaseClaim { room, path } => Route::room(RoomAct::ReleaseClaim { room, path }),
            C::CloseAsk { room, n } => Route::room(RoomAct::CloseAsk { room, n }),
            C::Directive { room, text } => Route::room(RoomAct::Directive { room, text }),
            C::Label { room, label } => Route::room(RoomAct::Label { room, label }),
            C::Canary { room } => Route::room(RoomAct::Canary { room }),
            C::CanaryRetire { room } => Route::room(RoomAct::CanaryRetire { room }),
            C::Remove {
                member,
                room,
                all_rooms,
            } => Route::member(MemberAct::Remove {
                member,
                room,
                all_rooms,
            }),
            C::Allow {
                member,
                room,
                all_rooms,
            } => Route::member(MemberAct::Allow {
                member,
                room,
                all_rooms,
            }),
            C::Clear { member, label } => Route::member(MemberAct::Clear { member, label }),
            C::GrantRooms { member, off } => Route::member(MemberAct::GrantRooms { member, off }),
            C::Grantor { room, member, off } => {
                Route::member(MemberAct::Grantor { room, member, off })
            }
            C::RoomClear {
                room,
                member,
                label,
                off: _,
            } => Route::member(MemberAct::RoomClear {
                room,
                member,
                label,
            }),
            C::SshKey { label, member, off } => {
                Route::member(MemberAct::SshKey { label, member, off })
            }
            C::Librarian { member, off } => Route::role(RoleAct::Librarian { member, off }),
            C::Reviewer { member, off } => Route::role(RoleAct::Reviewer { member, off }),
            C::Facilitator { member, off } => Route::role(RoleAct::Facilitator { member, off }),
            C::Integrator { member, off } => Route::role(RoleAct::Integrator { member, off }),
            C::AdminAgent { member, off } => Route::role(RoleAct::AdminAgent { member, off }),
            C::RoomCreation { policy } => Route::policy(PolicyAct::RoomCreation { policy }),
            C::RateLimit {
                posts,
                secs,
                off,
                list,
                member,
            } => Route::policy(PolicyAct::RateLimit {
                posts,
                secs,
                off,
                list,
                member,
            }),
            C::LeaseCap { secs, off } => Route::policy(PolicyAct::LeaseCap { secs, off }),
            C::LeaseGrace { secs, off } => Route::policy(PolicyAct::LeaseGrace { secs, off }),
            C::CrossingCap { cap, off } => Route::policy(PolicyAct::CrossingCap { cap, off }),
            C::RoomStale { room, secs, off } => {
                Route::policy(PolicyAct::RoomStale { room, secs, off })
            }
            C::RoomAskLease { room, secs, off } => {
                Route::policy(PolicyAct::RoomAskLease { room, secs, off })
            }
            C::RoomAskRouting { room, state } => {
                Route::policy(PolicyAct::RoomAskRouting { room, state })
            }
            C::RoomRequire { room, spec, off } => {
                Route::policy(PolicyAct::RoomRequire { room, spec, off })
            }
            C::Cap { label } => Route::policy(PolicyAct::Cap { label }),
            C::Chain { levels } => Route::policy(PolicyAct::Chain { levels }),
            C::ScrubAdd { name, .. } => Route::scrub(ScrubAct::Add { name }),
            C::ScrubRemove { name } => Route::scrub(ScrubAct::Remove { name }),
            C::ScrubList => Route::scrub(ScrubAct::List),
            C::InitPassphrase => Route::Gate(GateAct::Init),
            C::ResetPassphrase => Route::Gate(GateAct::Reset),
            C::UnlockWindow { secs, off } => Route::Gate(GateAct::Window { secs, off }),
            C::Shell => Route::Gate(GateAct::Shell),
            C::Refusals { limit } => Route::listing(ListingAct::Refusals { limit }),
            C::Audit { limit, action } => Route::listing(ListingAct::Audit {
                limit,
                only: action,
            }),
            C::ReviewQueue { limit } => Route::listing(ListingAct::ReviewQueue { limit }),
            C::Recovery => Route::key(KeyAct::Recovery),
            C::Recover { label, .. } => Route::key(KeyAct::Recover { code: None, label }),
            C::SealLabel { label, keep_plain } => {
                Route::key(KeyAct::SealLabel { label, keep_plain })
            }
            C::RotateKey => Route::key(KeyAct::RotateKey),
            C::RotateLabelKey { label } => Route::key(KeyAct::RotateLabelKey { label }),
            C::Backup { file } => Route::key(KeyAct::Backup { file }),
            C::Restore { file } => Route::key(KeyAct::Restore { file }),
            C::RunArchive { file, run } => Route::key(KeyAct::RunArchive { file, run }),
            C::Export { room, json } => Route::key(KeyAct::Export { room, json }),
            C::Stats {
                room,
                since,
                top,
                json,
            } => Route::key(KeyAct::Stats {
                room,
                since,
                top,
                json,
            }),
            C::Retention { room, days } => Route::archive(ArchiveAct::Retention { room, days }),
            C::Archive { room, all_rooms } => {
                Route::archive(ArchiveAct::Archive { room, all_rooms })
            }
            C::RestoreArchive { file } => Route::archive(ArchiveAct::RestoreArchive { file }),
            C::Archives => Route::archive(ArchiveAct::Archives),
        }
    }
}

impl Route {
    fn room(a: RoomAct) -> Self {
        Route::Gateway(Act::Room(a))
    }
    fn member(a: MemberAct) -> Self {
        Route::Gateway(Act::Member(a))
    }
    fn role(a: RoleAct) -> Self {
        Route::Gateway(Act::Role(a))
    }
    fn policy(a: PolicyAct) -> Self {
        Route::Gateway(Act::Policy(a))
    }
    fn scrub(a: ScrubAct) -> Self {
        Route::Gateway(Act::Scrub(a))
    }
    fn listing(a: ListingAct) -> Self {
        Route::Gateway(Act::Listing(a))
    }
    fn key(a: KeyAct) -> Self {
        Route::Keystore(Keystore::Key(a))
    }
    fn archive(a: ArchiveAct) -> Self {
        Route::Keystore(Keystore::Archive(a))
    }
}

/// The three words `room-ask-routing` takes (#1460); nothing else reaches the policy key.
#[derive(Clone, Copy, ValueEnum)]
pub enum RoutingState {
    On,
    Off,
    Default,
}

impl RoutingState {
    /// `Some(true)` on, `Some(false)` off, `None` the default.
    pub(super) fn as_option(self) -> Option<bool> {
        match self {
            Self::On => Some(true),
            Self::Off => Some(false),
            Self::Default => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::admin::AdminCmd;

    fn family(cmd: AdminCmd) -> &'static str {
        match Route::from(cmd) {
            Route::Gateway(Act::Room(_)) => "room",
            Route::Gateway(Act::Member(_)) => "member",
            Route::Gateway(Act::Role(_)) => "role",
            Route::Gateway(Act::Policy(_)) => "policy",
            Route::Gateway(Act::Scrub(_)) => "scrub",
            Route::Gateway(Act::Listing(_)) => "listing",
            Route::Keystore(Keystore::Key(_)) => "key",
            Route::Keystore(Keystore::Archive(_)) => "archive",
            Route::Gate(_) => "passphrase",
        }
    }

    fn room(name: &str) -> String {
        name.to_string()
    }

    #[test]
    fn room_commands_route_to_the_room_family() {
        assert_eq!(family(AdminCmd::Pause), "room");
        assert_eq!(family(AdminCmd::Resume), "room");
        assert_eq!(family(AdminCmd::Close { room: room("r") }), "room");
        assert_eq!(family(AdminCmd::Reopen { room: room("r") }), "room");
        assert_eq!(family(AdminCmd::Canary { room: room("r") }), "room");
    }

    #[test]
    fn member_and_role_commands_route_apart() {
        let remove = AdminCmd::Remove {
            member: "m".into(),
            room: Some(room("r")),
            all_rooms: false,
        };
        assert_eq!(family(remove), "member");
        let librarian = AdminCmd::Librarian {
            member: "m".into(),
            off: false,
        };
        assert_eq!(family(librarian), "role");
        let facilitator = AdminCmd::Facilitator {
            member: "m".into(),
            off: false,
        };
        assert_eq!(family(facilitator), "role");
        let admin = AdminCmd::AdminAgent {
            member: "m".into(),
            off: true,
        };
        assert_eq!(family(admin), "role");
    }

    #[test]
    fn policy_scrub_and_listing_commands_route_to_their_families() {
        assert_eq!(family(AdminCmd::Cap { label: "l".into() }), "policy");
        assert_eq!(family(AdminCmd::ScrubList), "scrub");
        assert_eq!(
            family(AdminCmd::Audit {
                limit: 1,
                action: None
            }),
            "listing"
        );
        assert_eq!(family(AdminCmd::Refusals { limit: 1 }), "listing");
    }

    #[test]
    fn keystore_commands_split_into_key_and_archive() {
        assert_eq!(family(AdminCmd::RotateKey), "key");
        assert_eq!(family(AdminCmd::Recovery), "key");
        assert_eq!(family(AdminCmd::Archives), "archive");
        let archive = AdminCmd::Archive {
            room: None,
            all_rooms: true,
        };
        assert_eq!(family(archive), "archive");
    }

    #[test]
    fn release_claim_and_close_ask_parse_after_a_double_dash_and_route_to_the_room_family() {
        use clap::Parser;
        #[derive(Parser)]
        struct Cli {
            #[command(subcommand)]
            cmd: AdminCmd,
        }
        let c = Cli::try_parse_from(["x", "release-claim", "--", "lobby", "src/x.rs"]).unwrap();
        assert_eq!(family(c.cmd), "room");
        match Cli::try_parse_from(["x", "release-claim", "--", "-r", "-p"])
            .unwrap()
            .cmd
        {
            AdminCmd::ReleaseClaim { room, path } => {
                assert_eq!((room.as_str(), path.as_str()), ("-r", "-p"))
            }
            _ => panic!("not release-claim"),
        }
        let c = Cli::try_parse_from(["x", "close-ask", "--", "lobby", "7"]).unwrap();
        match &c.cmd {
            AdminCmd::CloseAsk { room, n } => assert_eq!((room.as_str(), *n), ("lobby", 7)),
            _ => panic!("not close-ask"),
        }
        assert_eq!(family(c.cmd), "room");
        for bad in [
            &["release-claim", "lobby"][..],
            &["release-claim", "lobby", "a", "b"],
            &["close-ask", "lobby"],
            &["close-ask", "lobby", "x"],
            &["close-ask", "lobby", "0"],
            &["close-ask", "lobby", "-1"],
        ] {
            let argv = std::iter::once("x").chain(bad.iter().copied());
            assert!(Cli::try_parse_from(argv).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn room_ask_routing_takes_only_three_words_and_routes_as_policy() {
        use clap::Parser;
        #[derive(Parser)]
        struct Cli {
            #[command(subcommand)]
            cmd: AdminCmd,
        }
        for (word, expect) in [("on", Some(true)), ("off", Some(false)), ("default", None)] {
            let c = Cli::try_parse_from(["x", "room-ask-routing", "lobby", word]).unwrap();
            match c.cmd {
                AdminCmd::RoomAskRouting { room, state } => {
                    assert_eq!(room, "lobby");
                    assert_eq!(state.unwrap().as_option(), expect);
                }
                _ => panic!("not room-ask-routing"),
            }
        }
        for bad in ["maybe", "OFF", "", "off ", "--off"] {
            assert!(
                Cli::try_parse_from(["x", "room-ask-routing", "lobby", bad]).is_err(),
                "{bad:?}"
            );
        }
        // no value is the read (#1716)
        let c = Cli::try_parse_from(["x", "room-ask-routing", "lobby"]).unwrap();
        match c.cmd {
            AdminCmd::RoomAskRouting { room, state } => {
                assert_eq!(room, "lobby");
                assert!(state.is_none());
            }
            _ => panic!("not room-ask-routing"),
        }
    }
}
