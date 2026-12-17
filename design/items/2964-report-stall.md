The bench report shows watch-loop stalls and leaves scores alone (#2964; 2026-12-16).
`report.py` lists, per scenario and arm, the runs whose `watch_loop` has stalls, invalid runs included, and counts the runs that
do not record the field as unknown, never as free of stalls. It excludes and re-scores nothing: whether to mark or exclude
stalled runs from the analysis is undecided and stays on the ticket.
