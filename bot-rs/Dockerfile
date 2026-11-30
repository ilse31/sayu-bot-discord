FROM rust:bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    cmake \
    pkg-config \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release

FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    ffmpeg \
    python3 \
    python3-pip \
    tzdata \
    && pip3 install --no-cache-dir --break-system-packages yt-dlp \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
RUN mkdir -p /app/data /app/data/sounds && chmod 777 /app/data /app/data/sounds

COPY --from=builder /app/target/release/sayu-bot-rs /app/sayu-bot-rs
COPY assets /app/assets

ENV BOT_ASSETS_PATH=/app/assets
ENTRYPOINT ["/app/sayu-bot-rs"]
