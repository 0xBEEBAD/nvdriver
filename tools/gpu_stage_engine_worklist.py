#!/usr/bin/env python3
"""Derive the per-engine stage callback work list from the live dispatch labels.

Input is the observed original-driver capture in
reports/gpu-live-engine-labels.json. The output lists every immediate callback
that is not one of the three shared default no-ops. It records what the
original attempted on a GV100; it does not say which callbacks the Rust driver
implements, and PreInit callbacks were not part of that capture.
"""
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "reports/gpu-live-engine-labels.json"
STAGES = ("InitUnlocked", "InitLocked", "PreLoad", "Load")
raw = SOURCE.read_bytes()
labels = json.loads(raw)
engines = []
unique = {}
for engine in labels["engines"]:
    callbacks = {}
    for stage in STAGES:
        callback = engine["callbacks"].get(stage)
        if callback and not callback.get("shared_default_noop"):
            callbacks[stage] = callback["symbol"]
            unique.setdefault(callback["symbol"], stage)
    engines.append({
        "engine_ordinal0": engine["engine_ordinal0"],
        "class_label": engine.get("class_label"),
        "load_position0": engine["phase_positions0"].get("Load"),
        "callbacks": callbacks,
    })
report = {
    "source": "reports/gpu-live-engine-labels.json",
    "source_sha256": hashlib.sha256(raw).hexdigest(),
    "scope": "Observed immediate engine callbacks on the first GV100 object group under the "
             "original driver. Callbacks are wrappers that may dispatch to a selected HAL "
             "body. No PreInit callbacks, completion status or Rust coverage is recorded.",
    "engine_count": len(engines),
    "engines_with_callbacks": sum(1 for engine in engines if engine["callbacks"]),
    "callback_attempts": sum(len(engine["callbacks"]) for engine in engines),
    "unique_callbacks": len(unique),
    "unique_callbacks_by_stage": {
        stage: sorted(name for name, first in unique.items() if first == stage) for stage in STAGES
    },
    "engines": engines,
}
(ROOT / "reports/gpu-stage-engine-worklist.json").write_text(json.dumps(report, indent=1) + "\n")
print(f"{report['callback_attempts']} callback attempts, {report['unique_callbacks']} unique, "
      f"across {report['engines_with_callbacks']} of {report['engine_count']} engines")

# Static extension: read every engine-state vtable slot from the original
# relocations for engines whose class metadata the capture identified uniquely.
from collections import Counter  # noqa: E402

from elftools.elf.elffile import ELFFile  # noqa: E402

ORIGINAL = Path("/home/geodd/nvidia-driver/analysis-580.178.04/extracted/kernel/nvidia/nv-kernel.o_binary")
DIGEST = "5269a23ffba19a17fe16f076463e7ad4151254659441d1711bee6c6221ff6f4b"
SLOTS = {0x30: "ConstructEngine", 0x38: "InitMissing", 0x40: "PreInitLocked",
         0x48: "PreInitUnlocked", 0x50: "InitLocked", 0x58: "InitUnlocked", 0x60: "PreLoad",
         0x68: "Load", 0x70: "PostLoad", 0x78: "PreUnload", 0x80: "Unload",
         0x88: "PostUnload", 0x90: "StateDestroy", 0x98: "IsPresent"}
assert hashlib.sha256(ORIGINAL.read_bytes()).hexdigest() == DIGEST
metadata = {}
for entry in labels["method_catalog"].values():
    if entry.get("shared_default_noop"):
        continue
    offsets = {int(candidate["metadata_engstate_rodata_offset"], 16)
               for candidate in entry["candidates"]}
    metadata.setdefault(entry["symbol"], set()).update(offsets)
wanted = {}
for engine in labels["engines"]:
    found = None
    for callback in engine["callbacks"].values():
        offsets = metadata.get(callback["symbol"])
        if offsets:
            found = offsets if found is None else found & offsets
    if found and len(found) == 1:
        wanted[engine["engine_ordinal0"]] = next(iter(found))
with ORIGINAL.open("rb") as stream:
    elf = ELFFile(stream)
    symbols = list(elf.get_section_by_name(".symtab").iter_symbols())
    text_index = elf.get_section_index(".text")
    by_value = {symbol["st_value"]: symbol.name for symbol in symbols
                if symbol["st_shndx"] == text_index and symbol.name.startswith("_nv")}
    needed = {base + slot: (base, slot) for base in set(wanted.values()) for slot in SLOTS}
    resolved = {}
    for relocation in elf.get_section_by_name(".rela.rodata").iter_relocations():
        key = needed.get(relocation["r_offset"])
        if key is None:
            continue
        target = symbols[relocation["r_info_sym"]]
        name = target.name or by_value.get(target["st_value"] + relocation["r_addend"])
        resolved[key] = name
defaults = {}
for slot, stage in SLOTS.items():
    counts = Counter(resolved.get((base, slot)) for base in set(wanted.values()))
    defaults[stage] = counts.most_common(1)[0][0]
static_attempts = Counter()
for engine in report["engines"]:
    base = wanted.get(engine["engine_ordinal0"])
    if base is None:
        engine["static_slots"] = None
        continue
    slots = {}
    for slot, stage in SLOTS.items():
        name = resolved.get((base, slot))
        if name != defaults[stage]:
            slots[stage] = name
            static_attempts[stage] += 1
    engine["metadata_engstate_rodata_offset"] = hex(base)
    engine["static_slots"] = slots
    for stage in STAGES:
        observed = engine["callbacks"].get(stage)
        assert observed == slots.get(stage), (engine["engine_ordinal0"], stage, observed, slots)
report["static_scope"] = (
    "static_slots lists every engine-state vtable slot that differs from the most common "
    "target for that slot, read from the original relocations. It is null where the capture "
    "did not identify one class. The four captured stages agree with the static slots for "
    "every engine listed. A static slot is not evidence that the callback ran.")
report["static_default_targets"] = defaults
report["static_non_default_slots"] = dict(static_attempts)
report["engines_with_static_slots"] = sum(1 for e in report["engines"] if e["static_slots"] is not None)
(ROOT / "reports/gpu-stage-engine-worklist.json").write_text(json.dumps(report, indent=1) + "\n")
print("static non-default slots:", dict(static_attempts),
      "for", report["engines_with_static_slots"], "engines")

# Resolve each wrapper to the body bound in its class vtable. A wrapper loads
# the derived object's vtable and jumps through one slot; the slot's relocation
# in the class metadata names the selected body.
from capstone import CS_ARCH_X86, CS_MODE_64, Cs  # noqa: E402

roots = {}
for entry in labels["method_catalog"].values():
    for candidate in entry["candidates"]:
        roots[int(candidate["metadata_engstate_rodata_offset"], 16)] = (
            int(candidate["root_rtti_rodata_offset"], 16),
            candidate["engstate_subobject_offset"])
disassembler = Cs(CS_ARCH_X86, CS_MODE_64)
with ORIGINAL.open("rb") as stream:
    elf = ELFFile(stream)
    symbols = list(elf.get_section_by_name(".symtab").iter_symbols())
    by_name = {symbol.name: symbol for symbol in symbols}
    text_index = elf.get_section_index(".text")
    text = elf.get_section_by_name(".text").data()
    by_value = {symbol["st_value"]: symbol.name for symbol in symbols
                if symbol["st_shndx"] == text_index and symbol.name.startswith("_nv")}
    rodata_relocations = {}
    for relocation in elf.get_section_by_name(".rela.rodata").iter_relocations():
        target = symbols[relocation["r_info_sym"]]
        rodata_relocations[relocation["r_offset"]] = (
            target.name or by_value.get(target["st_value"] + relocation["r_addend"]))


def wrapper_slot(name):
    """Vtable displacement a thunk jumps through, or None when it is a body."""
    symbol = by_name[name]
    code = bytes(text[symbol["st_value"]:symbol["st_value"] + min(symbol["st_size"], 64)])
    loads = [instruction for instruction in disassembler.disasm(code, 0)
             if instruction.mnemonic == "mov" and instruction.op_str.startswith("rax, qword ptr [rax")]
    if symbol["st_size"] > 48 or len(loads) != 1:
        return None
    match = re.search(r"\[rax \+ (0x[0-9a-f]+|\d+)\]", loads[0].op_str)
    return int(match[1], 0) if match else None


import re  # noqa: E402

bodies = Counter()
unique_bodies = set()
for engine in report["engines"]:
    if not engine.get("static_slots"):
        continue
    root, _ = roots[int(engine["metadata_engstate_rodata_offset"], 16)]
    engine["class_vtable_rodata_offset"] = hex(root)
    resolved_bodies = {}
    for stage, wrapper in engine["static_slots"].items():
        slot = wrapper_slot(wrapper)
        if slot is None:
            resolved_bodies[stage] = {"wrapper": wrapper, "body": wrapper, "kind": "direct"}
        else:
            body = rodata_relocations.get(root + slot)
            resolved_bodies[stage] = {"wrapper": wrapper, "vtable_slot": hex(slot), "body": body,
                                      "kind": "class-vtable"}
        bodies[resolved_bodies[stage]["kind"]] += 1
        if resolved_bodies[stage]["body"]:
            unique_bodies.add(resolved_bodies[stage]["body"])
    engine["bodies"] = resolved_bodies
report["body_scope"] = (
    "bodies maps each non-default slot to the function bound in the class vtable that the "
    "wrapper jumps through, read statically. That function may itself select a HAL variant "
    "by chip at run time; the binding shown is the class's static table, not a traced call.")
report["body_kinds"] = dict(bodies)
report["unique_bodies"] = len(unique_bodies)
(ROOT / "reports/gpu-stage-engine-worklist.json").write_text(json.dumps(report, indent=1) + "\n")
print("bodies:", dict(bodies), "unique", len(unique_bodies))
