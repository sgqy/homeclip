# syntax=docker/dockerfile:1
FROM node:24-alpine AS frontend
WORKDIR /build/web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM rust:1-alpine AS backend
RUN apk add --no-cache build-base
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src/ ./src/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/build/target \
    cargo build --release --locked && cp target/release/homeclip /homeclip

FROM scratch
COPY --from=backend /homeclip /homeclip
COPY --from=frontend /build/web/dist /web
ENV HOMECLIP_DATA=/data HOMECLIP_WEB=/web SQLITE_TMPDIR=/data
VOLUME ["/data"]
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=3s CMD ["/homeclip", "--healthcheck"]
ENTRYPOINT ["/homeclip"]
