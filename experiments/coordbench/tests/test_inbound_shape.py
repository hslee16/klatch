"""The real inbound message event shape (#1528, item 2), against the saved msgprobe streams (real claude 2.1.331 -p sessions
of 2026-11-23, home path scrubbed, init cut to its tools) and the real B1 pilot run. A message delivered to a -p session shows
in its stream as ONE command_lifecycle event with state "started" and one with state "completed" (same command_uuid), and the
message text is not in the stream at all. So an inbound event is counted from the started event, its size is unknown (counted
apart, never as zero characters of context), and a stream without delivery shows 0. Nothing runs a model."""
import json
import os
import unittest

from helpers import BENCH
import ctxcount
import streams

FIX = os.path.join(BENCH, "tests", "fixtures")
DELIVERED = ("shared-a", "shared-b", "separate-home-b")
NOT_DELIVERED = ("separate-home-a", "separate-config-a", "separate-config-b")


def parse(path):
    return streams.parse_stream_file(os.path.join(FIX, path))


def lifecycle(state, uuid="c1"):
    return json.dumps({"type": "command_lifecycle", "command_uuid": uuid, "state": state, "uuid": "u-" + state, "session_id": "S"})


ASST = json.dumps({"type": "assistant", "message": {"id": "m0", "role": "assistant", "content": [{"type": "text", "text": "go"}]}})


class RecordedStreams(unittest.TestCase):
    def test_a_delivered_message_is_one_inbound_event(self):
        for name in DELIVERED:
            self.assertEqual(parse("msgprobe/%s.jsonl" % name)["inbound_events"], 1, name)

    def test_the_size_is_unknown_not_zero(self):
        for name in DELIVERED:
            s = parse("msgprobe/%s.jsonl" % name)
            self.assertEqual(s["inbound_unsized_events"], 1, name)
            self.assertEqual(s["coord_context_parts"]["inbound"], 0, name)

    def test_a_stream_without_delivery_shows_zero(self):
        for name in NOT_DELIVERED:
            s = parse("msgprobe/%s.jsonl" % name)
            self.assertEqual((s["inbound_events"], s["inbound_unsized_events"]), (0, 0), name)

    def test_the_pilot_b1_streams_without_a_send_show_zero(self):
        for name in ("a", "b"):
            self.assertEqual(parse("pilot-b1/%s.stream.jsonl" % name)["inbound_events"], 0, name)

    def test_the_record_object_carries_both_counts(self):
        rec = ctxcount.context_record({n: parse("msgprobe/shared-%s.jsonl" % n) for n in "ab"})
        self.assertEqual(rec["inbound_events"], 2)
        self.assertEqual(rec["inbound_unsized_events"], 2)


class Synthetic(unittest.TestCase):
    def test_only_started_counts_and_each_command_once(self):
        self.assertEqual(streams.parse_stream([ASST, lifecycle("started"), lifecycle("completed")])["inbound_events"], 1)
        s = streams.parse_stream([ASST, lifecycle("started", "c1"), lifecycle("started", "c1"), lifecycle("completed", "c1"),
                                  lifecycle("started", "c2"), lifecycle("completed", "c2")])
        self.assertEqual(s["inbound_events"], 2)

    def test_a_completed_event_alone_is_not_an_inbound_message(self):
        self.assertEqual(streams.parse_stream([ASST, lifecycle("completed")])["inbound_events"], 0)

    def test_a_k_arm_stream_with_hook_events_shows_zero(self):
        hook = json.dumps({"type": "system", "subtype": "hook_response", "hook_event": "PostToolUse", "output": "digest"})
        s = streams.parse_stream([ASST, hook])
        self.assertEqual((s["inbound_events"], s["inbound_unsized_events"]), (0, 0))

    def test_a_text_fallback_event_is_sized_and_not_unsized(self):
        user = json.dumps({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": "hello"}]}})
        s = streams.parse_stream([ASST, user])
        self.assertEqual((s["inbound_events"], s["inbound_unsized_events"], s["coord_context_parts"]["inbound"]), (1, 0, 5))


if __name__ == "__main__":
    unittest.main()
