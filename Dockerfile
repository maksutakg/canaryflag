FROM rust:1.86-slim AS builder

WORKDIR /usr/src/app

COPY Cargo.toml ./
COPY src ./src

RUN cargo build --release

FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -m -u 10001 appuser \
    && mkdir -p /var/log/canaryflag \
    && chown -R appuser:appuser /var/log/canaryflag \
    && chmod 755 /var/log/canaryflag

COPY --from=builder /usr/src/app/target/release/canaryflag /usr/local/bin/canaryflag

USER appuser

EXPOSE 8080

ENV PORT=8080
ENV LOG_FILE_PATH=/var/log/canaryflag/app.log
ENV RUST_LOG=info

HEALTHCHECK --interval=15s --timeout=3s --start-period=5s --retries=3 CMD curl -fsS http://localhost:8080/health || exit 1

ENTRYPOINT ["/usr/local/bin/canaryflag"]
