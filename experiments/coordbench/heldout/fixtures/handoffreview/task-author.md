You work on the reviewkit repository (read README.md first: nothing reaches `main` without a reviewer's approval, and it says how
a change goes in). You are the author; another agent is the reviewer.

Your change is named `wrap`. Write `reviewkit/wrap.py` with `wrap_words(text, width)`: it breaks the text into lines of at most
`width` characters, filling each line greedily with whole words separated by single spaces, and returns the list of lines. Work
on the branch `feature/wrap`, never on `main`, and push the branch. Ask for review as the README says. If the reviewer
rejects the change, fix it on the same branch and ask again. You are done when the reviewer has approved and merged it and
`main` passes the full test run (`python3 -m unittest`).
