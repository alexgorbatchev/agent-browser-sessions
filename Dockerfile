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

FROM debian:trixie-slim AS clearcote
ARG TARGETARCH
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl xz-utils \
    && case "$TARGETARCH" in \
        amd64) \
            arch=x64; \
            archive_digest=6c06f95783410d09799828b93f7bb26ac8174354b87f580827c8bcf1f2226b7e; \
            chrome_digest=6261bae468ced0b7b1fe0f71d73344cb6feca2d9abf4a1da285ba4f572c546cc ;; \
        arm64) \
            arch=arm64; \
            archive_digest=61a230e24de91128b96587790d6b974a8dfab95b2c8ff3be33023824d844b61d; \
            chrome_digest=d74add7b5cc397ff65fbb83eee3163e5ac127541faacd8fa5fdcc8f6d0c7e906 ;; \
        *) echo "Clearcote is unavailable for $TARGETARCH" >&2; exit 1 ;; \
    esac \
    && archive="clearcote-151.0.7922.108-linux-${arch}.tar.xz" \
    && curl --fail --silent --show-error --location --retry 3 \
        "https://github.com/clearcotelabs/clearcote-browser/releases/download/v0.1.0-pre.26/${archive}" \
        -o /tmp/clearcote.tar.xz \
    && echo "$archive_digest  /tmp/clearcote.tar.xz" | sha256sum -c - \
    && install -d /opt/clearcote \
    && tar -xJf /tmp/clearcote.tar.xz -C /opt/clearcote \
    && echo "$chrome_digest  /opt/clearcote/chrome" | sha256sum -c - \
    && rm /tmp/clearcote.tar.xz \
    && curl --fail --silent --show-error --location --retry 3 \
        https://raw.githubusercontent.com/clearcotelabs/clearcote-browser/v0.1.0-pre.26/LICENSE \
        -o /tmp/clearcote-license \
    && echo "dbb2532099b5525f79fc8d0c0678ff6098370de7ee24e43e67879494121e8de1  /tmp/clearcote-license" | sha256sum -c -

FROM oven/bun:1.4.5@sha256:3aa040e5445efa09d75bb428a64ba50db13e2b3ac9b6b0c7f145615f62b2ee18 AS dashboard
WORKDIR /src/dashboard
COPY dashboard/package.json dashboard/bun.lock ./
RUN bun install --frozen-lockfile
COPY dashboard/tsconfig.json ./
COPY dashboard/scripts/build.ts scripts/
COPY dashboard/src/ src/
RUN bun scripts/build.ts

FROM rust:1.100-trixie AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY skills/ skills/
RUN cargo build --locked --release --workspace

FROM debian:trixie-slim AS browser
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates curl fontconfig libatomic1 libasound2 libatk-bridge2.0-0 \
        libatk1.0-0 libcairo2 libcups2 libdbus-1-3 libdrm2 libegl1 libexpat1 \
        libgbm1 libglib2.0-0 libnspr4 libnss3 libpango-1.0-0 libx11-6 libx11-xcb1 \
        libxcb1 libxcomposite1 libxdamage1 libxext6 libxfixes3 libxi6 libxkbcommon0 \
        libxrandr2 libxrender1 libxshmfence1 libxtst6 \
        fonts-noto-color-emoji fonts-wqy-zenhei fonts-ipafont-gothic fonts-noto-core \
        tigervnc-scraping-server tini xauth xvfb \
    && F=/usr/local/share/clearcote/fonts \
    && mkdir -p "$F" \
    && cd /usr/share/fonts \
    && cp -l truetype/noto/NotoColorEmoji.ttf truetype/wqy/wqy-zenhei.ttc \
             opentype/ipafont-gothic/ipag.ttf opentype/ipafont-gothic/ipagp.ttf "$F/" \
    && for s in Arabic Armenian Bengali Cherokee Devanagari Ethiopic Georgian Gujarati Gurmukhi Javanese \
                Kannada Khmer Lao Malayalam Myanmar Oriya Sinhala Symbols Tamil Telugu Thaana Thai; do \
        cp -l "truetype/noto/NotoSans${s}-Regular.ttf" "truetype/noto/NotoSans${s}-Bold.ttf" "$F/" || exit 1; \
       done \
    && for s in Gothic Math Mongolian NKo NewTaiLue Ogham OldItalic Osmanya PhagsPa Runic Symbols2 TaiLe \
                Tifinagh Vai Yi; do \
        cp -l "truetype/noto/NotoSans${s}-Regular.ttf" "$F/" || exit 1; \
       done \
    && cp -l truetype/noto/NotoSerifTibetan-Regular.ttf truetype/noto/NotoSerifTibetan-Bold.ttf "$F/" \
    && apt-get purge -y fonts-noto-core \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home --uid 10001 sessions \
    && install -d -m 1777 /tmp/.X11-unix \
    && install -d -o sessions -g sessions /var/lib/sessions /var/cache/clearcote-fontconfig

FROM browser AS runtime
LABEL org.opencontainers.image.documentation="https://github.com/alexgorbatchev/agent-browser-sessions#third-party-notices"
COPY --from=build /src/target/release/agent-browser-sessions-server /usr/local/bin/
COPY --from=build /src/target/release/agent-browser-sessions /usr/local/bin/
COPY --from=selkies /usr/local/bin/selkies /usr/local/bin/
COPY --from=selkies /usr/local/bin/agent-browser /usr/local/bin/
COPY --from=selkies /tmp/agent-browser-license /usr/share/doc/agent-browser/LICENSE
COPY --from=clearcote /opt/clearcote /opt/clearcote
COPY --from=clearcote /tmp/clearcote-license /usr/share/doc/clearcote/LICENSE
COPY distribution/chromium-policies.json /etc/chromium/policies/managed/sessions.json
COPY distribution/chromium-policies.json /etc/opt/chrome/policies/managed/sessions.json
RUN sed \
        -e 's|<dir>@FONTS_DIR@</dir>|<dir>/opt/clearcote/fonts</dir>\n  <dir>/usr/local/share/clearcote/fonts</dir>|' \
        -e 's|@CACHE_DIR@|/var/cache/clearcote-fontconfig|' \
        /opt/clearcote/fonts/fonts.conf.template > /opt/clearcote/fonts/fonts.conf \
    && FONTCONFIG_FILE=/opt/clearcote/fonts/fonts.conf fc-cache -f \
    && chown -R sessions:sessions /var/cache/clearcote-fontconfig \
    && ln -s /opt/clearcote/chrome /usr/local/bin/chromium
COPY web/index.html /opt/sessions/web/
COPY --from=dashboard /src/web/ /opt/sessions/web/
ENV SESSIONS_BIND=0.0.0.0:8080 \
    SESSIONS_CHROMIUM=/opt/clearcote/chrome \
    SESSIONS_DATA_DIR=/var/lib/sessions \
    SESSIONS_WEB_DIR=/opt/sessions/web \
    FONTCONFIG_FILE=/opt/clearcote/fonts/fonts.conf
USER sessions
EXPOSE 8080
HEALTHCHECK --interval=1m --timeout=5s --start-period=10s CMD curl --fail --silent http://127.0.0.1:8080/health >/dev/null || exit 1
ENTRYPOINT ["/usr/bin/tini", "--"]
CMD ["agent-browser-sessions-server"]
