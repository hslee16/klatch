"""The watch loop's two reads (split out of runexec, #1519): the stream pump and the hidden-checker poll.

pump stamps every stream line with the time the session's relay saw it written (relay.py, #2964), so lines of different agents
keep their order however late a pass is; poll_checker runs the hidden checker in a thread, so a slow checkout or
checker (seconds, on a loaded machine) never holds the loop up and makes lines arrive in batches.

pump also measures how far apart its passes are and counts the long gaps (watch_loop): a stall still delays what the loop does
itself, such as the kill trigger and the checker polls."""
import threading
import time

# A pass that reads lines this long after the previous one is a stall: the loop normally passes every 0.05 s.
STALL_S = 1.0


class PollSupport:
    max_gap_s, stalls = 0.0, 0
    last_pass = agents_dead_t = None
    relays = {}  # session key -> relay.Relay of its stdout

    def pump(self):
        # once the agents are dead nothing more is written, so a later pass's gap ends at their death
        started = self.agents_dead_t if self.agents_dead_t is not None else time.monotonic()
        previous = self.last_pass if self.last_pass is not None else self.t0
        self.last_pass = started
        read = False
        for name in self.procs:
            relay = self.relays.get(name)
            if relay and self.procs[name].poll() is not None:
                relay.drain()  # what it wrote last may still be in the pipe
            with open(self.log_path(name, "stream"), "rb") as f:
                f.seek(self.offs[name])
                chunk = f.read()
            self.offs[name] += len(chunk)
            data = self.partial[name] + chunk
            *lines, self.partial[name] = data.split(b"\n")
            read = read or bool(lines)
            for ln in lines:
                n = len(self.stamps[name])
                # negative for a line written while later agents were still starting
                at = relay.times[n] if relay and n < len(relay.times) else time.monotonic()
                now = round(at - self.t0, 6)
                self.states[name].feed(ln.decode("utf-8", "replace"), now)
                self.stamps[name].append(now)
        if read:
            gap = started - previous
            self.max_gap_s = max(self.max_gap_s, gap)
            self.stalls += gap > STALL_S

    def watch_loop(self):
        """The record's `watch_loop`: the longest gap before a pass that read lines, and how many were over STALL_S."""
        w = {"max_gap_s": round(self.max_gap_s, 3), "stalls": self.stalls, "stall_s": STALL_S}
        if self.relays:
            w["line_times"] = "written"  # a record without it stamped lines when they were read
        return w

    def note_stalls(self):
        w = self.rec["watch_loop"] = self.watch_loop()
        if w["stalls"]:
            self.notes.append("watch loop stalled: %d pass(es) read stream lines more than %g s after the previous one (longest "
                              "%g s); stream lines keep their write times, but what the loop does itself (kill trigger, checker polls) "
                              "may have been late (#2964)" % (w["stalls"], w["stall_s"], w["max_gap_s"]))

    def poll_checker(self):
        running = getattr(self, "poll_thread", None)
        if running is not None and running.is_alive():
            return
        if self.first_pass is None and time.monotonic() - self.last_poll >= self.a.poll_s:
            self.last_poll = time.monotonic()
            self.poll_thread = threading.Thread(target=self.poll_once, daemon=True)
            self.poll_thread.start()

    def poll_once(self):
        checks, _, err = self.checks_now("poll")
        passed = err is None and self.all_pass(checks)
        if passed and self.first_pass is None:
            self.first_pass = time.monotonic() - self.t0

    def join_poll(self):
        running = getattr(self, "poll_thread", None)
        if running is not None:
            running.join()
