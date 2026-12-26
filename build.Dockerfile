# Copyright 2021-2026 Sean Kelleher. All rights reserved.
# Use of this source code is governed by an MIT
# licence that can be found in the LICENCE file.

# This section defines aliases for other images that we copy files from,
# otherwise we don't use multi-stage builds in order to keep Dockerfiles simple
# (i.e. one image per Dockerfile).
FROM docker:29.10.2-cli AS docker

# The version of Rust used here should match the one in `rust-toolchain.toml`,
# so that `rustup` doesn't need to download another toolchain.
FROM rust:1.100.1-slim-trixie

RUN \
    apt-get update \
        && apt-get install \
            --yes \
            --no-install-recommends \
            git \
            just \
            python3 \
        && rm -rf /var/lib/apt/lists/*

RUN \
    rustup component add \
            clippy \
        && rustup target add \
            aarch64-unknown-linux-musl \
            x86_64-unknown-linux-musl

# We copy `docker` to `/usr/bin` because the integration tests clear `PATH`, and
# so can only find programs that are in the default search path.
COPY \
    --from=docker \
    /usr/local/bin/docker \
    /usr/bin/docker
COPY \
    --from=docker \
    /usr/local/libexec/docker/cli-plugins/docker-buildx \
    /usr/local/libexec/docker/cli-plugins/docker-buildx

# We create the `/.docker` directory manually because it's used by the latest
# version of `docker`, and we make it writeable by everyone so that mounted
# users can access `docker`.
RUN \
    mkdir /.docker \
        && chmod 0777 /.docker
