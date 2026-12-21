# steel_online — the Rust API server (`/api/*`).
#
# Build context is the repository root, not this directory: the crate is part of the
# cargo workspace and needs the sibling crates plus the workspace Cargo.lock.
#
#   docker build -f steel_online/Dockerfile -t steel_online .

# The web interface is built *before* this image, by `npm run build:spa` in steel_ui, and
# copied in below.
#
# It was a node stage in here for a while, which is tidier — until you learn why it cannot
# be: the SPA build prerenders the shell by booting a preview server and fetching from it,
# and inside a build container that fetch cannot reach the server it just started. So the
# frontend is built where a browser-shaped toolchain works (a developer's machine, a CI
# runner) and this image only carries it. The `COPY` below fails loudly when it is absent,
# which is the behaviour worth having: an image that silently shipped without a web
# interface would look fine until somebody opened it.
#
#   cd steel_ui && npm ci && npm run build:spa
#   docker build -f steel_online/Dockerfile -t steel_online .

FROM rust:1-bookworm AS builder

# aws-lc-rs (pulled in by jsonwebtoken's `aws_lc_rs` backend, via steel_event's `auth`
# feature) builds its C sources with cmake and needs libclang for bindgen.
RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake clang libclang-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src
COPY . .
# The built frontend, at the path `rust-embed` reads at compile time. Absent means the
# build above was not run, and the failure here is the point.
COPY steel_ui/dist/client ./steel_ui/dist/client

# Which build this is, e.g. `0.1.1-alpha.631c3b5`, baked into the binary so `/api/version`
# can answer "which commit is running" rather than only "which version". Absent for an
# image built by hand, which then honestly reports no build id at all.
ARG STEEL_BUILD
ENV STEEL_BUILD=${STEEL_BUILD}

# steel_app is excluded from the workspace default-members and needs GUI libraries, so
# build this package explicitly rather than the whole workspace.
RUN cargo build --release --locked -p steel_online

FROM debian:bookworm-slim AS runtime

# reqwest is built with rustls + webpki-roots, so trust roots are compiled in; these are
# here for anything that consults the system store.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --uid 10001 steel

COPY --from=builder /src/target/release/steel_online /usr/local/bin/steel_online

# Writable home for the Firebase JWKS disk cache (FIREBASE_JWKS_CACHE).
RUN mkdir -p /var/cache/steel && chown steel:steel /var/cache/steel
VOLUME ["/var/cache/steel"]

USER steel
EXPOSE 8080

# Overridable via STEEL_ONLINE_ADDR; 0.0.0.0 so the port publishes outside the container.
ENV STEEL_ONLINE_ADDR=0.0.0.0:8080
# The allocator (jemalloc, `steel_online/Cargo.toml`): what is freed is handed back within a
# second, by a thread of its own, and two arenas are enough for a server on a core or less.
ENV _RJEM_MALLOC_CONF=background_thread:true,dirty_decay_ms:1000,muzzy_decay_ms:1000,narenas:2

CMD ["steel_online"]
