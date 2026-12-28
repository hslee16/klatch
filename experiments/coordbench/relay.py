"""Copy an agent's stdout into its stream log and note when each line arrived (#2964).

The watch loop reads the logs in passes, a fixed order of sessions per pass, so its own clock says when a line was READ. A
relay thread per session is woken by the write itself, so its clock says when the line was written, however late the loop is."""
import threading
import time

# How long the first pass after a session's process ended waits for the rest of its pipe. A child the agent left behind can
# hold the pipe open for good, so this is waited once.
DRAIN_S = 2.0


class Relay:
    def __init__(self, pipe, path):
        self.times = []  # time.monotonic() of each complete line, in file order
        self.drained = False
        self.thread = threading.Thread(target=self.copy, args=(pipe, open(path, "wb")), daemon=True)
        self.thread.start()

    def copy(self, pipe, log):
        with pipe, log:
            for line in iter(pipe.readline, b""):
                if line.endswith(b"\n"):
                    self.times.append(time.monotonic())  # before the write: a reader of the line finds its time
                log.write(line)
                log.flush()

    def drain(self):
        if not self.drained:
            self.thread.join(DRAIN_S)
            self.drained = True
