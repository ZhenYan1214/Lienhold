import { C, UNIT, Refused, read, wallet, isProtected, codeOf, steady } from "./chain.js";

const P = window.PROOF;
const EXPLORER = "https://stellar.expert/explorer";
const T = {
  bad: "Not confirmed", fail: "Testnet did not answer", tx: "Transaction", contract: "Contract",
  live: ["The rule, tested on a real wallet", { on: "The demo token checks every transfer with Lienhold", two: "One wallet holds pledges for two different lenders", over: "Moving one share more than is free is refused", free: "Moving a free share is allowed" }],
  apps: ["Two lending apps, one record", { on: "One wallet now holds a pledge from each app", first: "The loan app pledged 600,000 shares to Bank A", second: "The second app pledged 250,000 to Bank B", refused: "Sending more than both apps left free failed on the ledger", claim: "Bank B collected through its app, and Bank A's pledge did not change" }],
  wizard: ["On a token made by OpenZeppelin's RWA Wizard, code unchanged", { on: "The token checks every transfer with Lienhold", pledge: "A holder pledged shares and kept them in the wallet", free: "The free shares still moved", claim: "The lender collected after the due date, with no power given by the issuer" }],
  mainnet: ["On the code of a token that is live on mainnet", { same: "The copy on testnet runs the same code as the mainnet token", on: "The token checks every transfer with Lienhold", pledge: "A holder pledged shares and kept them in the wallet", free: "The free shares still moved", claim: "The lender collected after the due date" }],
  loan: ["A $500,000 loan against 600,000 shares", { accept: "The borrower pledged and got the cash in one transaction", refused: "Sending more than the free shares failed on the ledger", free: "Free shares moved while the loan was open", repay: "Repayment unlocked everything", claim: "On a second loan, the lender collected the debt plus 1% and the rest unlocked" }],
  margin: ["When the fund loses value", { fall: "The fund price fell to $0.92", call: "The lender made a margin call", add: "The borrower pledged 40,000 more shares and the call ended", back: "The price recovered, and the borrower took 40,000 shares back", claim: "After a second fall nobody answered, and the lender collected a day early" }],
  lost: ["When the borrower loses the wallet", { move: "The issuer moved the shares to a new wallet, and the pledge moved with them", repay: "The new wallet repaid the loan and unlocked them" }],
};

const confirmed = (hash, expected = true) => steady(async () => {
  const r = await fetch(`https://horizon-testnet.stellar.org/transactions/${hash}`);
  if (r.status === 404) return false;
  if (!r.ok) throw new Error(`horizon ${r.status}`);
  return (await r.json()).successful === expected;
});
const sample = wallet(C.OTHER);
sample.catch(() => {});
/** Asks the network what would happen. Nothing is signed or sent. */
const tryMove = async (extra) => {
  const w = await sample;
  const amount = extra ? w.shares - w.frozen - w.pledged + UNIT : UNIT;
  try {
    await read(C.TOKEN, "transfer", { from: C.OTHER, to: C.LENDER, amount });
    return "moved";
  } catch (e) {
    if (e instanceof Refused) return e.from === C.REG && e.code === 7 ? "pledged" : `error ${e.code}`;
    throw e;
  }
};
const txRow = (key, hash) => ({ key, link: ["tx", hash], run: () => confirmed(hash, key !== "refused") });
/** Lienhold added to a token that this repository did not make. */
const installed = (token, registry, txs) => [
  { key: "on", link: ["contract", token], run: () => read(registry, "is_protected", { token }) },
  ...Object.entries(txs).map((x) => txRow(...x)),
];
const groups = [
  ["live", [
    { key: "on", link: ["contract", C.REG], run: isProtected },
    { key: "two", link: ["contract", C.REG], run: async () => new Set((await sample).liens.map((l) => l.secured_party)).size >= 2 },
    { key: "over", link: ["contract", C.TOKEN], run: async () => (await tryMove(true)) === "pledged" },
    { key: "free", link: ["contract", C.TOKEN], run: async () => (await tryMove(false)) === "moved" },
  ]],
  ["apps", [
    { key: "on", link: ["contract", C.DESK], run: async () => (await wallet(P.appsHolder)).liens.map((l) => l.agent).join() === [P.appsLoan, C.DESK].join() },
    ...Object.entries(P.apps).map((x) => txRow(...x)),
  ]],
  ["wizard", installed(P.wizardToken, P.wizardRegistry, P.wizard)],
  ["mainnet", [
    { key: "same", net: "public", link: ["contract", P.mainnetOriginal], run: async () => (await codeOf(P.mainnetOriginal, true)) === (await codeOf(P.mainnetToken)) },
    ...installed(P.mainnetToken, P.mainnetRegistry, P.mainnet),
  ]],
  ["loan", Object.entries(P.loan).map((x) => txRow(...x))],
  ["margin", Object.entries(P.margin).map((x) => txRow(...x))],
  ["lost", Object.entries(P.lost).map((x) => txRow(...x))],
];

const $ = (id) => document.getElementById(id);
function el(tag, props = {}, ...kids) {
  const n = Object.assign(document.createElement(tag), props);
  n.append(...kids);
  return n;
}
const MARK = { ok: "✓", bad: "✕", fail: "!" };
const rowsOf = groups.flatMap(([, rows]) => rows);
$("groups").replaceChildren(...groups.map(([g, rows]) => el("section", {}, el("h2", {}, T[g][0]), el("ul", {}, ...rows.map((r) => {
  const href = `${EXPLORER}/${r.net ?? "testnet"}/${r.link.join("/")}`;
  return (r.node = el("li", {}, el("span", { className: "mark" }), el("span", {}, T[g][1][r.key]), el("a", { className: "tx", href, target: "_blank", rel: "noopener" }, T[r.link[0]])));
})))));
function draw() {
  for (const r of rowsOf) {
    if (r.node.dataset.state === (r.state ?? "wait")) continue;
    r.node.dataset.state = r.node.className = r.state ?? "wait";
    r.node.firstChild.replaceChildren(r.state ? MARK[r.state] : el("i", { className: "spin" }));
    if (r.state === "bad" || r.state === "fail") r.node.children[1].append(el("em", {}, T[r.state]));
  }
  const ok = rowsOf.filter((r) => r.state === "ok").length, bar = el("i");
  bar.style.width = `${(ok / rowsOf.length) * 100}%`;
  $("score").replaceChildren(el("strong", {}, `${ok} of ${rowsOf.length}`), rowsOf.every((r) => r.state) ? "confirmed" : "confirmed so far", el("div", { className: "meter" }, bar));
}
draw();
for (const [, rows] of groups) for (const r of rows)
  r.run().then((ok) => (r.state = ok === true ? "ok" : "bad"), (e) => { console.error(e); r.state = "fail"; }).then(draw);
