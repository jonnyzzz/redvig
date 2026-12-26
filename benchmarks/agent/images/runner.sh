#!/bin/sh
# Runs inside of a fresh container: one prompt, one agent, a time limit.
# Usage: runner.sh SECONDS
mkdir -p /out
date +%s.%N > /out/start
timeout -k 20 "$1" kilo run --auto --format json --title bench "$(cat /out/prompt.md)" \
  < /dev/null > /out/events.jsonl 2> /out/stderr.txt
echo $? > /out/exit
date +%s.%N > /out/end
