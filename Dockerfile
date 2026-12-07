# syntax=docker/dockerfile:1
FROM rust:1.100-trixie AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY web/ web/
RUN cargo build --locked --release -p agent-browser-sessions-server

FROM debian:trixie-slim AS browser
RUN apt-get update \
    && apt-get install -y --no-install-recommends chromium chromium-driver chromium-sandbox ca-certificates curl fonts-liberation fonts-noto-core fonts-noto-cjk tini \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home --uid 10001 sessions \
    && install -d -o sessions -g sessions /var/lib/sessions

FROM browser AS runtime
COPY --from=build /src/target/release/agent-browser-sessions-server /usr/local/bin/
COPY web/ /opt/sessions/web/
ENV SESSIONS_BIND=0.0.0.0:8080 \
    SESSIONS_DATA_DIR=/var/lib/sessions \
    SESSIONS_WEB_DIR=/opt/sessions/web
USER sessions
EXPOSE 8080
HEALTHCHECK --interval=1m --timeout=5s --start-period=10s CMD curl --fail --silent http://127.0.0.1:8080/health >/dev/null || exit 1
ENTRYPOINT ["/usr/bin/tini", "--"]
CMD ["agent-browser-sessions-server"]
