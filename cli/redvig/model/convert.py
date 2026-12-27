#!/usr/bin/env python3
"""Converts minishlab/shimmer (MIT, https://huggingface.co/minishlab/shimmer) into shimmer.bin, which redvig embeds.

Usage: convert.py DIR OUT, where DIR has tokenizer.json and model.safetensors of the model.

    magic    b"rvmodel1"
    n        u32, the number of tokens
    scale    f32, the largest weight
    tokens   n times: length u8, the bytes of the token
    codes    n times: count u8, then count times: token u16, weight u16 as a part of `scale`
"""
import json, struct, sys
from pathlib import Path

src, out = Path(sys.argv[1]), Path(sys.argv[2])
vocab = json.loads((src / "tokenizer.json").read_text(encoding="utf-8"))["model"]["vocab"]
tokens = [t.encode() for t, _ in sorted(vocab.items(), key=lambda kv: kv[1])]
raw = (src / "model.safetensors").read_bytes()
size = struct.unpack("<Q", raw[:8])[0]
header, body = json.loads(raw[8 : 8 + size]), raw[8 + size :]


def array(name, code):
    start, end = header[name]["data_offsets"]
    return struct.unpack(f"<{(end - start) // struct.calcsize(code)}{code}", body[start:end])


ends, columns, values = array("embeddings.indptr", "q"), array("embeddings.indices", "i"), array("embeddings.data", "f")
assert len(tokens) == len(ends) - 1 < 65536 and min(values) >= 0
scale = max(values)
data = bytearray(b"rvmodel1" + struct.pack("<If", len(tokens), scale))
for t in tokens:
    data += bytes([len(t)]) + t
for a, b in zip(ends, ends[1:]):
    data += bytes([b - a])
    for i in range(a, b):
        data += struct.pack("<HH", columns[i], round(values[i] / scale * 65535))
out.write_bytes(data)
print(len(tokens), "tokens,", len(values), "weights,", len(data), "bytes")
