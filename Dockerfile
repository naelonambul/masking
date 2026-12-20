FROM rust:1-slim-bookworm AS builder
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src/ src/
COPY static/ static/
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --no-create-home --shell /usr/sbin/nologin masking
COPY --from=builder /app/target/release/masking /usr/local/bin/masking
ENV MASKING_BIND_ADDR=0.0.0.0:8080
EXPOSE 8080
USER masking
ENTRYPOINT ["/usr/local/bin/masking"]
