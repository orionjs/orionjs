FROM rust:1.89-bookworm AS build
COPY --from=bufbuild/buf:1.76.0 /usr/local/bin/buf /usr/local/bin/buf
WORKDIR /app
COPY Cargo.toml Cargo.lock build.rs buf.yaml ./
COPY catalog ./catalog
COPY src ./src
RUN cargo build --release --locked --bin catalog

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /app/target/release/catalog /usr/local/bin/catalog
ENV NODE_ENV=production PORT=3000
USER 10001:10001
EXPOSE 3000
CMD ["catalog"]
