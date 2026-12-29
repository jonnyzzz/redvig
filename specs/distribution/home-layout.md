# Home layout

The home is `~/.redvig` (`%USERPROFILE%\.redvig` on Windows), laid out like our previous version's `~/.mcp-steroid`.
It is not configurable; tests change `HOME` / `USERPROFILE` instead.

```
~/.redvig/
├── bin/redvig, bin/redvig.cmd        launcher on PATH          written by the binary
├── binaries/                                                   written by the install scripts
│   ├── <module>-<os>-<cpu>-<version>-<sha12>/   one module, unpacked as is
│   └── .tmp.*                        download and unpack staging
├── ides/<code>-<build>/             an IDE from `redvig ide download`       written by the binary
│   └── .lock, .tmp.*/               one download at a time, and its staging
├── update/                           update lock, private downloads        written by the binary
├── plugins/claude/, plugins/codex/   plugins for coding agents (../cli/plugins.md)  written by the binary
├── index/                           repository indexes (../cli/search.md)  written by the binary
├── logs/                             update logs                            written by the binary
├── ide/<pid>.json, ide/<pid>.sock    port file and socket of a running IDE  written by the IDE plugin
├── telemetry-allowed                 yes to usage statistics (../cli/telemetry.md)
├── no-telemetry                      no to usage statistics, overrides a yes
├── telemetry-asked                   how often redvig asked without an answer, and the last day
├── telemetry/state.json, lock        ID and counts after a yes, deleted by redvig telemetry off
└── no-update                         optional: if present, auto-update is off
```

- `<sha12>` is the first 12 hex characters of the archive's SHA-256. `<version>` is the module's own
  version (redvig's, for the core; a vendor version for a third-party module).
- A module directory gets its final name only by renaming a fully unpacked and checked staging
  directory, so "the directory exists" means "installed".
- Archives are unpacked as they are, without stripping or moving anything. Paths inside come from the
  module table.
- Install scripts delete `binaries/.tmp.*` entries older than 24 h. Module directories are never
  deleted in v1. The updater cleans up its own files in `update/` and `logs/` ([updates.md](updates.md)).
- `ides/<code>-<build>`, such as `ides/IU-263.9005.84`, holds what JetBrains' archive holds: the application
  bundle on macOS, one directory on Linux, and the files of the IDE on Windows. It gets its name by the same
  rename, from `ides/.tmp.*`. Whoever holds the lock on `ides/.lock` owns these and first deletes old ones.
  redvig never changes or deletes an IDE there; the IDE updates itself, so its build can be newer than the name.
- `ide/` is the IntelliJ plugin's: a port file and a socket per IDE process ([plugin.md](../intellij/plugin.md)).
- The product may add its own directories under the home, using names other than these.
