import { C, UNIT, Refused, read, wallet, isProtected, steady } from "./chain.js";

const P = window.PROOF;
const EXPLORER = "https://stellar.expert/explorer/testnet";
const T = {
  en: {
    other: "中文", net: "Stellar testnet", back: "Demo", h1: "Checked live, right now",
    lead: "Each result below was read from testnet when you opened this page.",
    wait: "Checking…", ok: "Confirmed", bad: "Not confirmed", fail: "Testnet did not answer", tx: "Transaction", contract: "Contract",
    live: ["The rule, tested on a real wallet", { on: "The demo token checks every transfer with Lienhold", two: "One wallet holds pledges for two different lenders", over: "Moving one share more than is free is refused", free: "Moving a free share is allowed" }],
    wizard: ["On a token made by OpenZeppelin's RWA Wizard, code unchanged", { on: "The token checks every transfer with Lienhold", pledge: "A holder pledged shares and kept them in the wallet", free: "The free shares still moved", claim: "The lender collected after the due date, with no power given by the issuer" }],
    loan: ["A $500,000 loan against 600,000 shares", { accept: "The borrower pledged and got the cash in one transaction", refused: "Sending more than the free shares failed on the ledger", free: "Free shares moved while the loan was open", repay: "Repayment unlocked everything", claim: "On a second loan, the lender collected the debt plus 1% and the rest unlocked" }],
    margin: ["When the fund loses value", { fall: "The fund price fell to $0.92", call: "The lender made a margin call", add: "The borrower pledged 40,000 more shares and the call ended", back: "The price recovered, and the borrower took 40,000 shares back", claim: "After a second fall nobody answered, and the lender collected a day early" }],
    lost: ["When the borrower loses the wallet", { move: "The issuer moved the shares to a new wallet, and the pledge moved with them", repay: "The new wallet repaid the loan and unlocked them" }],
  },
  zh: {
    other: "English", net: "Stellar 測試網", back: "試玩", h1: "現在就當場查證",
    lead: "下面的結果，都是你打開頁面時才向測試網查到的。",
    wait: "查證中…", ok: "已證實", bad: "未證實", fail: "測試網沒有回應", tx: "交易", contract: "合約",
    live: ["用真實錢包測試規則", { on: "示範代幣每次轉帳都會先問 Lienhold", two: "同一個錢包，抵押給兩個不同的出借人", over: "比可動用的多轉一份，被拒絕", free: "轉出可動用的一份，可以" }],
    wizard: ["裝在 OpenZeppelin 官方精靈產生的代幣上，程式碼沒改", { on: "這個代幣每次轉帳都會先問 Lienhold", pledge: "持有人抵押份額，份額仍留在錢包", free: "可動用的份額照常轉出", claim: "到期後出借人收取份額，發行方沒有給任何權力" }],
    loan: ["用 60 萬份抵押，借 50 萬美元", { accept: "抵押和拿錢在同一筆交易完成", refused: "轉出超過可動用的份額，在鏈上失敗", free: "借款期間，可動用的份額照常轉出", repay: "還款後全部解鎖", claim: "另一筆借款逾期，出借人收取欠款加 1%，其餘解鎖" }],
    margin: ["基金跌價時", { fall: "基金價格跌到 $0.92", call: "出借人要求追加保證金", add: "借款人再抵押 40,000 份，要求解除", back: "價格回升，借款人取回 40,000 份", claim: "第二次跌價沒人補足，出借人提前一天收取" }],
    lost: ["借款人弄丟錢包時", { move: "發行方把份額移到新錢包，抵押也跟著過去", repay: "用新錢包還款，份額解鎖" }],
  },
};
let lang = localStorage.getItem("lienhold-lang") ?? (navigator.language.startsWith("zh") ? "zh" : "en");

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
const groups = [
  ["live", [
    { key: "on", link: ["contract", C.REG], run: isProtected },
    { key: "two", link: ["contract", C.REG], run: async () => new Set((await sample).liens.map((l) => l.secured_party)).size >= 2 },
    { key: "over", link: ["contract", C.TOKEN], run: async () => (await tryMove(true)) === "pledged" },
    { key: "free", link: ["contract", C.TOKEN], run: async () => (await tryMove(false)) === "moved" },
  ]],
  ["wizard", [{ key: "on", link: ["contract", P.wizardToken], run: () => read(P.wizardRegistry, "is_protected", { token: P.wizardToken }) }, ...Object.entries(P.wizard).map((x) => txRow(...x))]],
  ["loan", Object.entries(P.loan).map((x) => txRow(...x))],
  ["margin", Object.entries(P.margin).map((x) => txRow(...x))],
  ["lost", Object.entries(P.lost).map((x) => txRow(...x))],
];

const $ = (id) => document.getElementById(id);
function draw() {
  const x = T[lang];
  document.documentElement.lang = lang === "zh" ? "zh-Hant" : "en";
  for (const k of ["net", "back", "h1", "lead"]) $(k).textContent = x[k];
  $("lang").textContent = x.other;
  $("groups").replaceChildren(...groups.map(([g, rows]) => {
    const list = document.createElement("ul");
    for (const r of rows) {
      const li = document.createElement("li"), text = document.createElement("span"), a = document.createElement("a"), state = document.createElement("strong");
      li.className = r.state ?? "wait";
      text.textContent = x[g][1][r.key];
      Object.assign(a, { href: `${EXPLORER}/${r.link.join("/")}`, target: "_blank", rel: "noopener", textContent: x[r.link[0]] });
      state.textContent = x[r.state ?? "wait"];
      li.append(state, text, a);
      list.append(li);
    }
    const box = document.createElement("section"), h = document.createElement("h2");
    h.textContent = x[g][0];
    box.append(h, list);
    return box;
  }));
}
$("lang").addEventListener("click", () => {
  lang = lang === "zh" ? "en" : "zh";
  localStorage.setItem("lienhold-lang", lang);
  draw();
});
draw();
for (const [, rows] of groups) for (const r of rows)
  r.run().then((ok) => (r.state = ok === true ? "ok" : "bad"), (e) => { console.error(e); r.state = "fail"; }).then(draw);
