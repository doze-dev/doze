#!/bin/sh
# Records what a real Docker engine does for a table of `docker run` cases, as JSON under golden/.
# Needs a running engine and python3 (standard library only). Everything it creates is named doze-rs-* and is
# removed again. Usage: tests/oracle/run.sh [case-name-prefix ...]
set -eu
exec python3 "$(dirname "$0")/oracle.py" "$@"
