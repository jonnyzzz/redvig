<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Windows, screenshots, input, and dialogs

See what the IDE shows, send keys and clicks when no API does the job, and deal with an open dialog.

Kotlin code is more reliable than clicks: it does not depend on the theme, the size, or the focus. Use the screen to find out why the
IDE waits, to check a user interface, and for a feature without an API.

```sh
redvig ide windows                       # the windows with their IDs, dialogs, indexing, background tasks
redvig ide screenshot                    # the dialog in front, or else the window of the project
redvig ide screenshot --window ID a.png  # a certain window, into a file
redvig ide input --window ID "click:Left@120,200, type:hello, press:ENTER"
```

`screenshot` also prints the components with the points to click. The points of `input` are those of the screenshot. As the MCP tool, the
answer has the image itself.

1. Take a screenshot, and find the component.
2. Send one short input.
3. Take a screenshot again, and check that it did what you wanted. A window can move or close between the two.

A screenshot can show private data of the user. Take one only when you need it, and do not put it into the project.

## A dialog is open

A modal dialog blocks the IDE. While one is open, `ide run` runs nothing, and prints its title and text.

- **Your code opened it.** redvig cancels it and stops the code. Usually a refactoring found a conflict: the text says which. Remove the
  conflict, or do the change in another way.
- **Anything else opened it.** Tell the user what the dialog asks, wait for the answer, then run your code again.
- **Your code must open a dialog**, for example to test it: `ide run --allow-dialogs`. Then your code must also close it.

Never answer a question about an agreement, a license, data sharing, or trust, neither with `input` nor with code. It is the user's to
answer: `ide guide connect`.
