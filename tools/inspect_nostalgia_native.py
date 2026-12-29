#!/usr/bin/env python3
"""Temporary offline inspection of the pinned Nostalgia native library."""
from pathlib import Path
from elftools.elf.elffile import ELFFile

p = Path("lib/arm64-v8a/libhorizon_android.so")
data = p.read_bytes()
with p.open("rb") as f:
    elf = ELFFile(f)
    loads = [s for s in elf.iter_segments() if s.header.p_type == "PT_LOAD"]

    def vaddr(offset):
        for segment in loads:
            h = segment.header
            if h.p_offset <= offset < h.p_offset + h.p_filesz:
                return h.p_vaddr + offset - h.p_offset
        return None

    print("=== exact string locations ===")
    needles = [
        b"HORIZON_HOME", b"android-launcher.json", b"getFilesDir",
        b"internalDataPath", b"--home", b"--game-dir", b"NOS_EDITION",
        b"26.3", b"1.8.9",
    ]
    for needle in needles:
        start = 0
        found = []
        while True:
            i = data.find(needle, start)
            if i < 0:
                break
            found.append((i, vaddr(i)))
            start = i + 1
        print(needle.decode(), found)
        for off, va in found[:8]:
            print(" ", hex(off), hex(va) if va is not None else None,
                  repr(data[max(0, off - 80):off + len(needle) + 120]))
    print("=== symbols ===")
    sym = elf.get_section_by_name(".dynsym")
    for symbol in sym.iter_symbols():
        if symbol.name in ("android_main", "ANativeActivity_onCreate", "horizon_on_create") \
                or "getenv" in symbol.name or "chdir" in symbol.name:
            print(symbol.name, hex(symbol.entry.st_value), symbol.entry.st_size)
    for start, end in [(0x522000, 0x522f00), (0x4c8000, 0x4c9000), (0x54b000, 0x54ba00)]:
        print(f"=== bytes {start:x}..{end:x} ===")
        print(repr(data[start:end]))
