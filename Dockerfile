# syntax=docker/dockerfile:1
FROM debian:trixie-slim AS selkies
ARG TARGETARCH
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
    && case "$TARGETARCH" in \
        amd64) arch=x86_64; digest=ff9a276e0396d4630eb2d54311bfda35bba62ca0bdb717cba520e755d1a42530 ;; \
        arm64) arch=aarch64; digest=5c27fa6a4d2ebda71fa1ef6dbe1a9bcccd983ca177258ab423eb58463b635751 ;; \
        *) echo "Selkies is unavailable for $TARGETARCH" >&2; exit 1 ;; \
    esac \
    && bundle="selkies-2.3.0-${arch}-linux-gnu" \
    && curl --fail --silent --show-error --location --retry 3 \
        "https://github.com/selkies-project/selkies/releases/download/2.3.0/${bundle}.tar.gz" -o /tmp/selkies.tar.gz \
    && echo "$digest  /tmp/selkies.tar.gz" | sha256sum -c - \
    && tar -xzf /tmp/selkies.tar.gz -C /usr/local/bin --strip-components=2 "$bundle/bin/selkies"
RUN case "$TARGETARCH" in \
        amd64) arch=x64; digest=5eff2baaabb337ec728e4571ccfb228ad1fb6babce529fcaf7a6062fcdec6087 ;; \
        arm64) arch=arm64; digest=dcdab91ae7ce8ee3bd6a189e3e5ce41b8f713e4b07c25cb18506b984960cd224 ;; \
        *) echo "agent-browser is unavailable for $TARGETARCH" >&2; exit 1 ;; \
    esac \
    && curl --fail --silent --show-error --location --retry 3 \
        "https://github.com/vercel-labs/agent-browser/releases/download/v0.45.0/agent-browser-linux-${arch}" \
        -o /usr/local/bin/agent-browser \
    && echo "$digest  /usr/local/bin/agent-browser" | sha256sum -c - \
    && chmod 0755 /usr/local/bin/agent-browser \
    && curl --fail --silent --show-error --location --retry 3 \
        https://raw.githubusercontent.com/vercel-labs/agent-browser/v0.45.0/LICENSE -o /tmp/agent-browser-license \
    && echo "014bb31e83d5c2e76aea1cc6e82217346ab41362f32cb355ad0f5c10aa0aeaff  /tmp/agent-browser-license" | sha256sum -c -

FROM rust:1.100-trixie AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY skills/ skills/
COPY web/ web/
RUN cargo build --locked --release --workspace

FROM debian:trixie-slim AS browser
RUN apt-get update \
    && apt-get install -y --no-install-recommends chromium chromium-driver chromium-sandbox ca-certificates curl fonts-liberation fonts-noto-core fonts-noto-cjk tigervnc-scraping-server tini xauth xvfb \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home --uid 10001 sessions \
    && install -d -m 1777 /tmp/.X11-unix \
    && install -d -o sessions -g sessions /var/lib/sessions

FROM browser AS runtime
LABEL org.opencontainers.image.documentation="https://github.com/alexgorbatchev/agent-browser-sessions#third-party-notices"
COPY --from=build /src/target/release/agent-browser-sessions-server /usr/local/bin/
COPY --from=build /src/target/release/agent-browser-sessions /usr/local/bin/
COPY --from=selkies /usr/local/bin/selkies /usr/local/bin/
COPY --from=selkies /usr/local/bin/agent-browser /usr/local/bin/
COPY --from=selkies /tmp/agent-browser-license /usr/share/doc/agent-browser/LICENSE
COPY distribution/chromium-policies.json /etc/chromium/policies/managed/sessions.json
COPY web/ /opt/sessions/web/
ENV SESSIONS_BIND=0.0.0.0:8080 \
    SESSIONS_DATA_DIR=/var/lib/sessions \
    SESSIONS_WEB_DIR=/opt/sessions/web
USER sessions
EXPOSE 8080
HEALTHCHECK --interval=1m --timeout=5s --start-period=10s CMD curl --fail --silent http://127.0.0.1:8080/health >/dev/null || exit 1
ENTRYPOINT ["/usr/bin/tini", "--"]
CMD ["agent-browser-sessions-server"]
