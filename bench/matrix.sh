#!/usr/bin/env bash
# Every size of race against every size of server: `docs/BENCHMARK.md`.
#   bench/matrix.sh            builds the races it has no snapshot of, then runs the matrix
# Results land in $BENCH_DIR/results as one JSON a run; `node bench/report.mjs` makes the table.
set -euo pipefail
cd "$(dirname "$0")"
BENCH_DIR=${BENCH_DIR:-/fast/bench}
SIZES=${SIZES:-"1000 3000 10000"}
# cpus:memory:replicas
SERVERS=${SERVERS:-"0.5:1g:1 0.5:1g:2 1:2g:1 2:4g:1"}
SECONDS_EACH=${SECONDS_EACH:-180}
# The store is given room here, so that what is measured is the server; what the store needs
# is read off it and reported as a number of its own.
export REDIS_MEMORY=${REDIS_MEMORY:-6g}
mkdir -p "$BENCH_DIR/data" "$BENCH_DIR/results"

for size in $SIZES; do
  snapshot="$BENCH_DIR/data/$size.rdb"; plan="$BENCH_DIR/data/plan-$size.json"
  if [ ! -f "$snapshot" ] || [ ! -f "$plan" ]; then
    echo "== building a race of $size"
    ./stack.sh up 4 6g 1
    node race.mjs "$size" "$plan"
    ./stack.sh save "$snapshot"
  fi
  organisers=$(( size >= 10000 ? 20 : size >= 3000 ? 10 : 5 ))
  spectators=$(( size / 5 ))
  for server in $SERVERS; do
    IFS=: read -r cpus memory replicas <<<"$server"
    label="${cpus} vCPU / ${memory} x ${replicas}"
    echo "== $size runners on $label"
    ./stack.sh up "$cpus" "$memory" "$replicas" "$snapshot"
    node load.mjs "$plan" "$BENCH_DIR/results/$size-$cpus-$memory-$replicas.json" --seconds "$SECONDS_EACH" \
      --organisers "$organisers" --spectators "$spectators" --replicas "$replicas" --label "$label" || echo "run failed"
  done
done
./stack.sh down
echo "== done"
