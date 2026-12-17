# syntax=docker/dockerfile:1
#
# video-hasher with FFmpeg (ffmpeg + ffprobe) on Alpine Linux.
#
#   docker build -t video-hasher .
#   docker run --rm -v "$PWD:/data" video-hasher clip.mp4
#
# By default the binary is compiled from source. The release workflow instead
# passes `--build-arg BINARY=prebuilt` with the static musl release binaries in
# dist/<arch>/video-hasher (arch = amd64 or arm64), so multi-arch images reuse
# the release builds instead of compiling under emulation.

ARG BINARY=source
ARG ALPINE_VERSION=3.21

# --- Compile from source (static musl binary) -------------------------------
FROM rust:1-alpine AS source
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked \
 && install -D target/release/video-hasher /out/video-hasher

# --- Use a prebuilt release binary ------------------------------------------
FROM scratch AS prebuilt
ARG TARGETARCH
COPY dist/${TARGETARCH}/video-hasher /out/video-hasher

FROM ${BINARY} AS binary

# --- Runtime image ------------------------------------------------------------
FROM alpine:${ALPINE_VERSION}
RUN apk add --no-cache ffmpeg \
 && adduser -D -u 1000 hasher
COPY --from=binary --chmod=0755 /out/video-hasher /usr/local/bin/video-hasher
USER hasher
WORKDIR /data
ENTRYPOINT ["video-hasher"]
CMD ["--help"]
