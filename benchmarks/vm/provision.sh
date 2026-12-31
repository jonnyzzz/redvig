# What every experiment has: agents, repositories, and tools. Runs once in the machine, by `lab.sh setup`.
# No keys and no accounts: an experiment that needs a model gets its address in the command.
set -e
sudo systemsetup -setcomputersleep Never >/dev/null 2>&1 || true
sudo mdutil -a -i off >/dev/null 2>&1 || true   # no Spotlight indexing beside a measurement
command -v rg >/dev/null || brew install --quiet ripgrep
command -v node >/dev/null || brew install --quiet node
npm install --global --silent @anthropic-ai/claude-code @openai/codex
mkdir -p ~/repos && cd ~/repos
clone() {   # clone NAME URL COMMIT: only this commit
  git init -q "$1" && git -C "$1" fetch -q --depth 1 "$2" "$3" && git -C "$1" checkout -q FETCH_HEAD
}
clone keycloak https://github.com/keycloak/keycloak ce60841c614732531770409d53d214b48e085335
clone kubernetes https://github.com/kubernetes/kubernetes ba09f9d4fb2456aba0c32ba9f06bc1a740aa5838
sw_vers; claude --version; codex --version; rg --version | head -1; du -sh ~/repos/*
sync
