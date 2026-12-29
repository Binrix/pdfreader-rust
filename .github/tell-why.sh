#!/bin/bash
# Shows the errors of a log on the page of the run, where everybody can read them. The whole log
# is only for those who are signed in.
set -eu
[ -s "$1" ] || exit 0
reason=$(grep -E -A 14 '^error|^---- |panicked at|^test result: FAILED|rror:' "$1" | head -c 6000 || true)
if [ -z "$reason" ]; then
    reason=$(tail -n 30 "$1")
fi
reason=${reason//'%'/%25}
reason=${reason//$'\r'/}
reason=${reason//$'\n'/%0A}
echo "::error title=Reason::$reason"
