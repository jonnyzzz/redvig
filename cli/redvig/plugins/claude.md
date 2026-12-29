---
name: find-code
description: Find who calls or uses a function, class, or other name, what implements or extends it, or where it is declared. Use it before grep or rg when you look for code by name.
---
Use the redvig tools. They answer from an index of the whole repository, and see the edits that you just made.

- `refs` NAME: every use, with the function around it. `-k call`: only the calls. `-k inherit`: what implements or extends it, at all levels.
- `def` NAME: where it is declared.
- `rg`: text and regular expressions, with the options of ripgrep.

One call is usually the whole answer. When the first line of `refs` says that rg finds no more, do not search again.
