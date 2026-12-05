#!/bin/bash
# check.sh CHECKOUT: the hidden checker of handoffreview. Prints {"checks": [...]} and exits 0 when it could run.
exec python3 -I "$(dirname "$0")/check.py" "$1"
