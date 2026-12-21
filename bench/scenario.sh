#!/usr/bin/env bash
# The race day this deployment is sized for, two ways (`docs/BENCHMARK.md`):
#   MODE=cloud bench/scenario.sh     every desk on the cloud
#   MODE=tent  bench/scenario.sh     each race held by a tent of its own, relaying to the cloud
# $RACES races of $SIZE at once (2 of 3000), each with $ORGANISERS organisers (twenty), three phones
# at the start, $SPECTATORS spectators (a fifth of the field) and a hall's screen. In a tent's race ten of the
# organisers and the finish are at the tent, and the phones write through the cloud's queue.
set -euo pipefail
cd "$(dirname "$0")"
BENCH_DIR=${BENCH_DIR:-/fast/bench}
MODE=${MODE:-cloud}
RACES=${RACES:-2}
SIZE=${SIZE:-3000}
SERVERS=${SERVERS:-"0.5:1g:1 0.5:1g:2 1:2g:1"}
# A laptop at the finish.
TENT=${TENT:-"2:4g"}
SECONDS_EACH=${SECONDS_EACH:-180}
# Per race: the organisers (with a tent, half of them at the tent) and the spectators.
ORGANISERS=${ORGANISERS:-20}
SPECTATORS=${SPECTATORS:-$(( SIZE / 5 ))}
OUT=${OUT:-$BENCH_DIR/scenario}
export REDIS_MEMORY=${REDIS_MEMORY:-6g}
mkdir -p "$BENCH_DIR/data" "$OUT"
# STAGES=3 makes each the last day of a three-day race, the days before run and read in full.
export STAGES=${STAGES:-1}
name="${RACES}x${SIZE}"
[ "$STAGES" -gt 1 ] && name="${name}d${STAGES}"
snapshot="$BENCH_DIR/data/$name.rdb"

if [ ! -f "$snapshot" ]; then
  echo "== building $RACES races of $SIZE"
  ./stack.sh up 4 6g 1
  for n in $(seq 1 "$RACES"); do node race.mjs "$SIZE" "$BENCH_DIR/data/plan-$name-$n.json"; done
  ./stack.sh save "$snapshot"
fi
for server in $SERVERS; do
  IFS=: read -r cpus memory replicas <<<"$server"
  label="$MODE, ${cpus} vCPU / ${memory} x ${replicas}"
  echo "== $RACES races of $SIZE: $label"
  ./stack.sh up "$cpus" "$memory" "$replicas" "$snapshot"
  if [ "$MODE" = tent ]; then
    token=$(node tent.mjs token)
    for n in $(seq 1 "$RACES"); do
      ./stack.sh tent "$n" "${TENT%%:*}" "${TENT##*:}" "$token"
      node tent.mjs "http://127.0.0.1:$((18200 + n))" "$BENCH_DIR/data/plan-$name-$n.json"
    done
  fi
  pids=()
  for n in $(seq 1 "$RACES"); do
    if [ "$MODE" = tent ]; then
      who=(--organisers "$(( ORGANISERS - ORGANISERS / 2 ))" --tent "http://127.0.0.1:$((18200 + n))" --tent-organisers "$(( ORGANISERS / 2 ))")
    else
      who=(--organisers "$ORGANISERS")
    fi
    node load.mjs "$BENCH_DIR/data/plan-$name-$n.json" "$OUT/$MODE-$name-$n-$cpus-$memory-$replicas.json" --seconds "$SECONDS_EACH" \
      "${who[@]}" --phones 3 --spectators "$SPECTATORS" --replicas "$replicas" --label "$label, race $n of $RACES" &
    pids+=($!)
  done
  for pid in "${pids[@]}"; do wait "$pid" || echo "run failed"; done
done
./stack.sh down
echo "== done"
