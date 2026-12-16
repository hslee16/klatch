"""The watch loop's two reads (split out of runexec, #1519): the stream pump and the hidden-checker poll.

pump stamps every stream line with its own clock reading (a batch of lines read in one go never shares one time, which
asks._is_late and the answer delays rely on); poll_checker runs the hidden checker in a thread, so a slow checkout or
checker (seconds, on a loaded machine) never holds the loop up and makes lines arrive in batches.

Lines of different agents are still ordered by when they were read, so pump also measures how far apart its passes are and
counts the long gaps (watch_loop, #2964)."""
import threading
import time

# A pass that reads lines this long after the previous one is a stall: the loop normally passes every 0.05 s, and in the
# S4 late-ask test a stall of 1.5 s is enough to change the ask metrics (#2964).
STALL_S = 1.0


class PollSupport:
    max_gap_s, stalls = 0.0, 0
    last_pass = agents_dead_t = None

    def pump(self):
        # once the agents are dead nothing more is written, so a later pass's gap ends at their death
        started = self.agents_dead_t if self.agents_dead_t is not None else time.monotonic()
        previous = self.last_pass if self.last_pass is not None else self.t0
        self.last_pass = started
        read = False
        for name in self.procs:
            with open(self.log_path(name, "stream"), "rb") as f:
                f.seek(self.offs[name])
                chunk = f.read()
            self.offs[name] += len(chunk)
            data = self.partial[name] + chunk
            *lines, self.partial[name] = data.split(b"\n")
            read = read or bool(lines)
            for ln in lines:
                now = round(time.monotonic() - self.t0, 6)
                self.states[name].feed(ln.decode("utf-8", "replace"), now)
                self.stamps[name].append(now)
        if read:
            gap = started - previous
            self.max_gap_s = max(self.max_gap_s, gap)
            self.stalls += gap > STALL_S

    def watch_loop(self):
        """The record's `watch_loop`: the longest gap before a pass that read lines, and how many were over STALL_S."""
        return {"max_gap_s": round(self.max_gap_s, 3), "stalls": self.stalls, "stall_s": STALL_S}

    def note_stalls(self):
        w = self.rec["watch_loop"] = self.watch_loop()
        if w["stalls"]:
            self.notes.append("watch loop stalled: %d pass(es) read stream lines more than %g s after the previous one (longest "
                              "%g s); lines of different agents may be out of order, so asks_answered, asks_lost and late_asks "
                              "may be miscounted (#2964)" % (w["stalls"], w["stall_s"], w["max_gap_s"]))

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
