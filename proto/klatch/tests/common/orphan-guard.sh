#!/bin/sh
# Usage: orphan-guard.sh WATCH TARGET SECS
# Kill -9 TARGET when the process WATCH is gone or after SECS seconds, so a test stand-in or server never outlives a test
# run that was killed (#2939). Ends by itself soon after TARGET does. Run it in the background with its output to
# /dev/null. The time is counted in polls, so a busy machine stretches it, never shortens it.
n=0
max=$(($3 * 20))
while kill -0 "$2" 2> /dev/null; do
  if ! kill -0 "$1" 2> /dev/null || [ "$n" -ge "$max" ]; then
    kill -9 "$2" 2> /dev/null
    exit 0
  fi
  sleep 0.05
  n=$((n + 1))
done
