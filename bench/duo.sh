#!/usr/bin/env bash
# Several races of one size on the same day, against each size of server: `docs/BENCHMARK.md`.
#   RACES=2 SIZE=3000 bench/duo.sh
# One store, one set of servers, and a load of its own for each race, all at once.
set -euo pipefail
cd "$(dirname "$0")"
BENCH_DIR=${BENCH_DIR:-/fast/bench}
RACES=${RACES:-2}
SIZE=${SIZE:-3000}
SERVERS=${SERVERS:-"0.5:1g:1 0.5:1g:2 1:2g:1"}
SECONDS_EACH=${SECONDS_EACH:-180}
OUT=${OUT:-$BENCH_DIR/results}
export REDIS_MEMORY=${REDIS_MEMORY:-6g}
mkdir -p "$BENCH_DIR/data" "$OUT"
name="${RACES}x${SIZE}"
snapshot="$BENCH_DIR/data/$name.rdb"

if [ ! -f "$snapshot" ]; then
  echo "== building $RACES races of $SIZE"
  ./stack.sh up 4 6g 1
  for n in $(seq 1 "$RACES"); do node race.mjs "$SIZE" "$BENCH_DIR/data/plan-$name-$n.json"; done
  ./stack.sh save "$snapshot"
fi
organisers=$(( SIZE >= 10000 ? 20 : SIZE >= 3000 ? 10 : 5 ))
for server in $SERVERS; do
  IFS=: read -r cpus memory replicas <<<"$server"
  label="${cpus} vCPU / ${memory} x ${replicas}"
  echo "== $RACES races of $SIZE on $label"
  ./stack.sh up "$cpus" "$memory" "$replicas" "$snapshot"
  pids=()
  for n in $(seq 1 "$RACES"); do
    node load.mjs "$BENCH_DIR/data/plan-$name-$n.json" "$OUT/$name-$n-$cpus-$memory-$replicas.json" --seconds "$SECONDS_EACH" \
      --organisers "$organisers" --spectators "$(( SIZE / 5 ))" --replicas "$replicas" --label "$label, race $n of $RACES" &
    pids+=($!)
  done
  for pid in "${pids[@]}"; do wait "$pid" || echo "run failed"; done
done
./stack.sh down
echo "== done"
