#!/usr/bin/env bash
# The days a deployment is not sized for, to see what gives first (`docs/BENCHMARK.md`, *Edges*):
#   bench/edges.sh [case …]        all of them, or the ones named
#
#   huge       one race of 10,000, twenty organisers, two thousand spectators
#   large      one race of 5,000, the same
#   mass       two three-day races of 3,000 with a mass finish: ten cards a second each
#   crowd      one three-day race of 3,000 watched by ten thousand
#   many       twenty races of 200 at once, three organisers and forty spectators each
#   restart    two three-day races, and one of the two servers stopped and started a minute in
#
# Each on $SERVERS (two of production's size, two of twice it), $SECONDS_EACH seconds.
set -euo pipefail
cd "$(dirname "$0")"
BENCH_DIR=${BENCH_DIR:-/fast/bench}
SERVERS=${SERVERS:-"0.5:1g:2 1:2g:2"}
SECONDS_EACH=${SECONDS_EACH:-120}
OUT=${OUT:-$BENCH_DIR/edges}
export REDIS_MEMORY=${REDIS_MEMORY:-6g}
mkdir -p "$OUT" "$BENCH_DIR/data"
D="$BENCH_DIR/data"

# build <name> <races> <size> [stages]: the stored races, made once.
build() {
  local name=$1 races=$2 size=$3
  [ -f "$D/$name.rdb" ] && return
  echo "== building $name"
  ./stack.sh up 4 6g 1
  for n in $(seq 1 "$races"); do STAGES=${4:-1} node race.mjs "$size" "$D/plan-$name-$n.json"; done
  ./stack.sh save "$D/$name.rdb"
}

# run <case> <snapshot> <during> <plan> <load flags…> [-- <plan> <load flags…>]…
# `during` is a command run beside the load (":" for none).
run() {
  local name=$1 snapshot=$2 during=$3; shift 3
  for server in $SERVERS; do
    IFS=: read -r cpus memory replicas <<<"$server"
    local label="$name, ${cpus} vCPU / ${memory} x ${replicas}"
    echo "== $label"
    ./stack.sh up "$cpus" "$memory" "$replicas" "$snapshot"
    local pids=() n=0 one=()
    for word in "$@" --; do
      if [ "$word" = -- ]; then
        n=$((n + 1))
        node load.mjs "${one[0]}" "$OUT/$name-$n-$cpus-$memory-$replicas.json" --seconds "$SECONDS_EACH" \
          "${one[@]:1}" --replicas "$replicas" --label "$label, race $n" &
        pids+=($!); one=()
      else
        one+=("$word")
      fi
    done
    ( eval "$during" ) &
    for pid in "${pids[@]}"; do wait "$pid" || echo "run failed"; done
    wait
  done
}

for which in ${@:-huge large mass crowd many restart}; do
  case $which in
    huge)  run huge "$D/10000.rdb" : "$D/plan-10000.json" --organisers 20 --phones 3 --spectators 2000 ;;
    large) run large "$D/5000.rdb" : "$D/plan-5000.json" --organisers 20 --phones 3 --spectators 1000 ;;
    mass)
      run mass "$D/2x3000d3.rdb" : \
        "$D/plan-2x3000d3-1.json" --organisers 15 --phones 3 --spectators 2000 --reads-per-minute 600 -- \
        "$D/plan-2x3000d3-2.json" --organisers 15 --phones 3 --spectators 2000 --reads-per-minute 600 ;;
    crowd) run crowd "$D/2x3000d3.rdb" : "$D/plan-2x3000d3-1.json" --organisers 15 --phones 3 --spectators 10000 ;;
    many)
      build 20x200 20 200
      flags=()
      for n in $(seq 1 20); do
        [ "$n" -gt 1 ] && flags+=(--)
        flags+=("$D/plan-20x200-$n.json" --organisers 3 --phones 1 --spectators 40)
      done
      run many "$D/20x200.rdb" : "${flags[@]}" ;;
    restart)
      run restart "$D/2x3000d3.rdb" 'sleep 60; docker restart -t 0 steel-bench-server-1 >/dev/null; echo "  server 1 stopped and started"' \
        "$D/plan-2x3000d3-1.json" --organisers 15 --phones 3 --spectators 2000 -- \
        "$D/plan-2x3000d3-2.json" --organisers 15 --phones 3 --spectators 2000 ;;
    *) echo "no such case: $which"; exit 1 ;;
  esac
done
./stack.sh down
echo "== done"
