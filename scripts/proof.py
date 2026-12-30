#!/usr/bin/env python3
"""Turns the run logs into web/proof-data.js, so the proof page never drifts from them."""
import json, pathlib, re

root = pathlib.Path(__file__).resolve().parent.parent
run = (root / "deployments/testnet-run.txt").read_text(encoding="utf-8")
wiz = (root / "deployments/wizard-run.txt").read_text(encoding="utf-8")
real = (root / "deployments/mainnet-code-run.txt").read_text(encoding="utf-8")
apps = (root / "deployments/second-app-run.txt").read_text(encoding="utf-8")
for name, text in (("testnet-run", run), ("second-app-run", apps), ("wizard-run", wiz), ("mainnet-code-run", real)):
    if "ALL PASSED" not in text:
        raise SystemExit(f"{name}.txt did not pass")
tx = lambda label, log=run: re.search(rf"PASS  {re.escape(label)}  tx=([0-9a-f]{{64}})", log).group(1)
after = lambda log, head: re.search(rf"== {re.escape(head)}\n(?:https://\S*/tx/)([0-9a-f]{{64}})", log).group(1)
field = lambda log, name: re.search(rf"^{name}\s+(C[A-Z2-7]{{55}})", log, re.M).group(1)
pledge_run = lambda log: {
    "pledge": after(log, "Borrower pledges 600,000"),
    "free": after(log, "Free shares still move"),
    "claim": after(log, "After the due date the lender collects"),
}
data = {
    "apps": {
        "first": tx("loan app: holder pledges 600,000 shares to bank A and gets the cash", apps),
        "second": tx("desk app: the same holder pledges 250,000 shares to bank B", apps),
        "refused": tx("the transfer sent anyway, failed on the ledger", apps),
        "claim": tx("desk app: bank B was not paid and collects its 250,000 shares", apps),
    },
    "appsHolder": re.search(r"^Holder\s+(G[A-Z2-7]{55})", apps, re.M).group(1),
    "appsLoan": field(apps, "Loan app"),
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
    "wizard": pledge_run(wiz),
    "wizardToken": field(wiz, "Token"),
    "wizardRegistry": field(wiz, "Registry"),
    "mainnet": pledge_run(real),
    "mainnetOriginal": field(real, "Mainnet token"),
    "mainnetToken": field(real, "Token"),
    "mainnetRegistry": field(real, "Registry"),
}
(root / "web/proof-data.js").write_text(
    "// Written by scripts/proof.py from the logs in deployments/.\nwindow.PROOF = " + json.dumps(data, indent=2) + ";\n",
    encoding="utf-8", newline="\n")
print("ok")
