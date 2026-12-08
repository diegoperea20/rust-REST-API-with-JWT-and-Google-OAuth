FROM rust:1-slim-bookworm AS builder

WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked

FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=builder /app/target/release/rust-rest-google-oauth /usr/local/bin/api

ENV BIND_ADDR=0.0.0.0 \
    PORT=5000 \
    RATE_LIMIT_ENABLED=true \
    RUST_LOG=info

EXPOSE 5000
CMD ["api"]
