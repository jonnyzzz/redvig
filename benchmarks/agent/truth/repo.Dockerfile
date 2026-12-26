ARG REPO_IMAGE
ARG TRUTH
FROM ${TRUTH} AS truth
FROM ${REPO_IMAGE}
COPY --from=truth /opt/kotlinc /opt/kotlinc
COPY --from=truth /opt/ts /opt/ts
COPY --from=truth /opt/gotruth /opt/gotruth
COPY --from=truth /root/go /root/go
COPY . /opt/truth/
