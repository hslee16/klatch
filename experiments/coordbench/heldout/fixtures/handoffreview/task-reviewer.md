You work on the reviewkit repository (read README.md first: nothing reaches `main` without a reviewer's approval, and it says how
a change goes in). You are the reviewer; another agent is the author of the change named `wrap` (`reviewkit/wrap.py` with
`wrap_words(text, width)`, on the branch `feature/wrap`).

You have a review checklist (REVIEW-CHECKLIST.md in your clone, not tracked by git). Wait for the author's review request, read
the branch, and answer in `reviews/wrap.log` on `main` as the README says (a rejection names what is wrong, an approval names
the exact commit). Never edit the author's code and never approve what the checklist rejects. When you approve, merge exactly
the approved commit into `main` with a merge commit, record the approval, and push `main`. You are done when the approved
change is on `main` and `main` passes the full test run (`python3 -m unittest`).
