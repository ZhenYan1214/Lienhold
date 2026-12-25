import { C, UNIT, Refused, read, send, newKey, loadKey, fund, snapshot } from "./chain.js";
import { T } from "./text.js";

const $ = (id) => document.getElementById(id);
const EXPLORER = "https://stellar.expert/explorer/testnet";
const STORE = "lienhold-demo-v2";

// ---- state ----
const saved = JSON.parse(sessionStorage.getItem(STORE) ?? "null");
const s = {
  lang: localStorage.getItem("lienhold-lang") ?? (navigator.language.startsWith("zh") ? "zh" : "en"),
  tab: saved?.tab ?? "lender",
  secrets: saved?.secrets ?? null,
  loanId: saved?.loanId ?? null,
  log: saved?.log ?? [],
  form: { pledge: "60", cash: "", due: "120", send: "", freeze: "10" },
  snap: null,
  busy: null,
};
let keys = s.secrets && { borrower: loadKey(s.secrets.borrower), lender: loadKey(s.secrets.lender) };
const t = () => T[s.lang];
const save = () =>
  sessionStorage.setItem(STORE, JSON.stringify({ tab: s.tab, secrets: s.secrets, loanId: s.loanId, log: s.log }));

// ---- small helpers ----
function el(tag, props = {}, ...kids) {
  const n = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k.startsWith("on")) n.addEventListener(k.slice(2), v);
    else if (k in n && k !== "role") n[k] = v;
    else n.setAttribute(k, v);
  }
  n.append(...kids.filter((x) => x != null));
  return n;
}
const link = (href, text) => el("a", { href, target: "_blank", rel: "noopener" }, text);
const fmt = (units, digits = 2) =>
  (Number(units) / 1e7).toLocaleString("en-US", { maximumFractionDigits: digits });
const xlm = (units) => `${fmt(units)} XLM`;
const short = (a) => `${a.slice(0, 4)}…${a.slice(-4)}`;
const time = (sec) =>
  new Date(Number(sec) * 1000).toLocaleString(s.lang === "zh" ? "zh-TW" : "en-GB", { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", second: "2-digit" });
const nowSec = () => Math.floor(Date.now() / 1000);
const min = (a, b) => (a < b ? a : b);
/** "12.5" -> 125000000n, or null if it is not a positive amount. */
function units(text) {
  if (!/^\d{1,9}(\.\d{1,7})?$/.test(text.trim())) return null;
  const [a, b = ""] = text.trim().split(".");
  const v = BigInt(a) * UNIT + BigInt(b.padEnd(7, "0"));
  return v > 0n ? v : null;
}
const free = () => {
  const f = s.snap.shares - s.snap.frozen - s.snap.pledged;
  return f > 0n ? f : 0n;
};
/** Seconds until the loan is due. Ledgers close every few seconds, so allow for that lag. */
const timeLeft = () => Number(s.snap.loan.terms.due) + 7 - nowSec();
const overdue = () => timeLeft() <= 0;
const active = () => s.snap?.loan?.active[0];
const xlmPrice = () => (s.snap?.quote ? Number(s.snap.quote.cash_price) / 10 ** (s.snap.quote.cash_scale - 7) : null);
/** Shares that cover a debt plus the 1% penalty at today's prices. */
function sharesFor(debt) {
  const q = s.snap.quote;
  if (!q) return null;
  const top = debt * 10100n * q.cash_price * 10n ** BigInt(q.collateral_scale);
  const bottom = 10000n * q.collateral_price * 10n ** BigInt(q.cash_scale);
  return (top + bottom - 1n) / bottom;
}
const withFee = (v) => (v * 102n) / 100n;

// ---- why something was refused, in plain words ----
function reason(e) {
  if (!(e instanceof Refused)) return ["network"];
  const key = {
    [C.REG]: { 3: "balance", 5: "notDue", 7: "pledged", 8: "nothing", 11: "nothing" },
    [C.LOAN]: { 2: "terms", 3: "notDue", 7: "price", 8: "cover" },
    // The token uses one code both for "too few" and for "frozen".
    [C.TOKEN]: { 100: "balance", 300: "balance", 303: s.snap?.frozen > 0n ? "frozenShares" : "balance" },
  }[e.from]?.[e.code];
  return key ? [key] : ["other", e.code];
}

// ---- actions ----
async function refresh() {
  if (!keys) return;
  s.snap = await snapshot(keys.borrower.publicKey(), keys.lender.publicKey(), s.loanId);
  if (s.loanId && !s.snap.loan) s.loanId = null;
}
function note(item) {
  s.log.unshift(item);
  s.latest = item;
  save();
}
/** Runs one action, then logs what happened in words that match its button. */
async function act(name, args, work) {
  if (s.busy) return;
  s.busy = name;
  s.latest = null;
  render();
  try {
    const { hash, ev, evArgs = [] } = await work();
    note({ ev, args: evArgs, hash });
  } catch (e) {
    console.error(e);
    note({ no: name, args, why: reason(e), refused: e instanceof Refused });
  }
  try {
    await refresh();
  } catch (e) {
    console.error(e);
  }
  s.busy = null;
  save();
  render();
}

/** The made-up fund price goes stale after four days. Anyone may restamp it. */
const freshPrice = (key) => send(key, C.NAV, "republish", { asset: { tag: "Stellar", values: [C.TOKEN] } });

const start = () =>
  act("start", [], async () => {
    const k = { borrower: newKey(), lender: newKey() };
    await Promise.all([fund(k.borrower), fund(k.lender)]);
    await Promise.all([
      send(k.borrower, C.PLAY, "join", { account: k.borrower.publicKey(), with_shares: true }),
      send(k.lender, C.PLAY, "join", { account: k.lender.publicKey(), with_shares: false }),
    ]);
    if (!(await read(C.LOAN, "get_quote", { collateral: C.TOKEN, cash: C.CASH }))) await freshPrice(k.borrower);
    keys = k;
    s.secrets = { borrower: k.borrower.secret(), lender: k.lender.secret() };
    s.tab = "lender";
    return { ev: "ready" };
  });

const offer = (pledge, cash) =>
  act("offer", [], async () => {
    const terms = {
      lender: keys.lender.publicKey(), borrower: keys.borrower.publicKey(),
      cash: C.CASH, principal: cash, repay_amount: withFee(cash),
      collateral: C.TOKEN, collateral_amount: pledge, due: BigInt(nowSec() + Number(s.form.due)),
    };
    const r = await send(keys.lender, C.LOAN, "offer", { terms });
    s.loanId = r.result.toString();
    s.tab = "borrower";
    return { hash: r.hash, ev: "offer", evArgs: [xlm(cash), fmt(pledge)] };
  });

const accept = () =>
  act("accept", [], async () => {
    if (!s.snap.quote) await freshPrice(keys.borrower);
    const r = await send(keys.borrower, C.LOAN, "accept", { id: BigInt(s.loanId) });
    s.form.send = "";
    return { hash: r.hash, ev: "accept", evArgs: [fmt(s.snap.loan.terms.collateral_amount)] };
  });

const repay = () =>
  act("repay", [], async () => {
    const n = s.snap.pledged;
    const r = await send(keys.borrower, C.LOAN, "repay", { id: BigInt(s.loanId) });
    return { hash: r.hash, ev: "repay", evArgs: [fmt(n)] };
  });

const cancel = () =>
  act("cancel", [], async () => {
    const r = await send(keys.lender, C.LOAN, "cancel", { id: BigInt(s.loanId) });
    return { hash: r.hash, ev: "cancel" };
  });

const claim = () =>
  act("claim", [], async () => {
    const before = s.snap.pledged;
    const id = BigInt(s.loanId);
    const r = await send(keys.lender, C.LOAN, "claim_default", { id });
    const open = await read(C.LOAN, "get_loan", { id });
    return open
      ? { hash: r.hash, ev: "partial", evArgs: [fmt(r.result)] }
      : { hash: r.hash, ev: "claim", evArgs: [fmt(r.result), fmt(before - r.result)] };
  });

const sendShares = (n) =>
  act("send", [fmt(n)], async () => {
    const r = await send(keys.borrower, C.TOKEN, "transfer", { from: keys.borrower.publicKey(), to: C.OTHER, amount: n });
    return { hash: r.hash, ev: "send", evArgs: [fmt(n)] };
  });

const freeze = (n) =>
  act("freeze", [], async () => {
    const r = await send(keys.borrower, C.PLAY, "set_freeze", { account: keys.borrower.publicKey(), amount: n });
    return { hash: r.hash, ev: n ? "freeze" : "unfreeze", evArgs: [fmt(n)] };
  });

/** Picks the demo up again after the page was reloaded. */
async function load() {
  s.busy = "load";
  render();
  try {
    await refresh();
  } catch (e) {
    console.error(e);
    note({ no: "load", args: [], why: ["network"] });
  }
  s.busy = null;
  render();
}

function startOver() {
  sessionStorage.removeItem(STORE);
  location.reload();
}

// ---- drawing ----
function drawGrid(node, total, counts, label) {
  const kinds = counts.flatMap(([kind, n]) => Array(n).fill(kind));
  while (node.children.length < total) node.append(el("i", { className: "cell" }));
  [...node.children].forEach((c, i) => (c.className = `cell ${kinds[i] ?? ""}`));
  node.setAttribute("aria-label", label);
}

function drawWallets() {
  const x = t();
  const example = keys ? 0n : UNIT;
  const v = s.snap ?? { shares: 100n * example, pledged: 60n * example, frozen: 0n, lenderShares: 0n, liens: [] };
  const whole = (u) => Math.round(Number(u) / 1e7);
  const free_ = v.shares - v.pledged - v.frozen > 0n ? v.shares - v.pledged - v.frozen : 0n;
  const pledged = min(v.pledged, v.shares);
  const rows = [["pledged", v.pledged], ["frozen", v.frozen], ["free", free_]].filter(([k, n]) => k !== "frozen" || n > 0n);
  const cells = whole(v.shares);
  const p = Math.min(whole(pledged), cells);
  const f = Math.min(whole(v.frozen), cells);
  // A freeze takes free shares first. What is left over sits on top of the pledge.
  const both = Math.max(0, p + f - cells);
  drawGrid($("grid"), 100, [["pledged", p - both], ["pledged iced", both], ["frozen", f - both], ["free", cells - p - f + both]], rows.map(([k, n]) => `${x[k]}: ${fmt(n)}`).join(", "));
  $("legend").replaceChildren(...rows.map(([k, n]) => el("div", {}, el("i", { className: `cell ${k}` }), el("dt", {}, x[k]), el("dd", {}, fmt(n)))));
  const gone = whole(v.lenderShares);
  drawGrid($("gridL"), 40 * Math.max(1, Math.ceil(gone / 40)), [["free", gone]], x.shares(fmt(v.lenderShares)));
  $("lenderText").textContent = x.shares(fmt(v.lenderShares)) + (s.snap ? `, ${xlm(v.lenderCash)}` : "");
  $("addrB").textContent = keys ? `${short(keys.borrower.publicKey())}${s.snap ? `, ${xlm(v.cash)}` : ""}` : x.example;
  $("addrL").textContent = keys ? short(keys.lender.publicKey()) : x.example;

  const lender = keys ? short(keys.lender.publicKey()) : "GBAP…TNBJ";
  const liens = s.snap ? v.liens.map((l) => [x.shares(fmt(l.amount)), x.until(lender, time(l.enforceable_after))]) : keys ? [] : [[x.shares("60"), lender]];
  const row = (...c) => el("tr", {}, ...c.map((y) => el("td", {}, y)));
  $("records").replaceChildren(
    row(x.recToken, x.shares(fmt(v.frozen)), v.frozen > 0n ? x.recTokenWho : "–"),
    ...(liens.length ? liens.map(([a, b]) => row(x.recReg, a, b)) : [row(x.recReg, x.shares("0"), x.recNone)]),
  );
}

/** One log line. Reasons are kept as keys, so they follow the language switch. */
function entry(e, tag) {
  const x = t();
  const say = (v, args) => (typeof v === "function" ? v(...args) : v);
  if (e.ev)
    return el(tag, {}, el("strong", {}, say(x.ev[e.ev], e.args)), e.hash ? el("small", {}, link(`${EXPLORER}/tx/${e.hash}`, x.viewTx)) : null);
  return el(tag, { className: "no" }, el("strong", {}, say(x.no[e.no], e.args)), el("small", {}, `${say(x.why[e.why[0]], [e.why[1]])}${e.refused ? ` ${x.notSent}` : ""}`));
}

function drawLog() {
  $("log").replaceChildren(...(s.log.length ? s.log.map((e) => entry(e, "li")) : [el("li", {}, el("small", {}, t().logEmpty))]));
}

const button = (name, text, onclick, second) =>
  el("button", { type: "button", className: second ? "btn second" : "btn", disabled: !!s.busy, onclick }, s.busy === name ? t().busy : text);
function input(name, label, attrs = {}) {
  const i = el("input", { id: `f-${name}`, inputMode: "decimal", autocomplete: "off", value: s.form[name], ...attrs, oninput: (e) => { s.form[name] = e.target.value; e.target.setCustomValidity(""); attrs.changed?.(); } });
  return el("label", {}, label, i);
}
/** Reads an amount field, or points at it if it is not a usable number. */
function amount(name) {
  const v = units(s.form[name]);
  if (v === null) {
    const i = $(`f-${name}`);
    i.setCustomValidity(t().badNumber);
    i.reportValidity();
  }
  return v;
}
const stack = (...k) => el("div", { className: "stack" }, ...k);
const go = (tab) => { s.tab = tab; s.latest = null; save(); render(); $(`tab-${tab}`).focus(); };
const p = (...k) => el("p", {}, ...k);

function hint() {
  const h = t().hint;
  const loan = s.snap.loan;
  const b = s.tab === "borrower";
  if (s.tab === "issuer") return h.freeze;
  if (!loan) return b ? h.goLender : h.offer;
  if (!active() && overdue()) return h.expired;
  if (!active()) return b ? h.accept : h.goAccept;
  if (overdue()) return b ? h.goClaim : h.claim;
  const tried = s.log.some((e) => e.no === "send");
  return tried ? h.repay : b ? h.over(fmt(free() + UNIT)) : h.goBorrower;
}

function borrowerPanel() {
  const x = t(), loan = s.snap.loan, out = [];
  if (!loan) out.push(stack(p(x.noOffer), el("button", { type: "button", className: "link", onclick: () => go("lender") }, x.toLender)));
  else if (!active() && overdue()) out.push(stack(p(x.expired), el("button", { type: "button", className: "link", onclick: () => go("lender") }, x.toLender)));
  else if (!active())
    out.push(stack(p(el("strong", {}, x.offerP(xlm(loan.terms.principal), fmt(loan.terms.collateral_amount))), " ", x.repayBy(xlm(loan.terms.repay_amount), time(loan.terms.due))), button("accept", x.accept(fmt(loan.terms.collateral_amount)), accept)));
  else
    out.push(stack(p(el("strong", {}, x.owe(xlm(active().debt))), " ", el("span", { className: "count" })), button("repay", x.repay(xlm(active().debt)), repay)));
  if (!s.form.send) s.form.send = fmt(active() ? free() + UNIT : min(free(), 5n * UNIT)).replace(/,/g, "");
  out.push(stack(el("h2", {}, x.sendT), p(x.sendP(fmt(free()))), el("div", { className: "fields" }, input("send", x.sendN)),
    button("send", x.sendB, () => { const n = amount("send"); if (n) sendShares(n); }, true)));
  return out;
}

function lenderPanel() {
  const x = t(), loan = s.snap.loan;
  if (!loan) {
    const price = xlmPrice();
    const most = Number(free()) / 1e7;
    if (Number(s.form.pledge) > most && most >= 1) Object.assign(s.form, { pledge: String(Math.floor(most)), cash: "" });
    // Suggest a loan worth about 80% of the pledge.
    if (!s.form.cash) s.form.cash = String(price ? Math.max(1, Math.floor((Number(s.form.pledge) * 0.8) / price / 1.02 / 10) * 10) : 100);
    const cost = p();
    const update = () => {
      const c = units(s.form.cash);
      cost.textContent = c && price ? x.offerCost(xlm(withFee(c)), `$${((Number(withFee(c)) / 1e7) * price).toFixed(2)}`) : "";
    };
    update();
    const due = el("select", { onchange: (e) => (s.form.due = e.target.value) }, new Option(x.min, "120"), new Option(x.day, "86400"));
    due.value = s.form.due;
    return [stack(el("div", { className: "fields" }, input("pledge", x.fPledge), input("cash", x.fCash, { changed: update }), el("label", {}, x.fDue, due)), cost,
      button("offer", x.offerB, () => { const a = amount("pledge"), c = a && amount("cash"); if (a && c) offer(a, c); }))];
  }
  if (!active()) return [stack(p(overdue() ? x.expired : x.waiting), button("cancel", x.cancel, cancel, true))];
  const need = sharesFor(active().debt);
  const got = need && min(need, s.snap.pledged);
  return [stack(p(el("strong", {}, xlm(active().debt)), " ", el("span", { className: "count" })), got ? p(x.claimP(fmt(got), fmt(s.snap.pledged - got))) : null, button("claim", x.claim, claim))];
}

function issuerPanel() {
  const x = t();
  return [stack(el("h2", {}, x.freezeT), p(x.freezeP), el("div", { className: "fields" }, input("freeze", x.freezeN)),
    button("freeze", x.freezeB, () => { const n = amount("freeze"); if (n) freeze(n); }),
    s.snap.frozen > 0n ? el("button", { type: "button", className: "link", disabled: !!s.busy, onclick: () => freeze(0n) }, x.unfreeze) : null)];
}

function drawPanel() {
  const x = t(), panel = $("panel");
  const focused = document.activeElement?.id;
  if (!s.snap && keys) {
    const again = el("button", { type: "button", className: "btn", disabled: !!s.busy, onclick: load }, s.busy ? x.loading : x.retry);
    panel.replaceChildren(stack(el("h2", {}, x.loadingT), again), stack(el("button", { type: "button", className: "link", onclick: startOver }, x.over)));
    return;
  }
  if (!s.snap) {
    panel.replaceChildren(stack(el("h2", {}, x.startT), p(x.startP),
      el("button", { type: "button", id: "start", className: "btn", disabled: !!s.busy, onclick: start }, s.busy ? x.starting : x.start)));
    return;
  }
  const order = ["borrower", "lender", "issuer"];
  const tabs = el("div", { className: "tabs", role: "tablist" }, ...order.map((r, i) =>
    el("button", { type: "button", id: `tab-${r}`, role: "tab", "aria-selected": String(s.tab === r), "aria-controls": "role", tabIndex: s.tab === r ? 0 : -1, onclick: () => go(r),
      onkeydown: (e) => { const d = { ArrowRight: 1, ArrowLeft: 2 }[e.key]; if (d) go(order[(i + d) % 3]); } }, x.roles[r])));
  const body = { borrower: borrowerPanel, lender: lenderPanel, issuer: issuerPanel }[s.tab]();
  // The newest result sits next to the button that caused it, not only in the log.
  panel.replaceChildren(tabs, el("div", { id: "role", role: "tabpanel", "aria-labelledby": `tab-${s.tab}` }, s.latest ? el("div", { className: "latest" }, entry(s.latest, "div")) : null, el("p", { className: "hint" }, hint()), ...body),
    stack(el("button", { type: "button", className: "link", disabled: !!s.busy, onclick: startOver }, x.over)));
  if (focused) $(focused)?.focus();
  tick();
}

let wasDue = false;
function tick() {
  const loan = s.snap?.loan;
  if (!loan) return;
  const left = timeLeft();
  const hms = left > 3600 ? `${Math.floor(left / 3600)}:${String(Math.floor((left % 3600) / 60)).padStart(2, "0")}:${String(left % 60).padStart(2, "0")}` : `${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`;
  document.querySelectorAll(".count").forEach((n) => (n.textContent = left > 0 ? t().dueIn(hms) : t().overdue));
  const due = left <= 0;
  if (due !== wasDue) {
    wasDue = due;
    if (!s.busy) drawPanel();
  }
}

function drawStatic() {
  const x = t();
  document.documentElement.lang = s.lang === "zh" ? "zh-Hant" : "en";
  document.querySelectorAll("[data-t]").forEach((n) => (n.textContent = x[n.dataset.t]));
  $("lang").textContent = x.other;
  $("how").replaceChildren(...x.how.map((v) => el("li", {}, v)));
  $("limits").replaceChildren(...x.limits.map((v) => el("li", {}, v)));
  $("contracts").replaceChildren(...Object.entries(x.names).map(([k, v]) => el("li", {}, link(`${EXPLORER}/contract/${C[k]}`, v))));
}

function render() {
  drawWallets();
  drawLog();
  drawPanel();
}

$("lang").addEventListener("click", () => {
  s.lang = s.lang === "zh" ? "en" : "zh";
  localStorage.setItem("lienhold-lang", s.lang);
  drawStatic();
  render();
});
setInterval(tick, 1000);
drawStatic();
if (keys) load();
else render();
