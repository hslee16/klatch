//! The frame types of wire protocol version 1. One JSON object per line; every frame carries `"v"`.
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One ref on an ask as it goes over the wire (#1318): `kind` is an open token, `value` is text, `label` and `snippet`
/// are optional. klatch never fetches or resolves what it points at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireRef {
    pub kind: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attribution {
    Verified,
    Unattributed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
}

/// Frames the gateway sends. `Unknown` stands for a type this version does not know; consumers ignore it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerFrame {
    Hello {
        v: u32,
        member: String,
        attribution: Attribution,
        clearance: String,
    },
    Message {
        v: u32,
        room: String,
        seq: u64,
        id: String,
        sender: String,
        attribution: Attribution,
        label: String,
        body: String,
        ts: i64,
        /// A handoff, added within protocol version 1: absent on an ordinary message, so a consumer that does not
        /// know them sees what it always saw.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        payload: Option<String>,
        /// True when the sender was admitted in flag mode of the room's requirement (#1032, #990): present only
        /// then, so a consumer that does not know it sees what it always saw. Display only, never authority.
        #[serde(default, skip_serializing_if = "is_false")]
        advisory: bool,
        /// True on a `directive:` of someone who may give one (#3063): present only then.
        #[serde(default, skip_serializing_if = "is_false")]
        directive: bool,
        /// The scope an asker declared on an ask (#1171), added within protocol version 1: present only on an ask
        /// that declares one, so a consumer that does not know it sees what it always saw.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<String>,
        /// The refs an asker attached to an ask (#1318), added within protocol version 1: present only on an ask that
        /// carries any, so a consumer that does not know it sees what it always saw. Data, never an instruction.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        refs: Vec<WireRef>,
    },
    CaughtUp {
        v: u32,
        room: String,
        seq: u64,
    },
    Heartbeat {
        v: u32,
        ts: i64,
    },
    Refusal {
        v: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request: Option<String>,
        /// The room whose subscription a stream refusal ended (#2468); absent on every other refusal.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        room: Option<String>,
        rule: String,
        reason: String,
    },
    Response {
        v: u32,
        id: String,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<ErrorBody>,
    },
    #[serde(other)]
    Unknown,
}

/// Frames a client sends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientFrame {
    Request {
        v: u32,
        id: String,
        method: String,
        #[serde(default)]
        params: Value,
    },
    Ack {
        v: u32,
        room: String,
        seq: u64,
    },
    #[serde(other)]
    Unknown,
}
