# Search by description

`redvig search "DESCRIPTION"` prints the pieces of source code that fit a description best, for an agent that does not
know a name yet. It is a choice, never all places: the help, the MCP description, and the answer for nothing say so.

- **English only.** The model has English words. A description with letters outside of ASCII is refused with a message,
  since the answer would be chance. The MCP description tells the agent to write in English whatever the user writes.
- **Pieces.** Each source file is cut at line ends into pieces of about 750 bytes. Files over 1 MB are left out.
- **Two searches, one order.** One knows related words, the other is exact about rare ones. The places in both orders
  count, not the scores. On 148 questions about four large repositories, the right file was among the first five in 64%
  with both, and in 51% with the first alone.
  - *Related words:* each piece has the 128 heaviest tokens of the model
    [shimmer](https://huggingface.co/minishlab/shimmer) (MIT), in 4 bits. No network runs: a token has a weight and
    related tokens, and a piece is their sum.
  - *The words themselves:* BM25 with 4 bits. A name such as `evictPod` counts as a whole and in its parts.
  - The name of the file and its last three directories count for both; names that are declared in the piece count once
    more for the first.
- **Files.** `ID.words` beside `ID.shard` in the index, memory-mapped; `src/describe/table.rs` describes the form. The
  first search writes it. Another worktree takes it with the shard. A change of a file makes the file of its shard
  anew when the index is renewed; until then the query weighs changed files itself.
- **Order.** The 100 best pieces of each search; then more for several good pieces in a file, words of the description in the
  name of the file or its directory, and a declaration of a name in the description; less for tests, examples, and
  further pieces of the same file. The rules follow [semble](https://github.com/MinishLab/semble) (MIT).
- **The model** is `cli/redvig/model/shimmer.bin`, made by `convert.py` beside it from the files of the model.
