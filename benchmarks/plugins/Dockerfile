# Claude Code and Codex with a home of their own: no settings, skills, or logins of the person who runs this.
FROM node:24-bookworm-slim
ARG CLAUDE CODEX
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends ca-certificates git python3 ripgrep procps >/dev/null \
 && rm -rf /var/lib/apt/lists/* \
 && npm install -g --no-fund --no-audit @anthropic-ai/claude-code@$CLAUDE @openai/codex@$CODEX
ENV CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 DISABLE_AUTOUPDATER=1 REDVIG_ANALYTICS=0 REDVIG_NO_UPDATE=1 \
    ANTHROPIC_BASE_URL=http://model:8000 ANTHROPIC_AUTH_TOKEN=none ANTHROPIC_MODEL=model \
    ANTHROPIC_DEFAULT_HAIKU_MODEL=model PATH=/root/.redvig/bin:/usr/local/bin:/usr/bin:/bin
COPY codex.toml /root/.codex/config.toml
COPY redvig /root/.redvig/bin/redvig
COPY repo /work/repo
# As the installer does it: agents run commands in a login shell, which sets PATH anew.
RUN echo 'export PATH="$HOME/.redvig/bin:$PATH"' >> /root/.profile
RUN chmod 755 /root/.redvig/bin/redvig && cd /work/repo && git init -q . && git add -A \
 && git -c user.name=t -c user.email=t@example.com commit -qm repository
WORKDIR /work/repo
