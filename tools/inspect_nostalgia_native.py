#!/usr/bin/env python3
"""Temporary offline inspection of the pinned Nostalgia native library."""
from pathlib import Path
from elftools.elf.elffile import ELFFile
from capstone import Cs, CS_ARCH_ARM64, CS_MODE_ARM
from collections import deque

p = Path("lib/arm64-v8a/libhorizon_android.so")
data = p.read_bytes()
import hashlib
print("supplied library sha256", hashlib.sha256(data).hexdigest())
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

    print("=== targeted string cross references ===")
    needles = [
        b"HORIZON_GAME_LIBRARY", b"JunXmas/nos-releases", b"NOS_EDITION",
        b"android-launcher.json", b"horizon-update.apk", b"Checking for updates...",
    ]
    targets = {}
    for needle in needles:
        start = 0
        while True:
            offset = data.find(needle, start)
            if offset < 0:
                break
            address = vaddr(offset)
            if address is not None:
                targets.setdefault(address, []).append(needle.decode())
            start = offset + 1
    text = elf.get_section_by_name(".text")
    code = text.data()
    base = text.header.sh_addr
    md = Cs(CS_ARCH_ARM64, CS_MODE_ARM)
    md.detail = False
    pages = {}
    history = deque(maxlen=17)
    following = 0

    def immediate(text):
        return int(text.strip().lstrip("#"), 0)

    for instruction in md.disasm(code, base):
        history.append(instruction)
        if following:
            print(" ", hex(instruction.address), instruction.mnemonic, instruction.op_str)
            following -= 1
        operands = [part.strip() for part in instruction.op_str.split(",")]
        if instruction.mnemonic == "adrp" and len(operands) >= 2:
            try:
                pages[operands[0]] = immediate(operands[1])
            except ValueError:
                pass
        if instruction.mnemonic != "add" or len(operands) < 3 or operands[1] not in pages:
            continue
        try:
            address = pages[operands[1]] + immediate(operands[2])
        except ValueError:
            continue
        if address not in targets:
            continue
        print("xref", [hex(address)], targets[address], "at", hex(instruction.address))
        following = 20
        for nearby in history:
            print(" ", hex(nearby.address), nearby.mnemonic, nearby.op_str)
