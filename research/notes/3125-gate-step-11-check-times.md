Where the time of gate step 11 goes, check by check (2026-12-19, ticket #3125)
The release and shell checks are the largest step of the local gate (470 s when the script tests are skipped, 940 to 1,050 s when they run) and ran as one serial list. `GATE_CHECK_TIMES=<file>` (#3105) now records one line per check run through the gate watchdog: seconds, exit status, one minute load average and the command. This note is the first full record, from one gate run on a change that touches a script, so every check ran.

### The record

71 checks, 1,016 s of the 1,033 s step. By group: the script tests of `proto/scripts` 661 s, the checks and tests of `release/` 151 s, everything else (the Python client tests, experiments, recipes, shellcheck, actionlint) 204 s. The load average read between 1.8 and 5.1 while they ran.

| seconds | check |
|---|---|
| 144 | proto/scripts/test-integrator.sh |
| 109 | Python client tests (clients/python) |
| 106 | proto/scripts/test-gh-watch.sh |
| 95 | proto/scripts/test-ask-supervisor.sh |
| 65 | proto/scripts/test-gh-watch-supervise.sh |
| 65 | proto/scripts/test-team.sh |
| 63 | proto/scripts/test-sweep.sh |
| 51 | proto/scripts/test-integrator-batch.sh |
| 36 | release/test-rehearse-assemble.sh |
| 30 | experiments/dm-adoption/test-dm-adoption.sh |

The eight largest are about 700 s, 69 percent of the step. None of the other 63 checks took more than 30 s.

### What it says about running checks side by side

The checks are independent shell scripts that each make their own temporary directories, and the load stayed under the cap of the load guard (twice the cores) during all of them, so two at a time fits the #2629 rule. The risk is not the load but shared state: a test that uses a fixed port, a fixed path outside its temporary directory, or the real home. That has to be checked per script before two of them overlap, and the first experiment should overlap only the eight largest, compare the gate time and the load column before and after, and keep the rest serial.

The decision to do that belongs to the owner (it touches the load rule); this note only supplies the measurement the owner asked for.
