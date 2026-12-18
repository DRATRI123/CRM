# syntax=docker/dockerfile:1
# The toolchain the test suite runs on; Cargo.toml's rust-version is the minimum.
FROM rust:1.97-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock build.rs ./
# Build the dependencies once, apart from the sources, so code changes rebuild only this crate.
RUN mkdir -p src migrations && echo "fn main(){}" > src/main.rs && touch src/lib.rs \
    && cargo build --release --locked && rm -rf src
COPY src ./src
COPY migrations ./migrations
RUN touch src/main.rs src/lib.rs && cargo build --release --locked --bin crm-api

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --no-create-home crm
COPY --from=build /src/target/release/crm-api /usr/local/bin/crm-api
USER 10001
EXPOSE 8080
# `crm-api health` asks the local server's /health/live, so the image needs no curl.
HEALTHCHECK --interval=15s --timeout=3s --start-period=20s --retries=3 CMD ["crm-api", "health"]
CMD ["crm-api", "serve"]
