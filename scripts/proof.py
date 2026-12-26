#!/usr/bin/env python3
"""Turns the two run logs into web/proof-data.js, so the proof page never drifts from them."""
import json, pathlib, re

root = pathlib.Path(__file__).resolve().parent.parent
run = (root / "deployments/testnet-run.txt").read_text(encoding="utf-8")
wiz = (root / "deployments/wizard-run.txt").read_text(encoding="utf-8")
for name, text in (("testnet-run", run), ("wizard-run", wiz)):
    if "ALL PASSED" not in text:
        raise SystemExit(f"{name}.txt did not pass")
tx = lambda label: re.search(rf"PASS  {re.escape(label)}  tx=([0-9a-f]{{64}})", run).group(1)
after = lambda head: re.search(rf"== {re.escape(head)}\n(?:https://\S*/tx/)([0-9a-f]{{64}})", wiz).group(1)
field = lambda name: re.search(rf"^{name}\s+(C[A-Z2-7]{{55}})", wiz, re.M).group(1)
data = {
    "loan": {
        "accept": tx("borrower accepts loan A"),
        "refused": tx("the same transfer sent anyway, failed on the ledger"),
        "free": tx("moving 50,000 free shares"),
        "repay": tx("repay loan A"),
        "claim": tx("lender claims after the due date"),
    },
    "margin": {
        "fall": tx("fund price is now $0.92"),
        "call": tx("margin call"),
        "add": tx("borrower adds 40,000 shares"),
        "back": tx("borrower takes back 40,000 shares"),
        "claim": tx("lender claims after the notice"),
    },
    "lost": {
        "move": tx("issuer moves the lost wallet's shares to the new one"),
        "repay": tx("new wallet repays the loan"),
    },
    "wizard": {
        "pledge": after("Borrower pledges 600,000"),
        "free": after("Free shares still move"),
        "claim": after("After the due date the lender collects"),
    },
    "wizardToken": field("Token"),
    "wizardRegistry": field("Registry"),
}
(root / "web/proof-data.js").write_text(
    "// Written by scripts/proof.py from the logs in deployments/.\nwindow.PROOF = " + json.dumps(data, indent=2) + ";\n",
    encoding="utf-8", newline="\n")
print("ok")
