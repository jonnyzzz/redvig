Find every call of the function `debug_check_no_locks_freed` in the kernel, also calls inside of macro bodies. A call is a line where the function is called; its declarations, its definitions, `EXPORT_SYMBOL`, and comments do not count.

Write the answer to the file /out/answer.txt, one item per line, in the form `path:line`, with paths relative to the root of the repository. Put nothing else into that file. Do not change anything in the repository.
