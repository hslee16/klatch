# Held-out scenarios (#1462, SPEC section 16)

This directory holds the held-out scenarios: scenarios that are run only at a release milestone and are never used to tune
klatch. Read SPEC section 16 first. If you build or tune klatch, do not open the files below this one.

Four scenarios were written on 2026-12-05 (owner decision on #1462) by an agent that had not read the dev fixtures, checkers or
scenario files. Its only sources were the loader (`heldout.py`), the fixture and scenario format documentation, the fake-agent
interface and the SPEC scenario titles and style. Each has a fixture (task texts, template, reference solution, fake-agent
script), a hidden checker, a scenario file with named failure modes, and tests in `tests/test_heldout_scenarios.py`. The tests
read these files by design; they are the harness's own.

Layout, the same as the dev set so the harness loads both the same way:

- `fixtures/<name>/` the fixture (task texts, setup, reference solution)
- `checks/<checker>/` the hidden checkers
- `scenarios/<name>.json` the scenario files
- `retired.json` the ledger of retired scenarios (a list of `{scenario, retired_on, reason}`); a name in it can never be held-out again

The discipline (SPEC 16.2):

1. Only the harness reads this directory: `run.py --heldout NAME --suite-id release-<version>`. A tuning run
   (`--fixture NAME` of a name here, or `--fixtures-dir` pointing here) is refused, and so is `--heldout` in any suite that is
   not a release suite.
2. Builders of klatch are not briefed on the contents and do not open these files. The owner adds a Claude Code permissions
   deny entry for `experiments/coordbench/heldout/**` for builder sessions (an agent never edits settings).
3. Nothing outside this directory names a held-out scenario id (tests guard `proto/` and `design/`).
4. The seed of a held-out fixture is drawn at run time and recorded in the run record (`seed`) and in `suite.json`.
5. A failure on a held-out scenario is reported as it is. The fixture is never changed to chase it. If anyone looks at a
   held-out scenario in detail to understand a failure, the scenario is retired (SPEC 16.3) and a new one replaces it.

Retiring: `python3 -c "import heldout; heldout.retire('experiments/coordbench/heldout', NAME, REASON, 'YYYY-MM-DD')"`
from `experiments/coordbench`, then a human moves the retired scenario's files into the dev directories (it becomes a dev
scenario) and a replacement is written by someone who has not read it.

Who writes the held-out scenarios is settled for these four (a fresh agent, owner decision 2026-12-05); SPEC 16.6 keeps the
open question of how many scenarios make "the held-out set". Replacements for a retired scenario are written the same way.
