# syntax=docker/dockerfile:1
#
# mdds 워크스페이스의 도구와 예제를 담는 이미지.
#   mcast-check  멀티캐스트 전달 확인 (chapter2). 설계: docs/environment/docker-network.md "검증 명령"
#   shapes       mdds 예제 (crates/mdds/examples/shapes.rs, chapter8). mdds 컨테이너 mdds1-3 이 쓴다
#   spdp         mdds 예제 (crates/mdds/examples/spdp.rs, chapter9). 발견한 참가자를 출력한다
#   reliable     mdds 예제 (crates/mdds/examples/reliable.rs, chapter10). reliable 로 번호를 주고받는다
#
# 빌드 컨텍스트는 저장소 루트다 (.dockerignore 가 워크스페이스만 남긴다).
# 빌드: docker compose build tools   (docker/ 에서)
# 실행: docker/mcast-check.sh <cyclone|fastdds> recv|send
#       벤더 컨테이너의 네트워크 네임스페이스를 빌려 같은 eth0 에서 실행한다.
#       docker compose up -d mdds1 mdds2 mdds3 (mdds 컨테이너, docker/README.md)

# Rust 버전은 저장소 루트 rust-toolchain.toml 의 channel 과 같아야 한다.
# 이미지에 그 버전이 이미 있으므로 빌드 중에 툴체인을 받지 않는다.
# bookworm (glibc 2.36) 에서 빌드해 runtime 의 Ubuntu 24.04 (glibc 2.39) 에서도 돈다.
ARG RUST_IMAGE=rust:1.99.1-slim-bookworm@sha256:61e86bac21b4c1aeea7100008e1902d0048f9842fc94c7fb9c5f01baecbcb475

# 벤더 이미지 (docker/cyclone, docker/fastdds) 와 같은 베이스를 쓴다.
ARG BASE_IMAGE=ubuntu:noble-20261024.1@sha256:90b3a804b4ba0a340cfa4ba8950a543464e15d97d4fc33a74c9613d239661f10

# ===========================================================================
# stage build
# ===========================================================================
FROM ${RUST_IMAGE} AS build
# 빌드할 워크스페이스. 기본은 저장소 루트의 crates/ 와 tools/ 다.
# 독자는 자기 작업 디렉터리를 준다: docker compose build --build-arg WORKSPACE=my-code tools
# (my-code 에는 tools/ 가 없으므로 mcast-check 는 빠진다. book/ 의 code/ 스냅샷과 같은 구성)
ARG WORKSPACE=.
WORKDIR /src
COPY ${WORKSPACE} .
# --locked: Cargo.lock 과 다르면 멈춘다. mdds 는 crates.io 의 socket2 에 의존하므로 받아 온다.
RUN test "$(rustc --version | cut -d' ' -f2)" = "$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)" \
 && mkdir /out \
 && cargo build --release --locked -p mdds --example shapes \
 && cp target/release/examples/shapes /out/ \
 && for example in spdp reliable; do \
      if [ -f crates/mdds/examples/$example.rs ]; then \
        cargo build --release --locked -p mdds --example $example && cp target/release/examples/$example /out/; \
      fi; \
    done \
 && if [ -d tools/mcast-check ]; then \
      cargo build --release --locked -p mcast-check && cp target/release/mcast-check /out/; \
    fi

# ===========================================================================
# stage runtime
# ===========================================================================
FROM ${BASE_IMAGE} AS runtime
# mdds 컨테이너에서 캡처하고 (tcpdump) 그룹 가입을 확인하고 (ip maddr) 프로세스를 찾는다 (pgrep, pkill).
# 벤더 이미지 (docker/cyclone, docker/fastdds) 의 진단 도구와 같은 패키지다.
# tc (iproute2) 로 패킷 손실을 넣는다 (chapter10). netem 은 커널 모듈이라 패키지가 필요 없다.
RUN apt-get update \
 && apt-get install -y --no-install-recommends tcpdump iproute2 procps \
 && rm -rf /var/lib/apt/lists/*
COPY --from=build /out/ /usr/local/bin/
WORKDIR /captures
LABEL org.opencontainers.image.title="mdds tools" \
      org.opencontainers.image.description="mdds tools and examples (mcast-check, shapes, spdp, reliable)"
CMD ["mcast-check", "--help"]
