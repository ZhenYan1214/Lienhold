#!/usr/bin/env python3
"""Used by run.sh, in its work folder.

count.py list    the snapshot's buckets, newest first: name hash
count.py count   merges what mainnet-count found and writes result.json
"""
import base64
import json
import sys
from pathlib import Path

EMPTY = "0" * 64
LISTS = {"live": "currentBuckets", "archived": "hotArchiveBuckets"}

# What a contract must offer for each question. These are function names in its compiled code.
TOKEN = {"balance", "transfer", "decimals"}
SEP57 = TOKEN | {"compliance", "set_compliance", "identity_verifier", "freeze_partial_tokens"}
MODULES = {"add_module_to"}


def buckets(snapshot):
    for kind, key in LISTS.items():
        for level, pair in enumerate(snapshot[key]):
            for part in ("curr", "snap"):
                if pair[part] != EMPTY:
                    yield kind, f"{kind}-{level:02d}-{part}", pair[part]


def uleb(code, at):
    value = shift = 0
    while True:
        byte = code[at]
        at += 1
        value |= (byte & 0x7F) << shift
        shift += 7
        if byte < 0x80:
            return value, at


def functions(code):
    """The names of the functions a wasm module exports."""
    names, at = set(), 8
    while at < len(code):
        section = code[at]
        size, at = uleb(code, at + 1)
        end = at + size
        if section == 7:
            total, at = uleb(code, at)
            for _ in range(total):
                length, at = uleb(code, at)
                name = code[at : at + length].decode()
                is_function = code[at + length] == 0
                _, at = uleb(code, at + length + 1)
                if is_function:
                    names.add(name)
        at = end
    return names


def strkey(contract):
    """The C... address of a contract id."""
    body = bytes([2 << 3]) + bytes.fromhex(contract)
    crc = 0
    for byte in body:
        crc ^= byte << 8
        for _ in range(8):
            crc = (crc << 1 ^ (0x1021 if crc & 0x8000 else 0)) & 0xFFFF
    return base64.b32encode(body + crc.to_bytes(2, "little")).decode()


def contracts(snapshot, wanted):
    """Contract id -> code hash. The first record seen is the newest and wins."""
    seen, entries = {}, 0
    for kind, name, _ in buckets(snapshot):
        if kind != wanted:
            continue
        *lines, end = Path(f"out/{name}.txt").read_text().splitlines()
        assert end.startswith("END"), name
        entries += int(end.split()[1])
        for line in lines:
            tag, key, *rest = line.split()
            if tag in ("I", "XI"):
                seen.setdefault(key, rest[0] if rest else None)
    return {k: v for k, v in seen.items() if v}, entries


def count(snapshot):
    code = {f.stem: functions(f.read_bytes()) for f in Path("wasm").glob("*.wasm")}
    result = {"network": snapshot["networkPassphrase"], "ledger": snapshot["currentLedger"]}
    for kind in LISTS:
        found, entries = contracts(snapshot, kind)
        custom = {c: h for c, h in found.items() if h != "SAC"}
        missing = {h for h in custom.values() if h not in code}
        having = lambda need: sorted(strkey(c) for c, h in custom.items() if need <= code.get(h, set()))
        result[kind] = {
            "entries_read": entries,
            "contracts": len(custom),
            "contracts_without_stored_code": sum(h in missing for h in custom.values()),
            "classic_asset_contracts": len(found) - len(custom),
            "tokens": len(having(TOKEN)),
            "sep57_tokens": having(SEP57),
            "compliance_contracts": having(MODULES),
        }
    Path("result.json").write_text(json.dumps(result, indent=1) + "\n")
    print(json.dumps(result, indent=1))


if __name__ == "__main__":
    snapshot = json.loads(Path("snapshot.json").read_text())
    if sys.argv[1] == "list":
        print("\n".join(f"{name} {h}" for _, name, h in buckets(snapshot)))
    else:
        count(snapshot)
