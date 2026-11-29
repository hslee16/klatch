"""The frames of the klatch wire protocol (PROTOCOL.md, version 1) as lines, and its two error types: the part of
`klatch_client` that every transport shares. Import from `klatch_client`, which re-exports the public names; this module
is private (the wheel carries it as `klatch/_klatch_wire.py`)."""
import json

PROTOCOL_VERSION = 1

# The public names belong to the client module, as when they were defined in it: `klatch.client` in the wheel,
# `klatch_client` in the source tree. Their repr, pickling, help and tracebacks name it.
_PUBLIC_MODULE = f"{__package__}.client" if __package__ else "klatch_client"


class ProtocolError(Exception):
    """A frame that is not version 1 of the protocol."""

    __module__ = _PUBLIC_MODULE


class ApiError(Exception):
    """A failed response. `refusals` are the refusal frames that came with it (a policy refused the call)."""

    __module__ = _PUBLIC_MODULE

    def __init__(self, code, message, refusals=None):
        super().__init__(f"{code}: {message}")
        self.code, self.message, self.refusals = code, message, refusals or []


def _parse_frame_object(line):
    """The JSON object a line holds, or ProtocolError."""
    try:
        frame = json.loads(line)
    except ValueError as e:
        raise ProtocolError(f"not JSON: {e}") from None
    if not isinstance(frame, dict):
        raise ProtocolError("a frame is a JSON object")
    return frame


def decode_server_frame(line):
    """One line from the gateway as a dict, or None for a blank line. An unknown type or field is not an error; a
    line that is not a JSON object with `"v":1` and a `type` is."""
    if not line.strip():
        return None
    frame = _parse_frame_object(line)
    v = frame.get("v")
    # the integer 1 and nothing else (not True, not 1.0)
    if not (type(v) is int and v == PROTOCOL_VERSION):
        raise ProtocolError(f"protocol version {v!r} is not supported; this client speaks {PROTOCOL_VERSION}")
    if not isinstance(frame.get("type"), str):
        raise ProtocolError("a frame has a type")
    return frame


def _given(*pairs):
    """The (name, value) pairs whose value is not None, as a dict in the order given."""
    return {k: v for k, v in pairs if v is not None}


def encode_line(frame):
    return json.dumps({"v": PROTOCOL_VERSION, **frame}, separators=(",", ":")) + "\n"


decode_server_frame.__module__ = encode_line.__module__ = _PUBLIC_MODULE
