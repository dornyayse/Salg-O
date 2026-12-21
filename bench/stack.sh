#!/usr/bin/env bash
# The benchmark's own server and Redis, each held to a size: `docs/BENCHMARK.md`.
#
#   stack.sh up <cpus> <memory> <replicas> [snapshot.rdb]   e.g.  up 0.5 1g 1 /fast/bench/data/1000.rdb
#   stack.sh tent <n> <cpus> <memory> <id token>            a tent of its own beside them, on 18200+n
#   stack.sh save <snapshot.rdb>      the store as it stands, to start later runs from
#   stack.sh down
#
# Beside the dev stack and never on its ports: Redis on 16390, the servers on 18090 and up.
# The server is the release binary `cargo build --release -p steel_online` leaves in
# $BENCH_TARGET, run in a container only for the limits. BENCH_SERVER_ENV adds to its environment
# (`-e NAME=value …`), for trying a setting.
set -euo pipefail
BENCH_TARGET=${BENCH_TARGET:-/fast/bench-target}
BENCH_DIR=${BENCH_DIR:-/fast/bench}
REDIS_MEMORY=${REDIS_MEMORY:-1g}
REDIS_CPUS=${REDIS_CPUS:-1}
IMAGE=${BENCH_IMAGE:-debian:trixie-slim}

down() {
  docker ps -aq --filter name=steel-bench- | xargs -r docker rm -f >/dev/null
}

case "${1:-}" in
  up)
    cpus=$2; memory=$3; replicas=$4; snapshot=${5:-}
    down
    rm -rf "$BENCH_DIR/redis"; mkdir -p "$BENCH_DIR/redis" "$BENCH_DIR/files"
    [ -n "$snapshot" ] && cp "$snapshot" "$BENCH_DIR/redis/dump.rdb"
    # No eviction: a store that is full refuses writes, as the managed one does, rather than
    # quietly dropping a race. No persistence: that is the managed service's work, not ours.
    docker run -d --name steel-bench-redis --cpus "$REDIS_CPUS" --memory "$REDIS_MEMORY" \
      -p 127.0.0.1:16390:6379 -v "$BENCH_DIR/redis:/data" redis:8 \
      redis-server --maxmemory "$(( ${REDIS_MEMORY%g} * 950 ))mb" --maxmemory-policy noeviction --save "" --appendonly no >/dev/null
    until docker exec steel-bench-redis redis-cli ping 2>/dev/null | grep -q PONG; do sleep 0.5; done
    until docker exec steel-bench-redis redis-cli info persistence | grep -q '^loading:0'; do sleep 0.5; done
    for n in $(seq 1 "$replicas"); do
      docker run -d --name "steel-bench-server-$n" --network host --cpus "$cpus" --memory "$memory" --memory-swap "$memory" \
        -v "$BENCH_TARGET/release/steel_online:/usr/local/bin/steel_online:ro" -v /etc/ssl/certs:/etc/ssl/certs:ro \
        -v "$BENCH_DIR/files:/files" \
        -e STEEL_ONLINE_ADDR="127.0.0.1:$((18089 + n))" -e STEEL_ONLINE_REDIS_URL=redis://127.0.0.1:16390 \
        -e FIREBASE_PROJECT_ID="${FIREBASE_PROJECT_ID:-steel-77f4f}" -e STEEL_FILES_DIR=/files -e RUST_LOG=warn \
        --ulimit nofile=${BENCH_NOFILE:-65536} ${BENCH_SERVER_ENV:--e _RJEM_MALLOC_CONF=background_thread:true,dirty_decay_ms:1000,muzzy_decay_ms:1000,narenas:2} "$IMAGE" steel_online >/dev/null
    done
    for n in $(seq 1 "$replicas"); do
      for _ in $(seq 120); do curl -sf -m 2 "http://127.0.0.1:$((18089 + n))/api/version" >/dev/null && break; sleep 0.5; done
      curl -sf -m 2 "http://127.0.0.1:$((18089 + n))/api/version" >/dev/null || { echo "server $n did not come up"; docker logs --tail 20 "steel-bench-server-$n"; exit 1; }
    done
    ;;
  tent)
    # A tent: the same server a laptop at the finish runs (`steel_venue`, the desktop app's
    # without its window), its own database, following and relaying to the first cloud server.
    #   stack.sh tent <n> <cpus> <memory> <id token>
    n=$2; cpus=$3; memory=$4; token=$5
    docker rm -f "steel-bench-tent-$n" >/dev/null 2>&1 || true
    rm -rf "$BENCH_DIR/tent-$n"; mkdir -p "$BENCH_DIR/tent-$n"
    docker run -d --name "steel-bench-tent-$n" --network host --cpus "$cpus" --memory "$memory" --memory-swap "$memory" \
      -v "$BENCH_TARGET/release/steel_venue:/usr/local/bin/steel_venue:ro" -v /etc/ssl/certs:/etc/ssl/certs:ro \
      -v "$BENCH_DIR/tent-$n:/data" -v /usr/lib/x86_64-linux-gnu:/usr/lib/x86_64-linux-gnu:ro \
      -e STEEL_VENUE_ADDR="127.0.0.1:$((18200 + n))" -e STEEL_APP_DB=/data/venue.redb -e STEEL_INSTANCE_ID="bench-tent-$n" \
      -e STEEL_LAN_URL="http://127.0.0.1:$((18200 + n))" -e STEEL_CLOUD_URL="${BENCH_CLOUD:-http://127.0.0.1:18090}" -e STEEL_CLOUD_TOKEN="$token" \
      -e FIREBASE_PROJECT_ID="${FIREBASE_PROJECT_ID:-steel-77f4f}" -e RUST_LOG=warn \
      "$IMAGE" steel_venue >/dev/null
    for _ in $(seq 120); do curl -sf -m 2 "http://127.0.0.1:$((18200 + n))/api/version" >/dev/null && break; sleep 0.5; done
    curl -sf -m 2 "http://127.0.0.1:$((18200 + n))/api/version" >/dev/null || { echo "tent $n did not come up"; docker logs --tail 20 "steel-bench-tent-$n"; exit 1; }
    ;;
  save)
    docker exec steel-bench-redis redis-cli save >/dev/null
    cp "$BENCH_DIR/redis/dump.rdb" "$2"
    ;;
  down) down ;;
  *) sed -n 2,12p "$0"; exit 1 ;;
esac
