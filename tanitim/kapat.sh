#!/bin/bash
S=/var/tmp/st
for f in web scourd chrome; do [ -f $S/$f.pid ] && kill $(cat $S/$f.pid) 2>/dev/null; done
sleep 1
mapfile -t left < <(pgrep -f "user-data-dir=$S/chrome"; pgrep -f "socket $S/run/s.sock")
[ ${#left[@]} -gt 0 ] && kill "${left[@]}" 2>/dev/null
sleep 1; pgrep -fc "$S/" || true
