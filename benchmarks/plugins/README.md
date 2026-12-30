# redvig in the real agents

Runs Codex with the redvig plugin, and Claude Code with the redvig MCP server, in a container. Each run starts with an empty home, so the
settings, skills, and logins of your computer change nothing, and the run changes nothing on your computer.

```sh
python3 benchmarks/plugins/run.py build path/to/linux/redvig
python3 benchmarks/plugins/run.py replay claude benchmarks/plugins/records/claude-calls.json /tmp/out
python3 benchmarks/plugins/run.py replay codex benchmarks/plugins/records/codex-calls.json /tmp/out
```

`replay` has no network and needs no model, key, or token. The agent gets recorded answers, and really starts redvig and
calls it. The two records here are written by hand. They hold one call and one answer.

`record` asks a model of your own, and keeps its answers for `replay`. The server must have `/v1/messages` for Claude Code
and `/v1/responses` for Codex:

```sh
export MODEL_URL=http://… MODEL_ID=…
python3 benchmarks/plugins/run.py record claude "Which functions call PodRequests?" /tmp/out
```

The agent reaches only this model, under the name `model`. The address and the name of the model are in no output.
`AGENTS_MD` puts lines into `~/.codex/AGENTS.md`.

Look into `calls.txt` first. `requests.jsonl` holds everything that the agent told the model, and `debug.log` what the
agent did itself.
