#!/usr/bin/env bash
# mem.sh <pid>...: PSS + SwapPss (kB) per pid and summed.
total=0
for p in "$@"; do
  v=$(awk '/^(Pss|SwapPss):/{s+=$2} END{print s+0}' "/proc/$p/smaps_rollup" 2>/dev/null)
  echo "pid $p: ${v} kB"
  total=$((total + v))
done
echo "total: ${total} kB"
