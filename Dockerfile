# syntax=docker/dockerfile:1.7
#
# StackBuilder RS server: `stackbuilder serve --bind 0.0.0.0:7878` (web UI + REST API for the CRM).
#
#   docker build -t stackbuilder-rs .
#   docker run -d --name stackbuilder -p 7878:7878 \
#     -e SB_API_KEYS="key-crm,key-team" -v stackbuilder-data:/data stackbuilder-rs
#
# Environment (read by `stackbuilder serve`, see `docker run --rm stackbuilder-rs serve --help`):
#   SB_API_KEYS      comma-separated API keys; required, the server refuses a public bind without
#   SB_DATA_DIR      data folder (default /data, a volume)
#   SB_CORS_ORIGINS  extra allowed browser origins, comma-separated
#   RUST_LOG         log filter (default info)
# Other subcommands work too, e.g. `docker run --rm stackbuilder-rs presets`.
# See docs/DEPLOY.md for TLS and reverse-proxy setups.

ARG RUST_IMAGE=rust:1-slim-bookworm
ARG RUNTIME_IMAGE=debian:bookworm-slim

# ---------------------------------------------------------------------------------------------
FROM ${RUST_IMAGE} AS build
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/src/target,sharing=locked \
    cargo build --release --locked -p sb-cli \
 && install -D -m 0755 target/release/stackbuilder /out/stackbuilder

# ---------------------------------------------------------------------------------------------
FROM ${RUNTIME_IMAGE} AS runtime

# DejaVu fonts for the PNG overview plates; CA certificates for HTTPS webhooks.
RUN apt-get update \
 && apt-get install -y --no-install-recommends fonts-dejavu-core ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && groupadd --system --gid 10001 stackbuilder \
 && useradd --system --uid 10001 --gid stackbuilder --home-dir /data --shell /usr/sbin/nologin stackbuilder \
 && install -d -o stackbuilder -g stackbuilder -m 0750 /data

COPY --from=build /out/stackbuilder /usr/local/bin/stackbuilder

ENV SB_DATA_DIR="/data" \
    RUST_LOG="info"

USER stackbuilder:stackbuilder
WORKDIR /data
VOLUME ["/data"]
EXPOSE 7878
# The server shuts down gracefully on Ctrl-C (SIGINT).
STOPSIGNAL SIGINT

ENTRYPOINT ["/usr/local/bin/stackbuilder"]
CMD ["serve", "--bind", "0.0.0.0:7878"]
