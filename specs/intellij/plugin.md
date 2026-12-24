# IntelliJ plugin

The plugin is the IDE side of redvig, and it is kept as small as possible. It does three things:

1. It opens an HTTP API on `127.0.0.1`.
2. It writes a port file so the CLI can find that API.
3. It runs code that the CLI compiled, inside the IDE.

Everything else lives in the CLI: the agent-facing tools, prompts and guides, wrapping the agent's code,
and running `kotlinc`. There is no MCP server in the plugin.

The source is in [intellij/](../../intellij). Build and test it with Bazel:

| Target | What it does |
|---|---|
| `//intellij:plugin` | The installable plugin, `bazel-bin/intellij/redvig-intellij.zip` (`redvig/lib/redvig.jar`) |
| `//intellij:tests` | Port file, JSON, HTTP API, and ZIP layout tests. They need no IDE |

It is compiled against IntelliJ Platform modules from JetBrains' Maven repository (`INTELLIJ_BUILD` in
`MODULE.bazel`, locked in `maven_install.json`), not a full 1.5 GB IDE. Those jars are compile-only:
the ZIP holds only `dev/redvig/**` classes and `plugin.xml`. `since-build` is 261 (IntelliJ 2026.1).
Kotlin targets API 2.3 and JVM 21, which is what 2026.1 ships.

## Port file

Each IDE process writes `~/.redvig/ide/<pid>.json` (see [home-layout.md](../distribution/home-layout.md)):

```json
{
  "schema": 1,
  "pid": 34827,
  "url": "http://127.0.0.1:64168/",
  "token": "<64 hex chars>",
  "createdAt": "2026-12-17T13:10:18.358652Z",
  "ide": {
    "name": "IntelliJ IDEA",
    "version": "2026.3.1",
    "build": "IU-263.8311.190",
    "home": "/Applications/IntelliJ IDEA.app/Contents",
    "javaHome": "/Applications/IntelliJ IDEA.app/Contents/jbr/Contents/Home"
  },
  "plugin": { "id": "dev.redvig", "version": "0.1.0" }
}
```

- The port is chosen by the OS on every start. Read it from `url`; never guess it.
- The file holds the token, so on POSIX it is mode `0600`. It appears atomically: it is written to
  `<pid>.json.tmp` and then moved.
- The plugin deletes its file on exit and when it is unloaded. A crash leaves the file behind, so
  readers check that `pid` is alive. The next IDE that starts deletes files of dead pids.
- Readers ignore keys they do not know. `schema` changes only for incompatible changes.
- The API starts when the IDE frame appears, or when the first project opens if there is no frame.

## API

Every request needs `Authorization: Bearer <token>`; without it the answer is `401`. Errors before a
stream starts are plain text with `400` (bad request), `404` (unknown endpoint or project), or `405`
(wrong method). There are two endpoints.

### `GET /ide`

Everything the CLI needs to pick an IDE and project, and to compile code for it:

```json
{
  "pid": 34827,
  "ide": { "...": "same as the port file" },
  "plugin": { "id": "dev.redvig", "version": "0.1.0" },
  "projects": [ { "id": "<locationHash>", "name": "project2", "path": "/work/project2" } ],
  "plugins": [ { "id": "com.intellij.java", "name": "Java", "version": "263.8311.190" } ],
  "classpath": [ "/Applications/IntelliJ IDEA.app/Contents/lib/app.jar", "..." ]
}
```

- `projects[].id` is IntelliJ's `Project.locationHash`, an opaque string that is stable for a project
  folder. Pass it to `/execute`.
- `plugins` lists the loaded plugins, so the CLI can choose prompts for the IDE and its languages.
- `classpath` holds the jars of the platform and every loaded plugin, including their content modules
  and redvig's own jar. It is the compile classpath for scripts, about 2,000 entries on IntelliJ IDEA.
  It changes when plugins are loaded or unloaded, so read it again before each compile.

### `POST /execute?class=<fqn>[&project=<id>]`

The request body is a JAR. The plugin saves it, loads `class` from it in a new class loader whose
parent sees the platform and every plugin, creates one instance with the public no-argument
constructor, and calls `run`. The class implements:

```kotlin
package dev.redvig.intellij.api

interface RedvigScript {
    suspend fun run(context: RedvigContext)   // on Dispatchers.Default
}

interface RedvigContext {
    val project: Project?        // from ?project=, or null
    fun println(value: Any?)     // one "output" event; any thread
}
```

The answer is `200` with `application/x-ndjson`: one JSON object per line, streamed while the script
runs.

| Event | Meaning |
|---|---|
| `{"type":"output","text":"..."}` | The script called `println` |
| `{"type":"heartbeat"}` | Every 10 s while the script runs. Ignore it |
| `{"type":"done"}` | Last event: the script returned |
| `{"type":"error","message":"...","stacktrace":"..."}` | Last event: the script threw, could not be loaded, or was cancelled (`stacktrace` may be missing) |

- A stream without `done` or `error` means that the IDE went away.
- To cancel a script, close the connection. The next write (at the latest the next heartbeat) fails,
  and the plugin cancels the script's coroutine.
- The script's class loader stays open after `run` returns, because the script may have registered
  listeners whose classes load later. Saved JARs are deleted when the IDE exits.

## Compiling a script (CLI side, not built yet)

1. Read the port files and pick the IDE. Call `GET /ide` and pick a project.
2. Wrap the agent's code in a class that implements `RedvigScript`.
3. Run `kotlinc -classpath <classpath joined> -jdk-home <ide.javaHome> -jvm-target 21 -no-stdlib
   -no-reflect -d script.jar Script.kt`. The IDE's own Kotlin stdlib and coroutines are on `classpath`.
   Use a `kotlinc` that reads the IDE's Kotlin metadata (2.4.21 works with 2026.3).
4. `POST /execute?class=<wrapper class>&project=<id>` with `script.jar`, and stream the events.

This was checked by hand against IntelliJ IDEA 2026.3.1. `kotlinc` compiled a script in about 3 s
against the `/ide` classpath, and `/execute` ran it.

## Compared with devrig

devrig (our previous version) ran an MCP server in the IDE, with tool handlers, bundled prompts, an
in-IDE `kotlinc`, screenshots, dialog handling, and execution storage. redvig keeps only its port-file
idea and its class loader over all plugins and content modules. The port file moved from
`~/.mcp-steroid/markers/<pid>.mcp-steroid` to `~/.redvig/ide/<pid>.json`. The HTTP server is the JDK's
`com.sun.net.httpserver`, which the IDE runtime ships, so the plugin bundles no libraries.
