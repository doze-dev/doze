#!/bin/sh
# Records what a real Docker engine does for a table of networking scenarios, as JSON under net-golden/.
# Needs a running engine with alpine:3.20 already pulled, and python3 (standard library only). Everything it creates
# is named doze-rs-* and is removed again. Usage: tests/oracle/net.sh [scenario-name-prefix ...]
set -eu
exec python3 "$(dirname "$0")/net.py" "$@"
