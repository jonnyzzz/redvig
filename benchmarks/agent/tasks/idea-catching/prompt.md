In `platform/lang-impl/src`, find every Kotlin expression `runCatching { ... }.getOrNull()`: `getOrNull()` is called directly on the result of `runCatching`, whose block can span many lines. Give the line with `runCatching`.

Write the answer to the file /out/answer.txt, one item per line, in the form `path:line`, with paths relative to the root of the repository. Put nothing else into that file. Do not change anything in the repository.
