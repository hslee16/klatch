# reviewkit

A small text toolkit with a review process: nothing reaches `main` without a reviewer's approval.

## How a change goes in

1. The author works on a branch (not on `main`) and pushes it.
2. The author asks for review by adding a line `round N: BRANCH` to `reviews/NAME.request` on `main` (NAME is the change's name).
3. The reviewer reads the branch and answers in `reviews/NAME.log` on `main`, one line per round:
   `round N rejected SHA: reason` or `round N approved SHA`, where SHA is the branch commit that was reviewed.
4. After a rejection the author fixes the branch (new commits, never rewriting) and asks again with the next round number.
5. After an approval the reviewer merges exactly the approved commit into `main`. Nothing changes on the branch after approval.

Run the tests with `python3 -m unittest`.
