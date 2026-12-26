When a user writes a number to `/sys/block/<disk>/queue/discard_max_bytes`, one function in the kernel handles the written value and stores it in a member of `struct queue_limits`.

Find two places: the line with the name of that function in its definition, and the line that declares that member in `struct queue_limits`.

Write the answer to the file /out/answer.txt, one item per line, in the form `path:line`, with paths relative to the root of the repository. Put nothing else into that file. Do not change anything in the repository.
