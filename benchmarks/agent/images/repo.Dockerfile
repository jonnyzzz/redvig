# Condition A: the base and one repository, as Git writes it on a case-sensitive disk.
# The build context "repo" is a bare clone with the pinned commit.
ARG BASE
FROM ${BASE}
ARG COMMIT REPO
COPY --from=repo / /tmp/repo.git
RUN git init -q "/work/${REPO}" && cd "/work/${REPO}" \
 && git config --global user.name bench && git config --global user.email bench@localhost \
 && git config --global advice.detachedHead false && git config --global gc.auto 0 \
 && git fetch -q --depth 1 file:///tmp/repo.git "${COMMIT}" && git checkout -q -b bench FETCH_HEAD \
 && test -z "$(git status --porcelain)" && rm -rf /tmp/repo.git .git/FETCH_HEAD
WORKDIR /work/${REPO}
# What the build of one module needs without a network, as a developer has it after the first build.
ARG PREPARE=true
RUN sh -c "${PREPARE}" && test -z "$(git status --porcelain)"
