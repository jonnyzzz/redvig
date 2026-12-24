# IntelliJ plugin

The plugin is the IDE side of redvig, and it is kept as small as possible. It does three things:

1. It listens on a Unix domain socket that only the user can reach.
2. It writes a port file so that the CLI can find that socket.
3. It runs JARs that redvig signed, inside the IDE.

Everything else lives in the CLI: the agent-facing tools, prompts and guides, wrapping the agent's code,
and running `kotlinc`. The plugin has no HTTP server, no MCP server, and no compiler.

The source is in [intellij/](../../intellij). Build and test it with Bazel:

| Target | What it does |
|---|---|
| `//intellij:plugin` | The installable plugin, `bazel-bin/intellij/redvig-intellij.zip` (`redvig/lib/redvig.jar`) |
| `//intellij:module` | What a release ships: the plugin, and `redvig-runtime.jar`, the code that the CLI sends along |
| `//intellij:tests` | Signature, socket, port file, JSON, and ZIP layout tests. They need no IDE |
| `//intellij:runtime_tests` | The parts of `redvig-runtime.jar` that work without an IDE: script helpers, input steps, image size, component list |
| `//cli:ide_screen_test` | The screen actions of the CLI and MCP against a socket that answers like the plugin |
| `//intellij:key_check_test` | The CLI and the plugin of this checkout speak one protocol |

`intellij/smoke/smoke.sh` tests a built redvig and module in a real IDE ([below](#tests-in-a-real-ide)).
`redvig ide guide` has the articles for agents, and `//intellij:guides_smoke` tests their code: [guides.md](guides.md).

It is compiled against IntelliJ Platform modules from JetBrains' Maven repository (`INTELLIJ_BUILD` in
`MODULE.bazel`, locked in `maven_install.json`), not a full 1.5 GB IDE. Those jars are compile-only:
the ZIP holds only `dev/redvig/**` classes, `plugin.xml`, the public keys, and our `LICENSE` and `NOTICE`. `since-build` is 261 (IntelliJ 2026.1).
Kotlin targets API 2.3 and JVM 21, which is what 2026.1 ships.

## Port file

Each IDE process writes `~/.redvig/ide/<pid>.json` (see [home-layout.md](../distribution/home-layout.md)):

```json
{
  "schema": 1,
  "pid": 34827,
  "socket": "/Users/me/.redvig/ide/34827.sock",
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

- The socket is `~/.redvig/ide/<pid>.sock`. A socket path has room for about 100 bytes, so under a long
  home directory it is in a private temporary directory instead. Read it from `socket`; never guess it.
- On POSIX, the directory is mode `0700`, and the socket and the file are `0600`. On Windows the profile
  directory keeps other users out. The file holds no secret.
- The file appears atomically: it is written to `<pid>.json.tmp` and then moved.
- The plugin deletes both on exit and when it is unloaded. A crash leaves them behind, so
  readers ignore a file whose socket does not answer. The next IDE that starts deletes files of dead pids.
- Readers ignore keys they do not know. `schema` changes only for incompatible changes.
- The socket opens when the IDE frame appears, or when the first project opens if there is no frame.

## Request

One connection is one request. The caller sends, in this order:

| Bytes | Content |
|---|---|
| 13 | `redvig-ide-1` and a line feed |
| 64 | The Ed25519 signature of the header |
| 4 | The header's length, big-endian, at most 4 MiB |
| length | The header, UTF-8 text |
| | The JARs, one after another |

The header has one `name=value` per line:

| Name | Value |
|---|---|
| `pid` | The IDE process that this request is for |
| `time` | Milliseconds since 1970 |
| `nonce` | Unique for each request |
| `class` | The class to run |
| `jar` | `<size> <sha256>`, once for each JAR, at most 256 MiB each |
| `arg.<name>` | A percent-encoded value for the code |

The plugin runs the code only when all of this holds, and checks it in this order:

1. The signature is from one of its keys. It parses nothing of the header before that.
2. `pid` is its own process.
3. `time` is within 60 s of the clock, and `nonce` was not seen before.
4. Each JAR has its signed size and SHA-256.

It then loads `class` from the JARs in a new class loader whose parent sees the platform and every
plugin, creates one instance with the public no-argument constructor, and calls `run`:

```kotlin
package dev.redvig.intellij.api

interface RedvigEntry {
    suspend fun run(context: RedvigContext)   // on Dispatchers.Default
}

interface RedvigContext {
    val arguments: Map<String, String>        // the arg.<name> values
    fun send(type: String, text: String)      // one event; any thread
}
```

This API is all that the plugin and the code share, and it stays this small, so that an installed plugin
keeps working with a newer redvig.

The answer is one JSON object per line, `{"type":"...","text":"..."}`, streamed while the code runs:

| Type | Meaning |
|---|---|
| `heartbeat` | Every 10 s while the code runs, and every second from `RedvigScript`. Ignore it |
| `done` | Last event: the code returned |
| `error` | Last event: the code threw, could not be loaded, or was cancelled. `text` has the stack trace |
| `rejected` | Last event: nothing ran, because a check failed |
| `output` | Sent by the code: a line for the standard output |
| `progress`, `warning` | Sent by the code: a line for the standard error. MCP answers leave out `progress` |
| `failed` | Sent by an action that could not do its work: a message without a stack trace |
| `image` | Sent by an action: a PNG in base64 |
| any other | The code sent it. Readers ignore types that they do not know |

- An answer without a last event means that the IDE went away.
- To cancel the code, close the connection. The next write (at the latest the next heartbeat) fails, and
  the plugin cancels the coroutine. For the agent's code that takes about a second.
- The class loader stays open after `run` returns, because the code may have registered listeners whose
  classes load later. Saved JARs are deleted when the IDE exits.

## Keys

The signature shows that a request comes from redvig, and not from another program of the same user that
found the socket. It is not a boundary against a determined program of that user: such a program can read
the private key out of the redvig binary, or run redvig itself. We accept that. Other users are kept out by
the permissions of the socket.

- A release plugin trusts the four public keys in `intellij/keys/release.pub`. A release of redvig signs with
  one of them; the other three are there so that a new release can change its key without a new plugin.
- Any other build also trusts `intellij/keys/dev.pub`, whose private key is `dev.hex` next to it, and
  such a redvig signs with it. A release plugin does not trust that key.
- The release workflow passes the private key with `--//cli:ide_key=//cli:release-ide-key.hex`. It is a secret of
  the `release-build` environment ([release-process.md](../distribution/release-process.md)).
- Ed25519, because the Java runtime of the supported IDEs has no ML-DSA.

## Running Kotlin (CLI side)

`redvig ide run` and the MCP tool `ide`:

1. Read the port files and send each IDE `dev.redvig.runtime.Describe` from `redvig-runtime.jar`. It answers with
   the open projects, the loaded plugins, and the classpath: the jars of the platform and of every plugin.
2. Pick the IDE and the project: `--pid`, `--project`, or the project that contains the current directory.
3. Wrap the code into the body of `dev.redvig.runtime.RedvigScript.script`, where it has the helpers of
   [script-api.md](script-api.md) in scope. The class starts behind the last import of the code, on the same
   line, so compile errors and stack traces name the line that the agent wrote.
4. Compile it with the `kotlinc` that IntelliJ IDEA ships, in a process of its own, on the IDE's Java runtime.
   `REDVIG_KOTLINC` names another compiler. Rider and WebStorm ship none; for them redvig uses the one
   of an installed IntelliJ IDEA.
5. Sign and send the compiled JAR together with `redvig-runtime.jar`, and stream the `output` events.
   `dialog` and `exception` events go to stderr.

`redvig ide install` copies the plugin into the installed IDEs, and an IDE loads it when it starts next.

## Getting an IDE

redvig connects the user's own IDE. When there is none, it downloads one from JetBrains and starts it, and
nothing more: it changes no settings, sets no properties that skip a dialog, and accepts nothing for the user.
Both commands print what the user has to do on the first start (the agreement, the license or the free mode,
trusting the project), and that `redvig ide install` then adds the plugin, which needs a restart of the IDE.

`redvig ide download [PRODUCT]` (default `idea`), only ever on this explicit command:

1. Ask JetBrains' release feed, `https://data.services.jetbrains.com/products/releases`, for the newest release:
   its version, build, size, link, and checksum link. Both links must begin with `https://download.jetbrains.com/`.
2. If that build is already installed in a place that `redvig ide` lists, say so and stop.
3. Print the version, the size, and the link, and check the free disk space: four times the archive and 1 GB.
4. Download the SHA-256 and the archive with the system's `curl`. redvig follows redirects itself and asks only
   HTTPS hosts below `jetbrains.com`; today the files redirect to `download-cdn.jetbrains.com`. Progress goes to stderr.
5. Check the SHA-256, unpack, and move the result to `~/.redvig/ides/<code>-<build>`
   ([home-layout.md](../distribution/home-layout.md)). `hdiutil` and `ditto` (macOS, `.dmg`) and `tar`
   (Linux, `.tar.gz`; Windows, `.zip`) keep permissions and code signatures.

- The products are IntelliJ IDEA, PyCharm, WebStorm, GoLand, Rider, CLion, PhpStorm, RubyMine, DataGrip,
  RustRover, and DataSpell. Android Studio is not in the feed.
- For some products the feed has no ZIP for Windows, mostly on arm64. The command then fails and points to the website.
- One download runs at a time.
- Cancelling the MCP call stops the download and deletes it. Clients also cancel a call that takes too long for them;
  with such a client, run the command in a shell.

`redvig ide start [IDE] [PROJECT]` starts an IDE as a process that outlives the CLI and the MCP server:

- `IDE` is a path, or a product name for its newest installed build. Without it, there must be only one product.
  A single argument that is no IDE is the project.
- An IDE holds `.lock` with its pid in its settings directory. If that process still runs an IDE, the command names the
  pid and starts nothing; with a `PROJECT` it exits 1 and names the `redvig ide open` command that opens it there.
- macOS starts it with `open -na`, as JetBrains documents; elsewhere redvig runs the launcher that
  `product-info.json` names, in a session of its own, with the caller's environment.

`//cli:ide_download_end_to_end` tests both with a fake IDE and a local server, and `intellij/smoke/smoke.sh` starts
the real IDE with `ide start`.

## Dialogs, logged exceptions, and cancelling

A modal dialog blocks the IDE until somebody answers it, so code that opens one, or that needs the event
thread while one is open, hangs. `RedvigScript` in `redvig-runtime.jar` runs the agent's code under a guard
(`Guard.kt`) that looks for modal dialogs before the code starts, every second while it runs, and once when it
ends. The plugin knows nothing of this.

redvig answers no dialog for the user. It cancels only a dialog that the running code itself opened, and leaves
every other one to the user:

| When the dialog is found | What happens |
|---|---|
| Open before the code starts | Reported and left open. Nothing runs |
| Opened during the run by the code itself | Reported and cancelled. The code is cancelled |
| Any other that opened during the run | Reported and left open. The code is cancelled |
| With `--allow-dialogs` | Not looked at, before or during the run |

- **Opened by the code itself** means that a class of this run's JARs called for it: it is on the stack of the event
  thread between `Dialog.show` and the event that led there. A dialog that the user opens, or that the
  platform opens later or in a coroutine of its own because of what the code did, has no such caller and stays
  open. So does every dialog when several are open.
- **Agreements, licenses, consents, first-run, and trust-project dialogs** are never cancelled, even if the code caused
  them. The class names of the dialog and of its callers tell them (`PERSONAL` in `DialogWatch.kt`). If no name
  tells, one that the code caused directly would be cancelled, but never accepted.
- **For a dialog that stays open**, the error asks the agent to have the user answer it and then to run the code again.
- **Which dialogs:** every visible modal window of the IDE, for any project. Progress dialogs do not count,
  because they end on their own. Windows of the operating system, such as a native file chooser, are not seen.
- **Cancelling a dialog** closes it as its Cancel does, never OK. What was typed into it is lost; it was open for about
  a second. It can open the next, which is then checked in the same way, up to 10 times.
- **The report** is a `dialog` event with the title, the texts, and the buttons. It never has what is in an
  input field, which a person may have typed.
- The code is cancelled before its dialog, but Kotlin cancels only where code suspends: the lines
  after `showDialog()` in the same `withContext(Dispatchers.EDT)` block may still run, with the answer Cancel.
- Code that does not stop within 5 s, for example because its dialog was left open, goes on without redvig, and
  its output is lost.
- A run that a dialog stopped, or that did not start because of one, ends with `error`, and the CLI with exit code 1.
- **`--allow-dialogs`** is for code that opens a dialog on purpose and handles it. A dialog that it leaves behind stays
  open.

**Logged exceptions.** Each exception that the IDE logs as an error during the run becomes an `exception` event: the
message, the plugin if it is known, and the first 20 lines of the stack trace. Any part of the IDE may have
logged it, so it does not fail the run. After three, only the number of further ones is reported; `idea.log` has all.

**Cancelling.** The code is cancelled when the connection closes: after `--timeout`, when the CLI ends or is killed,
and when an MCP client sends `notifications/cancelled` for the call ([README.md](../cli/README.md) § `redvig mcp`).
`--timeout` counts from the start of the command: finding the IDE and compiling are part of it. If the time is over
or the call is cancelled before that is done, the compiler is stopped and nothing is sent. Output that is cut or that
nobody reads does not cancel the code.
Cancelling does not close a dialog that is open; the next run reports it.

## Windows, screenshots, input, and opening projects

These actions are the same in the CLI and in the MCP tool `ide`. Each is a class in `redvig-runtime.jar`
that redvig calls with arguments, so none needs `kotlinc`. They also work while a modal dialog is open.
They are for what code cannot do, or to see what the user sees; `ide run` is faster and more exact.
Each takes `--timeout`, for the whole command as in `ide run`; once the time is over, nothing more is sent.

`ide windows` lists the visible windows of every IDE: ID, kind, title, bounds, project, and whether the project
is still opening or indexing. A `modal dialog` blocks the IDE until somebody answers it. Background tasks follow.
An ID such as `w-1a2b3c` names the window until it closes; it belongs to one IDE, so add `--pid` when several run.

`ide screenshot` captures `--window`, else the modal dialog in front, else the window of the project.

- It draws the window itself, so other windows do not cover it, and it needs no screen-recording permission.
- It prints the visible components that have a text or a name, at most 400, each with the point to click:
  `JButton "Don't Open" @568,168`. It never prints the content of a password field.
- The image has the logical pixels of the window, and at most 2000 on the longer side. Model providers reject
  or shrink larger images. The points of the list and of `ide input` are always those of the image.
- The CLI writes the PNG to `FILE`, or to a new file that only the user can read, and prints its path. MCP returns
  an image content item, which the limit of the text does not cut, and writes a file only for `FILE`, or when the
  PNG has more than 5 MB in base64.

`ide input` sends steps to `--window`, separated by lines, or by commas before the next step. `#` starts a comment.

| Step | Meaning |
|---|---|
| `click:CTRL+Left@120,200` | Click at a point of the screenshot; `@screen:120,200` is a point of the screen. `Left`, `Middle`, `Right` |
| `press:CTRL+SHIFT+A` | A key with modifiers (`CTRL`, `SHIFT`, `ALT`, `META`), named as in `KeyEvent.VK_*` |
| `type:text` | Characters, to what has the focus |
| `delay:500` | Milliseconds to wait |
| `stick:ALT` | Holds a key until the end of the sequence |

- All steps are checked before the first one is sent. All keys are released at the end, also after an error.
- The window gets the focus, unless one of its popups or dialogs has it.
- A step that opens a modal dialog is not waited for, so later steps can answer the dialog.
- Trust, license, agreement, and data sharing questions are for the user. While one is open, no step is sent, to
  whatever window, and the command exits 1. They are known by the class or the title of the dialog. `ide run` can
  still reach them, as it runs any code; its help tells the agent not to.

`ide open DIR` opens a directory in a new window of a running IDE, as File | Open does, and prints
`opened: project NAME  PATH` when it is open. The build import and the indexing may still run then.
It does not start an IDE. When several run, it takes the one that has the project open, or needs `--pid`.

- **Trust.** A trusted project runs its own code in the IDE: build scripts, Gradle and Maven plugins, startup tasks.
  Whether to trust it is the user's decision. redvig does not answer the IDE's trust question, does not change
  trust settings, and has no option for that. devrig trusted projects by default; redvig does not.
- It asks for a new window with each project and does not change the IDE's own setting for that. In 2026.1, the
  import of a Gradle or Maven project may still ask the user which window to use.
- When a dialog waits, for that or another question, the command ends with exit code 1, prints the window and
  the text of the dialog, and says to ask the user to answer it. The IDE goes on opening the project after the answer.

## Tests in a real IDE

`.github/workflows/ide.yml` runs `intellij/smoke/smoke.sh`, and the check of the [guides](guides.md), in IntelliJ IDEA
under Xvfb, on Linux x64:

| When | IDE |
|---|---|
| A pull request or a push to `main` that changes `intellij/`, `cli/redvig/guides/`, `cli/redvig/src/ide/`, `tools/kotlin/`, or `maven_install.json` | `oldest` and `current` in `intellij/smoke/ides.txt` |
| Every Monday, and when started by hand | The newest release in [JetBrains' feed](https://data.services.jetbrains.com/products/releases?code=IIU&latest=true&type=release) |

- `intellij/smoke/ides.txt` is the one place with the URLs and SHA-256 hashes. `oldest` is the first release that
  `since-build` allows; change both together.
- When the Monday run fails, `intellij/smoke/report.sh` opens an issue with the IDE version and a link to the run, or
  comments on the one that is still open.

## Compared with devrig

devrig (our previous version) ran an MCP server in the IDE, with tool handlers, bundled prompts, an
in-IDE `kotlinc`, screenshots, dialog handling, and execution storage. redvig keeps only its port-file
idea, its class loader over all plugins and content modules, and, in the runtime JAR, the helpers of its scripts
([script-api.md](script-api.md)), its handling of dialogs and logged exceptions, its windows, screenshots, and
input, and its way to open a project. devrig closed every modal dialog, also one that a person had open; redvig
cancels only those of the running code. The port file moved from
`~/.mcp-steroid/markers/<pid>.mcp-steroid` to `~/.redvig/ide/<pid>.json`.
