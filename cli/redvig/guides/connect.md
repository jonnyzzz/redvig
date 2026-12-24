<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Get an IDE, and connect it

What to do when `redvig ide` does not list your project, and what only the user can do.

`redvig ide` shows where you are. Take the first line that fits:

| What it shows | What to do |
|---|---|
| No IDE at all | Ask the user which JetBrains IDE they want. Then `redvig ide download pycharm`, or another product; without a name it is IntelliJ IDEA. It gets several gigabytes from JetBrains and takes minutes, so run it in a shell |
| An installed IDE without the plugin | `redvig ide install`. If the IDE runs, ask the user to restart it |
| An installed IDE with the plugin, not running | `redvig ide start idea DIR`, which also opens the project, or ask the user to start it. It does not wait: run `redvig ide` again until your project is listed |
| A running IDE without your project | `redvig ide open DIR`. It ends with `opened: project NAME`, or with a question of the IDE that the user must answer, such as whether to trust the project |
| Your project | You are connected: `ide guide start` |

`redvig ide --help` has the arguments. The plugin needs an IDE of version 2026.1 or later.

## What the user must do

redvig downloads and starts the IDE, and nothing more. These are decisions of the user, so ask, and wait for the answer:

- **The first start**: the user agreement, the consent to send data, the license or the trial, and the import of old settings.
- **Trust**: the question whether to trust the project. Code of the project can run when it is opened.
- **The JDK or another SDK** of the project, and the import of a Maven or Gradle project, when the IDE asks.
- **Settings and plugins** of the IDE.

Do not answer these dialogs with code or with clicks, and do not write the files where the IDE keeps the answers. Tell the user
what you wait for, for example:

> IntelliJ IDEA is starting. Please go through its first dialogs, open the project, and choose whether to trust it. Tell me when
> it is open.

## Is it ready?

The project is open long before the IDE knows it. Wait for the import and the indexes, then look at the modules:

```kotlin
import com.intellij.openapi.module.ModuleManager

awaitConfiguration()
waitForSmartMode()
println("ready: " + readAction { ModuleManager.getInstance(project).modules.map { it.name } })
```

- No answer from `redvig ide`, while the IDE is on the screen: the plugin is not loaded. Was the IDE restarted after
  `redvig ide install`? Is the plugin enabled in Settings | Plugins?
- A run that does not start: a dialog may be open in the IDE. See `ide guide screen`.
- `ide start` says that there is no display: the user must set up a display on that machine and answer the first dialogs there.
