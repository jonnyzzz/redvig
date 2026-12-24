<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Windows, screenshots, input, and dialogs

See what the IDE shows, send keys and clicks when no API does the job, and deal with an open dialog.

Kotlin code is more reliable than clicks: it does not depend on the theme, the size, or the focus. Use the screen to find out why the
IDE waits, to check a user interface, and for a feature without an API.

```sh
redvig ide windows                                # the windows with their IDs, dialogs, indexing, background tasks
redvig ide screenshot                             # the dialog in front, or else the window of the project
redvig ide screenshot --window w-3b37dac7 /tmp/a.png
redvig ide input --window w-3b37dac7 "click:Left@1122,20, delay:1500, type:Greeter"
```

These work while a dialog is open, too. `windows` prints the IDs, such as `w-3b37dac7`. An ID is valid until the window closes.

`screenshot` prints the components that have a name or a text, each with the point to click:

```text
w-4fcae2e7  modal dialog  "Theirs"  image 370x135
components, with the point to click:
  JEditorPane "Go on?" @206,55
  JButton "Yes" @222,100
  JButton "No" @313,100
image /tmp/redvig-screenshot-1798124178601649000.png
```

Often this list is enough, and you need not look at the image. As the MCP tool, the answer has the image itself, and `FILE` is not needed.

1. Take a screenshot, and find the component. While `windows` shows tasks or indexing, components still come and go: wait first.
2. Send one short input.
3. Take a screenshot again, and check that it did what you wanted. The old points are not valid any more. "sent 3 steps" says only
   that the IDE got them.

A screenshot can show private data of the user. Take one only when you need it, and keep the file out of the project.

## Steps of an input

Separate them with commas or line breaks. If one of them is wrong, none is sent.

| Step | What it does |
|---|---|
| `click:Left@120,200` | A click at a point of the screenshot. Also `Right`, `Middle`, and `click:CTRL+Left@120,200` |
| `press:ENTER`, `press:CTRL+SHIFT+A` | A key, with `CTRL`, `SHIFT`, `ALT`, `META` |
| `type:some text` | Text, into what has the focus |
| `delay:1500` | Waits, in milliseconds. A popup or a search needs one or two seconds |
| `stick:ALT` | Holds a key until the end |

## A dialog is open

A modal dialog blocks the IDE. While one is open, `ide run` runs nothing, prints its title, text, and buttons, and exits with 1.

- **Your code opened it.** redvig cancels it and stops the code. Usually a refactoring found a conflict and changed nothing: the text says
  which, for example `Field unused is already defined in the class demo.PoliteGreeter`. Remove the conflict, or do the change in
  another way.
- **Anything else opened it.** Tell the user what the dialog asks, wait for the answer, then run your code again.
- **Your code must open a dialog**, for example to test it: `ide run --allow-dialogs`. Then your code must also close it.

Never answer a question about an agreement, a license, data sharing, or trust, neither with `input` nor with code. It is the user's to
answer: `ide guide connect`. While such a dialog is open, `ide input` sends no steps, to whatever window, and exits with 1. Do not
look for a way around it: ask the user to answer the dialog in the IDE.
