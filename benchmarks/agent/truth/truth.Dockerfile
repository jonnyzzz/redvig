# Tools that make the truths: compilers and parsers, never redvig. Built with a network, never used in a run.
ARG BASE
FROM ${BASE}
ARG KOTLIN_VERSION TYPESCRIPT_VERSION XTOOLS_VERSION
RUN set -e; apt-get update -qq; apt-get install -y -qq --no-install-recommends unzip npm >/dev/null; cd /opt; \
    curl -fsSL --retry 3 -o k.zip "https://github.com/JetBrains/kotlin/releases/download/v${KOTLIN_VERSION}/kotlin-compiler-${KOTLIN_VERSION}.zip"; \
    unzip -q k.zip; rm k.zip; mkdir ts; cd ts; npm init -y >/dev/null; npm install --silent "typescript@${TYPESCRIPT_VERSION}"
RUN mkdir -p /opt/gotruth && cd /opt/gotruth && export GOFLAGS=-mod=mod GOPROXY=https://proxy.golang.org \
 && go mod init gotruth && go get "golang.org/x/tools/go/packages@${XTOOLS_VERSION}"
