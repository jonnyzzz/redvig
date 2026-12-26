# What both conditions have: the tools of a developer, ripgrep, and Kilo. No redvig.
ARG UBUNTU
FROM ${UBUNTU}
ARG GO_VERSION GO_SHA256 RG_VERSION RG_SHA256 KILO_VERSION KILO_SHA256
RUN apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
      ca-certificates curl git gcc make bc bison flex libc6-dev libelf-dev libssl-dev \
      openjdk-21-jdk-headless maven python3 nodejs less procps file jq xz-utils >/dev/null \
 && rm -rf /var/lib/apt/lists/*
RUN set -e; cd /tmp; \
    get() { curl -fsSL --retry 3 -o a.tgz "$1"; echo "$2  a.tgz" | sha256sum -c -; }; \
    get "https://go.dev/dl/go${GO_VERSION}.linux-arm64.tar.gz" "$GO_SHA256"; tar xzf a.tgz -C /usr/local; \
    get "https://github.com/BurntSushi/ripgrep/releases/download/${RG_VERSION}/ripgrep-${RG_VERSION}-aarch64-unknown-linux-musl.tar.gz" "$RG_SHA256"; \
    tar xzf a.tgz; install ripgrep-*/rg /usr/local/bin/rg; rm -rf ripgrep-*; \
    get "https://registry.npmjs.org/@kilocode/cli-linux-arm64/-/cli-linux-arm64-${KILO_VERSION}.tgz" "$KILO_SHA256"; \
    mkdir -p /opt/kilo; tar xzf a.tgz -C /opt/kilo --strip-components=1; rm a.tgz; \
    ln -s /opt/kilo/bin/kilo /usr/local/bin/kilo
# The container has no network but the model. Kilo must not try to reach anything else.
ENV PATH=/usr/local/go/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    GOTOOLCHAIN=local GOFLAGS=-mod=vendor GOPROXY=off \
    KILO_TELEMETRY_LEVEL=off KILO_DISABLE_AUTOUPDATE=1 KILO_DISABLE_MODELS_FETCH=1 KILO_DISABLE_SHARE=1 \
    KILO_DISABLE_SESSION_INGEST=1 KILO_DISABLE_LSP_DOWNLOAD=1 KILO_DISABLE_CODEBASE_INDEXING=1 KILO_NO_DAEMON=1
COPY proxy.py runner.sh collect.py /opt/bench/
COPY kilo.json /root/.config/kilo/kilo.json
WORKDIR /work
