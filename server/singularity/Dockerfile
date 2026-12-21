# Singularity server. Build context = repo root:
#   docker build -t subraum-singularity -f server/singularity/Dockerfile .
# Pinned like server/init/Dockerfile (>= 1.85: transitive deps need edition2024).
FROM rust:1.90-bookworm AS build
# The encrypted store (sqlcipher) links against OpenSSL.
RUN apt-get update && apt-get install -y --no-install-recommends libssl-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY . .
RUN cargo build --release -p subraum-singularity

FROM debian:12-slim
RUN apt-get update && apt-get install -y --no-install-recommends libssl3 ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --no-create-home --shell /usr/sbin/nologin singularity \
    && mkdir /data && chown singularity:singularity /data
COPY --from=build /app/target/release/subraum-singularity /usr/local/bin/subraum-singularity
# Declared after the chown: a fresh named volume inherits /data's owner.
VOLUME /data
ENV DATA_DIR=/data
USER singularity
EXPOSE 8443/tcp 8443/udp
# No HEALTHCHECK: the image has no curl. GET /healthz answers "ok" for a
# check you add in compose.
ENTRYPOINT ["subraum-singularity"]
