#!/usr/bin/env python3
"""Classify the trivial functions bound in the GV100 HAL tables.

Many HAL slots are bound to a few bytes that only return a constant. This tool
runs every bound function of at most 40 bytes that has no relocation, with
distinct readable and writable scratch objects as arguments, and records the
returned value and whether it read or wrote memory. A function that touches no
memory returns the same value for any arguments.

Static original-instruction evidence for these leaf functions only.
"""
import hashlib
import json
from pathlib import Path
import struct

from elftools.elf.elffile import ELFFile
from unicorn import (UC_ARCH_X86, UC_HOOK_MEM_READ, UC_HOOK_MEM_WRITE, UC_MODE_64, Uc, UcError)
from unicorn.x86_const import (UC_X86_REG_RAX, UC_X86_REG_RCX, UC_X86_REG_RDI, UC_X86_REG_RDX,
                               UC_X86_REG_RIP, UC_X86_REG_RSI, UC_X86_REG_RSP, UC_X86_REG_R8,
                               UC_X86_REG_R9)

ROOT = Path(__file__).resolve().parents[1]
ORIGINAL = Path("/home/geodd/nvidia-driver/analysis-580.178.04/extracted/kernel/nvidia/nv-kernel.o_binary")
DIGEST = "5269a23ffba19a17fe16f076463e7ad4151254659441d1711bee6c6221ff6f4b"
TEXT, SCRATCH, STACK, STOP = 0x10000000, 0x30000000, 0x40000000, 0x50000000
LIMIT = 40
assert hashlib.sha256(ORIGINAL.read_bytes()).hexdigest() == DIGEST
with ORIGINAL.open("rb") as stream:
    elf = ELFFile(stream)
    symbols = {symbol.name: symbol for symbol in elf.get_section_by_name(".symtab").iter_symbols()}
    text = bytes(elf.get_section_by_name(".text").data())
    relocated = sorted(relocation["r_offset"]
                       for relocation in elf.get_section_by_name(".rela.text").iter_relocations())
import bisect  # noqa: E402

cpu = Uc(UC_ARCH_X86, UC_MODE_64)
for address, size in ((TEXT, (len(text) + 4095) & ~4095), (SCRATCH, 0x600000), (STACK, 0x10000),
                      (STOP, 0x1000)):
    cpu.mem_map(address, size)
cpu.mem_write(TEXT, text)
touched = {"read": 0, "write": 0}
cpu.hook_add(UC_HOOK_MEM_READ, lambda *a: touched.__setitem__("read", touched["read"] + 1),
             begin=SCRATCH, end=SCRATCH + 0x600000 - 1)
cpu.hook_add(UC_HOOK_MEM_WRITE, lambda *a: touched.__setitem__("write", touched["write"] + 1),
             begin=SCRATCH, end=SCRATCH + 0x600000 - 1)
ARGUMENTS = (UC_X86_REG_RDI, UC_X86_REG_RSI, UC_X86_REG_RDX, UC_X86_REG_RCX, UC_X86_REG_R8,
             UC_X86_REG_R9)


def classify(name):
    symbol = symbols.get(name)
    if symbol is None or symbol["st_size"] > LIMIT:
        return None
    start, size = symbol["st_value"], symbol["st_size"]
    if bisect.bisect_left(relocated, start) != bisect.bisect_left(relocated, start + size):
        return None
    results = []
    for fill in (0x00, 0xff):
        cpu.mem_write(SCRATCH, bytes([fill]) * 0x600000)
        touched.update(read=0, write=0)
        for index, register in enumerate(ARGUMENTS):
            cpu.reg_write(register, SCRATCH + 0x100000 * index + 0x8000)
        cpu.reg_write(UC_X86_REG_RAX, 0x5a5a5a5a5a5a5a5a)
        cpu.reg_write(UC_X86_REG_RSP, STACK + 0xff00)
        cpu.mem_write(STACK + 0xff00, struct.pack("<Q", STOP))
        try:
            cpu.emu_start(TEXT + start, STOP, count=200)
        except UcError:
            return None
        if cpu.reg_read(UC_X86_REG_RIP) != STOP:
            return None
        results.append((cpu.reg_read(UC_X86_REG_RAX), touched["read"], touched["write"]))
    (first, reads, writes), (second, _, _) = results
    if reads or writes or first != second:
        return {"bytes": size, "kind": "touches-memory", "reads": reads, "writes": writes}
    if first == 0x5a5a5a5a5a5a5a5a:
        return {"bytes": size, "kind": "returns-nothing"}
    return {"bytes": size, "kind": "constant", "eax": f"{first & 0xffffffff:#x}"}


bindings = json.loads((ROOT / "reports/gv100-engine-hal-bindings.json").read_text())
tables = {"OBJGPU": bindings["gpu_object"]["hal_slots"]}
tables.update({entry["class_label"] or f"ordinal{entry['engine_ordinals0'][0]}": entry["hal_slots"]
               for entry in bindings["classes"]})
tables.update({entry["class_label"]: entry["hal_slots"]
               for entry in bindings.get("other_objects", ())})
functions, per_class = {}, {}
for label, slots in tables.items():
    trivial = 0
    for slot in slots.values():
        name = slot["function"]
        if name not in functions:
            functions[name] = classify(name)
        trivial += functions[name] is not None and functions[name]["kind"] != "touches-memory"
    per_class[label] = {"slots": len(slots), "constant_or_empty_slots": trivial}
classified = {name: result for name, result in sorted(functions.items()) if result}
report = {"original_sha256": DIGEST, "size_limit_bytes": LIMIT,
          "scope": "Leaf functions bound in the GV100 HAL tables that are at most the size limit "
                   "and contain no relocation, executed with scratch arguments. `constant` and "
                   "`returns-nothing` functions touched no memory in either run.",
          "functions": classified, "classes": per_class,
          "totals": {"bound_functions": len(functions), "classified": len(classified),
                     "constant_or_empty": sum(1 for r in classified.values()
                                              if r["kind"] != "touches-memory")}}
(ROOT / "reports/gv100-hal-stub-bodies.json").write_text(json.dumps(report, indent=1) + "\n")
print(report["totals"])
slots = sum(entry["slots"] for entry in per_class.values())
print("slots", slots, "bound to constant or empty bodies",
      sum(entry["constant_or_empty_slots"] for entry in per_class.values()))
