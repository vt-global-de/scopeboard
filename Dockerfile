# syntax=docker/dockerfile:1
#
# Scopeboard: server binary and browser bundle (WASM) in one image.

ARG RUST_VERSION=1.100
ARG DEBIAN_RELEASE=trixie

FROM rust:${RUST_VERSION}-slim-${DEBIAN_RELEASE} AS build

ARG CARGO_LEPTOS_VERSION=0.3.13

# g++/make: wasm-opt inside cargo-leptos; libssl/pkg-config: its downloader.
RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential ca-certificates libssl-dev pkg-config \
    && rm -rf /var/lib/apt/lists/* \
    && rustup target add wasm32-unknown-unknown

RUN --mount=type=cache,target=/usr/local/cargo/registry,id=scopeboard-cargo-registry \
    cargo install --locked cargo-leptos --version "${CARGO_LEPTOS_VERSION}"

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY style ./style
COPY public ./public

RUN --mount=type=cache,target=/usr/local/cargo/registry,id=scopeboard-cargo-registry \
    --mount=type=cache,target=/src/target,id=scopeboard-target,sharing=locked \
    cargo leptos build --release \
    && install -D -m 0755 target/release/scopeboard /out/scopeboard \
    && cp -r target/site /out/site

FROM debian:${DEBIAN_RELEASE}-slim AS runtime

# Changes daily in CI, so the upgrade below is not served from the layer cache
# and the image always carries the current Debian security fixes. The build
# stage above keeps its cache.
ARG SECURITY_UPDATES=none

# Upgrade first: the base image lags behind Debian security fixes (glibc, zstd, ...).
RUN echo "Debian security updates as of ${SECURITY_UPDATES}" \
    && apt-get update \
    && apt-get upgrade -y --no-install-recommends \
    && apt-get install -y --no-install-recommends ca-certificates git tini \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 scopeboard \
    && useradd --uid 10001 --gid 10001 --home-dir /data --no-create-home --shell /usr/sbin/nologin scopeboard \
    && install -d -o 10001 -g 10001 -m 0750 /data

COPY --from=build /out/scopeboard /usr/local/bin/scopeboard
COPY --from=build /out/site /usr/local/share/scopeboard/site

ENV SCOPEBOARD_LISTEN=0.0.0.0:8080 \
    SCOPEBOARD_DATA_DIR=/data \
    LEPTOS_SITE_ROOT=/usr/local/share/scopeboard/site \
    LEPTOS_SITE_PKG_DIR=pkg \
    LEPTOS_OUTPUT_NAME=scopeboard \
    LEPTOS_ENV=PROD \
    RUST_LOG=info

USER 10001:10001
WORKDIR /data
EXPOSE 8080

HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
  CMD ["/usr/local/bin/scopeboard", "healthcheck"]

ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/scopeboard"]
CMD ["serve"]
