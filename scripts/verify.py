#!/usr/bin/env python3
"""Checks the published claims against Stellar testnet. Needs only Python: no keys, no installs.

1. The code each contract runs is the code in deployments/wasm.sha256. CI rebuilds this
   repository on every push and fails if the result differs from that file by one byte.
2. GitHub signed that it built that code from this repository (SEP-55).
3. Every transaction in the run logs exists and ended the way the log says.
4. The mainnet token in deployments/mainnet-code-run.txt runs the code we tested on testnet.
"""
import base64, json, pathlib, re, struct, sys, time, urllib.error, urllib.request
from concurrent.futures import ThreadPoolExecutor

root = pathlib.Path(__file__).resolve().parent.parent / "deployments"
text = lambda name: (root / name).read_text(encoding="utf-8")
REPO = "ZhenYan1214/Lienhold"
bad, skipped = 0, ""


def get(url, body=None):
    req = urllib.request.Request(url, json.dumps(body).encode() if body else None,
                                 {"Content-Type": "application/json", "User-Agent": "lienhold-verify"})
    for wait in (1, 2, 4, 8, None):
        try:
            return json.load(urllib.request.urlopen(req, timeout=20))
        except urllib.error.HTTPError as e:
            if e.code == 404:
                return None
            if wait is None or e.code == 403: raise
        except OSError:
            if wait is None: raise
        time.sleep(wait)


TESTNET, MAINNET = "https://soroban-testnet.stellar.org", "https://mainnet.sorobanrpc.com"


def code_of(contract, network=TESTNET):
    """SHA-256 of the wasm a contract runs, read from its ledger entry."""
    raw = base64.b32decode(contract)[1:33]
    # LedgerKey: contract data, contract address, instance key, persistent
    key = struct.pack(">II", 6, 1) + raw + struct.pack(">II", 20, 1)
    r = get(network, {"jsonrpc": "2.0", "id": 1, "method": "getLedgerEntries",
            "params": {"keys": [base64.b64encode(key).decode()]}})
    for entry in r["result"].get("entries") or []:
        data = base64.b64decode(entry["xdr"])
        at = data.find(struct.pack(">II", 19, 0))  # contract instance that runs uploaded wasm
        if at >= 0:
            return data[at + 8:at + 40].hex()


def signed(digest):
    """True if GitHub's record says our main branch built the file with this SHA-256."""
    r = get(f"https://api.github.com/repos/{REPO}/attestations/sha256:{digest}")
    for a in (r or {}).get("attestations", []):
        proof = json.loads(base64.b64decode(a["bundle"]["dsseEnvelope"]["payload"]))
        source = proof["predicate"]["buildDefinition"]["resolvedDependencies"][0]["uri"]
        if proof["subject"][0]["digest"]["sha256"] == digest and source == f"git+https://github.com/{REPO}@refs/heads/main":
            return True
    return False


def ended(tx):
    r = get(f"https://horizon-testnet.stellar.org/transactions/{tx}")
    return r and r["successful"]


def report(ok, line):
    global bad
    bad += not ok
    print("ok  " if ok else "BAD ", line)


built = {name[:-5]: digest for digest, name in (l.split() for l in text("wasm.sha256").splitlines())}
env = dict(l.split("=", 1) for l in text("testnet.env").splitlines())
installs = {"RWA Wizard token": text("wizard-run.txt"), "mainnet code": text("mainnet-code-run.txt")}
field = lambda run, label: re.search(rf"^{label}\s+(C[A-Z2-7]{{55}})", run, re.M)[1]
runs = {"REG": "pledge_registry", "ENF": "enforcer", "LOAN": "loan", "TOKEN": "demo_token", "COMP": "demo_compliance",
        "IDENT": "demo_identity", "NAV": "demo_oracle", "CASH": "demo_cash", "PLAY": "demo_playground", "DESK": "desk"}
contracts = [(env[k], wasm, "") for k, wasm in runs.items()]
for name, run in installs.items():
    contracts += [(field(run, "Registry"), "pledge_registry", f" ({name})"), (field(run, "Enforcer"), "enforcer", f" ({name})")]
real = installs["mainnet code"]
copies = [(field(real, f"Mainnet {part.lower()}"), field(real, part)) for part in ("Token", "Compliance")]

log = [(m[2], m[1], "failed on the ledger" not in m[1])
       for m in re.finditer(r"^PASS  (.+?)  tx=([0-9a-f]{64})", text("testnet-run.txt") + text("second-app-run.txt"), re.M)]
log += [(h, f"{name} run", True) for name, run in installs.items() for h in dict.fromkeys(re.findall(r"/tx/([0-9a-f]{64})", run))]

with ThreadPoolExecutor(4) as pool:
    for (c, wasm, where), code in zip(contracts, pool.map(code_of, [c[0] for c in contracts])):
        report(code == built[wasm], f"{c} runs {wasm}{where}")
    for original, copy in copies:
        report(code_of(original, MAINNET) == code_of(copy), f"{original} on mainnet runs the code tested on testnet")
    try:
        for (wasm, _), ok in zip(built.items(), pool.map(signed, built.values())):
            report(ok, f"GitHub signed that it built {wasm} from this repository")
    except urllib.error.HTTPError as e:  # GitHub allows 60 questions an hour without a login
        skipped = " (GitHub's signatures not checked)"
        print(f"skip GitHub's signatures: it answered {e.code}, try again in an hour")
    for (tx, label, want), got in zip(log, pool.map(ended, [l[0] for l in log])):
        report(got is want, f"{tx[:12]}… {'succeeded' if got else 'failed' if got is False else 'not found'}: {label}")
print("ALL CHECKS PASSED" + skipped if not bad else f"{bad} CHECKS FAILED")
sys.exit(bad > 0)
