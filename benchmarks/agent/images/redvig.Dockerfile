# Condition B: the image of condition A, redvig, and its complete indexes.
ARG REPO_IMAGE
FROM ${REPO_IMAGE}
ARG REDVIG_ARCHIVE REDVIG_SHA256 REDVIG_VERSION
ENV REDVIG_NO_UPDATE=1 REDVIG_ANALYTICS=0
COPY --from=redvig ${REDVIG_ARCHIVE} /tmp/redvig.tgz
RUN echo "${REDVIG_SHA256}  /tmp/redvig.tgz" | sha256sum -c - \
 && mkdir -p /opt/redvig /root/.redvig && tar xzf /tmp/redvig.tgz -C /opt/redvig && rm /tmp/redvig.tgz \
 && touch /root/.redvig/no-update && test "$(/opt/redvig/redvig --version)" = "${REDVIG_VERSION}"
COPY kilo-redvig.json /root/.config/kilo/kilo.json
