"""Reads ELF, Mach-O, and PE files, and checks that a redvig core is what we ship (specs/cli/rust.md, § Binary).

Usage: python3 tools/release/binary_format.py PLATFORM BINARY

It needs no tool of the platform, so one machine can check the binaries of all of them.
"""

import hashlib
import struct
import sys

# Per platform: the format, its CPU number, and the system libraries that the core may load.
MACOS = {"/usr/lib/libSystem.B.dylib", "/usr/lib/libiconv.2.dylib", "/usr/lib/libc++.1.dylib"}
# What a stripped Mach-O file still defines: the linker adds the first, and Zig's linker keeps the second,
# a routine of Rust's standard library, as an export.
MACOS_SYMBOLS = {"__mh_execute_header", "_rust_eh_personality"}
WINDOWS = {"kernel32.dll", "ntdll.dll", "ws2_32.dll", "userenv.dll", "bcryptprimitives.dll",
           "api-ms-win-core-synch-l1-2-0.dll"}
PLATFORMS = {
    "linux-x64": ("ELF", 62, set()),
    "linux-arm64": ("ELF", 183, set()),
    "macos-arm64": ("Mach-O", 0x0100000C, MACOS),
    "windows-x64": ("PE", 0x8664, WINDOWS),
    "windows-arm64": ("PE", 0xAA64, WINDOWS),
}


def text(data, offset):
    if offset >= len(data):
        raise ValueError(f"no text at {offset}")
    return data[offset:data.index(b"\0", offset)].decode()


def elf(data):
    """Returns the CPU, the libraries, and the problems, as macho() and pe() do."""
    if data[:6] != b"\x7fELF\x02\x01":
        raise ValueError("not a 64-bit little-endian ELF file")
    machine, = struct.unpack_from("<H", data, 18)
    phoff, shoff = struct.unpack_from("<QQ", data, 32)
    phentsize, phnum, shentsize, shnum, shstrndx = struct.unpack_from("<5H", data, 54)
    problems, needed, strtab, loads = [], [], None, []
    for i in range(phnum):
        kind, _, offset, vaddr, _, filesz = struct.unpack_from("<IIQQQQ", data, phoff + i * phentsize)
        if kind == 1:
            loads.append((vaddr, filesz, offset))
        elif kind == 2:
            entries = [struct.unpack_from("<QQ", data, at) for at in range(offset, offset + filesz, 16)]
            needed = [value for tag, value in entries if tag == 1]
            strtab = next((value for tag, value in entries if tag == 5), None)
        elif kind == 3:
            problems.append(f"needs the dynamic loader {text(data, offset)}")
    libraries = []
    if needed:
        names = next(offset + strtab - vaddr for vaddr, filesz, offset in loads if vaddr <= strtab < vaddr + filesz)
        libraries = [text(data, names + value) for value in needed]
    sections = [struct.unpack_from("<IIQQQQ", data, shoff + i * shentsize) for i in range(shnum)]
    for name, kind, *_ in sections:
        name = text(data, sections[shstrndx][4] + name)
        # .dynsym (type 11) stays: a static-pie file relocates itself with it.
        if kind == 2:
            problems.append(f"has a symbol table: {name}")
        elif name.startswith((".debug", ".zdebug", ".gnu_debugdata")):
            problems.append(f"has debug information: {name}")
    return machine, libraries, problems


def macho(data):
    magic, cpu, _, filetype, ncmds = struct.unpack_from("<5I", data, 0)
    if magic != 0xFEEDFACF or filetype != 2:
        raise ValueError("not a 64-bit Mach-O executable")
    libraries, problems, signature, at = [], [], None, 32
    for _ in range(ncmds):
        command, size = struct.unpack_from("<II", data, at)
        if command in (0xC, 0x20, 0x80000018, 0x8000001F, 0x80000023):  # LC_LOAD_DYLIB and its variants
            libraries.append(text(data, at + struct.unpack_from("<I", data, at + 8)[0]))
        elif command == 0x19 and data[at + 8:at + 24].rstrip(b"\0") == b"__DWARF":
            problems.append("has debug information: __DWARF")
        elif command == 0x2:
            symoff, nsyms, stroff, _ = struct.unpack_from("<4I", data, at + 8)
            # Undefined symbols are the functions of the system libraries: the loader needs them.
            for i in range(nsyms):
                name, kind = struct.unpack_from("<IB", data, symoff + i * 16)
                if kind & 0xE0 or (kind & 0x0E and text(data, stroff + name) not in MACOS_SYMBOLS):
                    problems.append(f"has a symbol table with {text(data, stroff + name) or 'debug entries'}")
                    break
        elif command == 0x1D:
            signature, = struct.unpack_from("<I", data, at + 8)
        at += size
    problems += ["has no code signature"] if signature is None else code_signature(data, signature)
    return cpu, libraries, problems


def code_signature(data, start):
    """macOS on Apple silicon kills a program without a valid signature. Ours is ad hoc: hashes and no identity."""
    magic, _, count = struct.unpack_from(">3I", data, start)
    if magic != 0xFADE0CC0:
        raise ValueError("bad code signature")
    blobs = dict(struct.unpack_from(">II", data, start + 12 + i * 8) for i in range(count))
    at = start + blobs[0]
    magic, _, _, flags, hashes, _, _, slots, limit, hash_size, hash_type, _, page = \
        struct.unpack_from(">9I4B", data, at)
    if magic != 0xFADE0C02 or (hash_size, hash_type) != (32, 2):
        raise ValueError("the code signature has no SHA-256 code directory")
    problems = [] if flags & 2 else ["the code signature is not ad hoc"]
    actual = [hashlib.sha256(data[i:min(i + (1 << page), limit)]).digest() for i in range(0, limit, 1 << page)]
    signed = [data[at + hashes + i * 32:at + hashes + i * 32 + 32] for i in range(slots)]
    if limit != start or actual != signed:
        problems.append("the code signature does not match the file")
    return problems


def pe(data):
    header, = struct.unpack_from("<I", data, 0x3C)
    if data[:2] != b"MZ" or data[header:header + 4] != b"PE\0\0":
        raise ValueError("not a PE file")
    machine, count, _, symbols, nsymbols, optional_size = struct.unpack_from("<HHIIIH", data, header + 4)
    optional = header + 24
    if struct.unpack_from("<H", data, optional)[0] != 0x20B:
        raise ValueError("not a 64-bit PE file")
    # The linker puts the symbols into a .pdb file, which we do not ship.
    problems = ["has a COFF symbol table"] if symbols or nsymbols else []
    sections = []
    for at in range(optional + optional_size, optional + optional_size + count * 40, 40):
        _, address, size, offset = struct.unpack_from("<4I", data, at + 8)
        sections.append((address, size, offset))
        # Long names are "/<offset>": only files with a symbol table have them.
        if data[at:at + 8].startswith((b".debug", b"/")):
            problems.append("has a debug section")

    def offset_of(rva):
        return next(offset + rva - address for address, size, offset in sections if address <= rva < address + size)

    def directory(index, size, name):
        if index >= struct.unpack_from("<I", data, optional + 108)[0]:
            return
        rva, = struct.unpack_from("<I", data, optional + 112 + index * 8)
        at = offset_of(rva) if rva else None
        while at and any(entry := data[at:at + size]):
            yield text(data, offset_of(struct.unpack_from("<I", entry, name)[0])).lower()
            at += size

    # The imports, and the delayed imports.
    return machine, [*directory(1, 20, 12), *directory(13, 32, 4)], problems


def check(platform, data):
    """The reasons why these bytes are not the core of a release for this platform."""
    name, cpu, allowed = PLATFORMS[platform]
    try:
        found, libraries, problems = {"ELF": elf, "Mach-O": macho, "PE": pe}[name](data)
    except (ValueError, IndexError, KeyError, StopIteration, struct.error) as e:
        return [f"cannot be read as {name}: {e or type(e).__name__}"]
    if found != cpu:
        problems.insert(0, f"is for another CPU: {found:#x}, not {cpu:#x}")
    problems += [f"loads {library}" for library in libraries if library not in allowed]
    # A PE or Mach-O program always loads some: none means that we failed to read them.
    if allowed and not libraries:
        problems.append("loads no system library")
    return problems


if __name__ == "__main__":
    with open(sys.argv[2], "rb") as f:
        found = check(sys.argv[1], f.read())
    for problem in found:
        print(f"FAIL: {sys.argv[2]} {problem}", file=sys.stderr)
    if found:
        sys.exit(1)
    print(f"OK: {sys.argv[2]} is a stripped core for {sys.argv[1]}")
