FROM rust:bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    cmake \
    pkg-config \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
# cache registry + target across deploys so only changed crates recompile
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target \
    cargo build --release && cp target/release/sayu-bot-rs /app/sayu-bot-rs

FROM debian:bookworm-slim AS feature-runtime

RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
COPY --from=builder /app/sayu-bot-rs /app/sayu-bot-rs
ENTRYPOINT ["/app/sayu-bot-rs", "--feature-worker"]

FROM debian:bookworm-slim AS bot-runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    curl \
    unzip \
    ffmpeg \
    python3 \
    python3-pip \
    tzdata \
    && pip3 install --no-cache-dir --break-system-packages "yt-dlp[default]" "bgutil-ytdlp-pot-provider==2.0.2" \
    && rm -rf /var/lib/apt/lists/*

# yt-dlp butuh JS runtime (deno) untuk ekstraksi YouTube penuh
RUN ARCH=$(dpkg --print-architecture) \
    && if [ "$ARCH" = "arm64" ]; then DENO_ARCH="aarch64-unknown-linux-gnu"; else DENO_ARCH="x86_64-unknown-linux-gnu"; fi \
    && curl -fsSL "https://github.com/denoland/deno/releases/latest/download/deno-${DENO_ARCH}.zip" -o /tmp/deno.zip \
    && unzip -o /tmp/deno.zip -d /usr/local/bin \
    && rm /tmp/deno.zip

# shortcut: cookies YouTube opsional di /app/data/cookies.txt, ditulis jadi yt-dlp.conf saat container start (lihat entrypoint.sh), upgrade: PO token kalau YouTube masih blokir

WORKDIR /app
RUN mkdir -p /app/data /app/data/sounds && chmod 777 /app/data /app/data/sounds

COPY --from=builder /app/sayu-bot-rs /app/sayu-bot-rs
COPY assets /app/assets
COPY entrypoint.sh /app/entrypoint.sh
RUN chmod +x /app/entrypoint.sh

ENV BOT_ASSETS_PATH=/app/assets
ENTRYPOINT ["/app/entrypoint.sh"]
