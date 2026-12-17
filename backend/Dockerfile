FROM rust:1.88-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
# Cache dependencies separately from sources.
RUN mkdir src && echo "fn main(){}" > src/main.rs && touch src/lib.rs && cargo build --release && rm -rf src
COPY . .
RUN touch src/main.rs src/lib.rs && cargo build --release --bin crm-api

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 crm
COPY --from=build /src/target/release/crm-api /usr/local/bin/crm-api
USER crm
EXPOSE 8080
CMD ["crm-api", "serve"]
