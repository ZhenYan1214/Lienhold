import { C, UNIT, Refused, read, send, sendAnyway, newKey, loadKey, fund, snapshot, useDesk, wallet, isProtected, validAddress, toHex, fromHex, progress, warm } from "./chain.js";
import { T } from "./text.js";

const $ = (id) => document.getElementById(id);
const EXPLORER = "https://stellar.expert/explorer/testnet";
const STORE = "lienhold-demo-v5";
const BANKS = ["A", "B"];
const LOT = 10_000n * UNIT; // one square on the certificate
const FULL = 100n * LOT;
// The loan contract's own rules (see scripts/deploy.sh): highest debt at the start, and when a margin call is allowed.
const START = 0.85, CALL = 0.9;

// ---- state ----
const saved = JSON.parse(sessionStorage.getItem(STORE) ?? "null");
const s = {
  tab: saved?.tab ?? "A",
  secrets: saved?.secrets ?? null,
  loans: saved?.loans ?? { A: null, B: null },
  desk: saved?.desk ?? null, // this visitor's own loan contract and fund price
  log: saved?.log ?? [],
  form: { A: { due: "86400" }, B: { due: "86400" }, send: "", freeze: "100,000", price: "0.91" },
  snap: null,
  busy: null,
  latest: null,
};
let keys = s.secrets && Object.fromEntries(Object.entries(s.secrets).map(([who, k]) => [who, loadKey(k)]));
if (s.desk) useDesk(s.desk);
const t = () => T;
const save = () =>
  sessionStorage.setItem(STORE, JSON.stringify({ tab: s.tab, secrets: s.secrets, loans: s.loans, desk: s.desk, log: s.log }));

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
const fmt = (u) => (Number(u) / 1e7).toLocaleString("en-US", { maximumFractionDigits: 0 });
const usd = (u) => `$${fmt(u)}`;
const short = (a) => `${a.slice(0, 4)}…${a.slice(-4)}`;
const min = (a, b) => (a < b ? a : b);
const max = (a, b) => (a > b ? a : b);
const time = (sec) =>
  new Date(Number(sec) * 1000).toLocaleString("en-GB", { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
const nowSec = () => Math.floor(Date.now() / 1000);
/** "12,000.5" -> 120005000000n, or null if it is not a positive amount. */
function units(text = "") {
  const v = text.trim().replace(/,/g, "");
  if (!/^\d{1,10}(\.\d{1,7})?$/.test(v)) return null;
  const [a, b = ""] = v.split(".");
  const n = BigInt(a) * UNIT + BigInt(b.padEnd(7, "0"));
  return n > 0n ? n : null;
}
const free = () => max(s.snap.shares - s.snap.frozen - s.snap.pledged, 0n);
const loanOf = (b) => s.snap?.[b].loan;
const activeOf = (b) => loanOf(b)?.active[0];
/** The network's time is that of its last ledger, usually up to this many seconds ago. */
const LAG = 9;
/** Seconds until a loan is due. */
const leftOf = (b) => Number(loanOf(b).terms.due) + LAG - nowSec();
const overdue = (b) => leftOf(b) <= 0;
const clock = (n) => {
  const p = (v) => String(v).padStart(2, "0");
  return n > 3600 ? `${Math.floor(n / 3600)}:${p(Math.floor((n % 3600) / 60))}:${p(n % 60)}` : `${Math.floor(n / 60)}:${p(n % 60)}`;
};
/** Seconds left to answer a margin call, or null if there is none. */
const callLeft = (b) => (activeOf(b)?.called_until == null ? null : Number(activeOf(b).called_until) + LAG - nowSec());
const unanswered = (b) => callLeft(b) !== null && callLeft(b) <= 0;
const dueText = (b) => {
  if (overdue(b)) return t().overdue;
  if (callLeft(b) === null) return t().dueIn(clock(leftOf(b)));
  return unanswered(b) ? t().noAnswer : t().answerIn(clock(callLeft(b)));
};
/** Interest for the demo: 5 cents per $100. */
const withFee = (v) => (v * 10005n) / 10000n;
const price = (p, scale) => Number(p) / 10 ** scale;
const sharePrice = () => (s.snap?.quote ? price(s.snap.quote.collateral_price, 14 + 7) * 1e7 : null);
/** A debt as a part of what the shares are worth. */
function ratioOf(debt, shares) {
  const q = s.snap.quote;
  if (!q || !debt || !shares) return null;
  return (Number(debt) * price(q.cash_price, q.cash_scale)) / (Number(shares) * price(q.collateral_price, q.collateral_scale));
}
const ltv = (cash, shares) => ratioOf(cash && withFee(cash), shares);
const ratio = (b) => (activeOf(b) ? ratioOf(activeOf(b).debt, heldFor(b)) : null);
/** What ends a margin call: more shares, or cash. A little extra covers a price tick. */
function answer(b) {
  const r = ratio(b), debt = activeOf(b).debt, held = heldFor(b);
  const up = (x, step) => BigInt(Math.max(1, Math.ceil(x / Number(step)))) * step;
  const shares = up((Number(held) * r * 1.001) / START - Number(held), LOT);
  const cash = up(Number(debt) * (1 - START / (r * 1.001)), 1000n * UNIT);
  return { shares: shares <= free() ? shares : null, cash: min(cash, debt - 1n) };
}
/** Whole lots a loan no longer needs, or null if there are too few to bother. */
function spare(b) {
  const r = ratio(b), held = Number(heldFor(b));
  if (!r || callLeft(b) !== null || overdue(b)) return null;
  const n = (BigInt(Math.floor(held - (held * r * 1.001) / START)) / LOT) * LOT;
  return n >= 2n * LOT ? n : null;
}
/** Shares that cover a debt plus the 1% penalty at today's prices. */
function sharesFor(debt) {
  const q = s.snap.quote;
  if (!q) return null;
  const top = debt * 10100n * q.cash_price * 10n ** BigInt(q.collateral_scale);
  const bottom = 10000n * q.collateral_price * 10n ** BigInt(q.cash_scale);
  return (top + bottom - 1n) / bottom;
}

// ---- why something was refused, in plain words ----
function reason(e) {
  if (!(e instanceof Refused)) return ["network"];
  const key = {
    [C.REG]: { 3: "balance", 5: "notDue", 7: "pledged", 8: "nothing", 11: "nothing" },
    [s.desk?.loan]: { 2: "terms", 3: "notDue", 7: "price", 8: "cover", 11: "covered" },
    // The token uses one code both for "too few" and for "frozen".
    [C.TOKEN]: { 100: "balance", 300: "balance", 303: s.snap?.frozen > 0n ? "frozenShares" : "balance" },
    [C.CASH]: { 100: "cash" },
  }[e.from]?.[e.code];
  // Before the due date a bank may only collect once a margin call went unanswered.
  if (key === "notDue" && BANKS.some((b) => s.snap && callLeft(b) !== null)) return ["callOpen"];
  return key ? [key] : ["other", e.code];
}

// ---- actions ----
async function refresh() {
  if (!keys) return;
  s.snap = await snapshot(keys.borrower.publicKey(), { A: keys.A.publicKey(), B: keys.B.publicKey() }, s.loans, s.desk.loan);
  for (const b of BANKS) if (s.loans[b] && !loanOf(b)) s.loans[b] = null;
}
function note(item) {
  item.at = Date.now();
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
    note({ no: name.split(" ")[0], args, why: reason(e), refused: e instanceof Refused, hash: e.hash });
  }
  try {
    await refresh();
  } catch (e) {
    console.error(e);
  }
  s.busy = null;
  save();
  if (name === "start") swap(() => { opening(-1); render(); scrollTo({ top: 0, behavior: "instant" }); });
  else render();
  // On a small screen the answer can sit above what was pressed.
  const said = document.querySelector(".latest");
  said?.scrollIntoView({ block: "nearest" });
  // The pressed button is often gone by now. Focus the answer, so a keyboard or a screen reader goes on from there.
  if (document.activeElement === document.body) said?.focus({ preventScroll: true });
  if (s.latest?.why?.[0] === "pledged") shake();
  if (!keys) return;
  // The wallet check below follows along, unless the visitor is looking at another wallet.
  const mine = keys.borrower.publicKey();
  if (s.latest?.ev === "ready") $("lookAddr").value = mine;
  if ($("lookAddr").value === mine) look(mine, true);
}
// Bank names in the log are stored as "@A".
const at = (b) => `@${b}`;

const start = () =>
  act("start", [], async () => {
    opening(0);
    const k = { borrower: newKey(), A: newKey(), B: newKey(), issuer: newKey() };
    opening(1);
    await Promise.all(Object.values(k).map(fund));
    opening(2);
    const [desk] = await Promise.all([
      send(k.issuer, C.PLAY, "open_desk", { account: k.issuer.publicKey() }),
      ...["borrower", "A", "B"].map((r) => send(k[r], C.PLAY, "join", { account: k[r].publicKey(), borrower: r === "borrower" })),
    ]);
    s.desk = desk.result;
    useDesk(s.desk);
    keys = k;
    s.secrets = Object.fromEntries(Object.entries(k).map(([r, key]) => [r, key.secret()]));
    s.tab = "A";
    return { ev: "ready" };
  });

const offer = (b, pledge, cash) =>
  act(`offer ${b}`, [], async () => {
    const terms = {
      lender: keys[b].publicKey(), borrower: keys.borrower.publicKey(),
      cash: C.CASH, principal: cash, repay_amount: withFee(cash),
      collateral: C.TOKEN, collateral_amount: pledge, due: BigInt(nowSec() + Number(s.form[b].due)),
    };
    const r = await send(keys[b], s.desk.loan, "offer", { terms });
    s.loans[b] = toHex(r.result);
    s.tab = "borrower";
    s.form[b] = { due: s.form[b].due };
    return { hash: r.hash, ev: "offer", evArgs: [at(b), usd(cash), fmt(pledge)] };
  });

const accept = (b) =>
  act(`accept ${b}`, [], async () => {
    const r = await send(keys.borrower, s.desk.loan, "accept", { id: fromHex(s.loans[b]) });
    s.form.send = "";
    return { hash: r.hash, ev: "accept", evArgs: [fmt(loanOf(b).terms.collateral_amount), at(b)] };
  });

const repay = (b) =>
  act(`repay ${b}`, [], async () => {
    const n = heldFor(b);
    const r = await send(keys.borrower, s.desk.loan, "repay", { id: fromHex(s.loans[b]) });
    s.form.send = "";
    return { hash: r.hash, ev: "repay", evArgs: [at(b), fmt(n)] };
  });

const cancel = (b) =>
  act(`cancel ${b}`, [], async () => {
    const r = await send(keys[b], s.desk.loan, "cancel", { id: fromHex(s.loans[b]) });
    return { hash: r.hash, ev: "cancel", evArgs: [at(b)] };
  });

/** On a slow day the last ledger can be older than `LAG`. If our clock says the time is up,
 *  give the network a moment to get there too. */
async function collect(b, id) {
  for (let left = 5; ; left--) {
    try {
      return await send(keys[b], s.desk.loan, "claim_default", { id });
    } catch (e) {
      const early = e instanceof Refused && reason(e)[0] === "notDue";
      if (!early || !left || !(overdue(b) || unanswered(b))) throw e;
      await new Promise((done) => setTimeout(done, 2500));
    }
  }
}
const claim = (b) =>
  act(`claim ${b}`, [], async () => {
    const before = heldFor(b);
    const id = fromHex(s.loans[b]);
    const r = await collect(b, id);
    s.form.send = "";
    const open = await read(s.desk.loan, "get_loan", { id });
    return open
      ? { hash: r.hash, ev: "partial", evArgs: [at(b), fmt(r.result)] }
      : { hash: r.hash, ev: "claim", evArgs: [at(b), fmt(r.result), fmt(before - r.result)] };
  });

const callMargin = (b) =>
  act(`call ${b}`, [], async () => {
    const r = await send(keys[b], s.desk.loan, "margin_call", { id: fromHex(s.loans[b]) });
    s.tab = "borrower";
    return { hash: r.hash, ev: "call", evArgs: [at(b)] };
  });

const addShares = (b, n) =>
  act(`add ${b}`, [], async () => {
    const r = await send(keys.borrower, s.desk.loan, "add_collateral", { id: fromHex(s.loans[b]), amount: n });
    s.form.send = "";
    return { hash: r.hash, ev: "add", evArgs: [fmt(n), at(b)] };
  });

const takeBack = (b, n) =>
  act(`back ${b}`, [], async () => {
    const r = await send(keys.borrower, s.desk.loan, "remove_collateral", { id: fromHex(s.loans[b]), amount: n });
    s.form.send = "";
    return { hash: r.hash, ev: "back", evArgs: [fmt(n), at(b)] };
  });

const payPart = (b, n) =>
  act(`pay ${b}`, [], async () => {
    const r = await send(keys.borrower, s.desk.loan, "pay_down", { id: fromHex(s.loans[b]), amount: n });
    return { hash: r.hash, ev: "pay", evArgs: [usd(n), at(b)] };
  });

const endCall = (b) =>
  act(`end ${b}`, [], async () => {
    const r = await send(keys.borrower, s.desk.loan, "end_margin_call", { id: fromHex(s.loans[b]) });
    return { hash: r.hash, ev: "ended", evArgs: [at(b)] };
  });

/** The price feed has 14 decimals, the field 7. */
const setPrice = (n) =>
  act("price", [], async () => {
    const r = await send(keys.issuer, s.desk.oracle, "publish", { asset: { tag: "Stellar", values: [C.TOKEN] }, price: n * UNIT });
    for (const b of BANKS) s.form[b] = { due: s.form[b].due };
    return { hash: r.hash, ev: "price", evArgs: [dollars(Number(n) / 1e7)] };
  });

const sendShares = (n) =>
  act("send", [fmt(n)], async () => {
    const move = (amount) => ({ from: keys.borrower.publicKey(), to: C.OTHER, amount });
    try {
      const r = await send(keys.borrower, C.TOKEN, "transfer", move(n));
      s.form.send = "";
      return { hash: r.hash, ev: "send", evArgs: [fmt(n)] };
    } catch (e) {
      // The lock is the point of the demo, so its refusal goes on the ledger for anyone to check.
      if (e instanceof Refused && e.from === C.REG && e.code === 7 && free() > 0n)
        e.hash = await sendAnyway(keys.borrower, C.TOKEN, "transfer", move(n), move(free())).catch(console.error);
      throw e;
    }
  });

const freeze = (n) =>
  act("freeze", [], async () => {
    const r = await send(keys.borrower, C.PLAY, "set_freeze", { account: keys.borrower.publicKey(), amount: n });
    s.form.send = "";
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

const liensOf = (b) => s.snap?.liens.filter((l) => l.secured_party === keys[b].publicKey()) ?? [];
const heldFor = (b) => liensOf(b).reduce((a, l) => a + l.amount, 0n);
const dollars = (v) => `$${v.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 4 })}`;

// ---- numbers that move from the old value to the new one ----
const still = matchMedia("(prefers-reduced-motion: reduce)");
const shown = new Map();
/** A number that counts to its new value. `key` ties it to what the page showed before. */
function roll(key, value, f = fmt) {
  const node = el("span", { className: "num" }), to = Number(value), from = shown.get(key) ?? to;
  const put = (v) => { shown.set(key, v); node.textContent = f(BigInt(Math.round(v))); };
  if (still.matches || from === to || document.hidden) { put(to); return node; }
  put(from);
  let begun;
  const step = (now) => {
    begun ??= now;
    const k = Math.min(1, (now - begun) / 700);
    if (!node.isConnected && k > 0) return;
    put(k === 1 ? to : from + (to - from) * (1 - (1 - k) ** 4));
    if (k < 1) requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
  return node;
}
const SVG = "http://www.w3.org/2000/svg";
const ICONS = { ok: "M3.5 8.500l3 3 6-7", no: "M4.5 4.500l7 7M11.5 4.500l-7 7", out: "M6 4h6v6M12 4l-8 8", go: "M3.5 8h9M8.5 4l4 4-4 4", pause: "M6 4v8M10 4v8", play: "M5.5 3.800v8.400L12 8z", dot: "M8 8h.01", price: "M2.5 5l4 4 2.5-2.5 4.5 4.500M13.5 7.500V11H10" };
function icon(name) {
  const svg = document.createElementNS(SVG, "svg"), path = document.createElementNS(SVG, "path");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("class", `icon ${name}`);
  path.setAttribute("d", ICONS[name]);
  svg.append(path);
  return svg;
}
const txLink = (hash) => el("a", { className: "tx", href: `${EXPLORER}/tx/${hash}`, target: "_blank", rel: "noopener" }, t().viewTx, icon("out"));

// ---- the certificate ----
/** Fine line engraving like on a paper share certificate. */
function rosette() {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", "-100 -100 200 200");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("class", "rosette");
  // Three woven bands: the same wave drawn many times, each a little further round.
  const bands = [[82, 13, 16, 12], [52, 15, 12, 10], [22, 13, 8, 8]];
  for (const [mid, swing, waves, lines] of bands) for (let k = 0; k < lines; k++) {
    let d = "";
    for (let i = 0; i <= 480; i++) {
      const a = (i * Math.PI) / 240;
      const r = mid + swing * Math.sin(waves * a + (k * 2 * Math.PI) / lines);
      d += `${i ? "L" : "M"}${(r * Math.cos(a)).toFixed(2)} ${(r * Math.sin(a)).toFixed(2)}`;
    }
    const path = document.createElementNS(SVG, "path");
    path.setAttribute("d", `${d}Z`);
    svg.append(path);
  }
  return svg;
}

/** Splits a wallet into 100 squares. A freeze sits on the free shares first, then on the youngest pledge. */
function squares(v) {
  const n = (u) => Math.round(Number(u) / Number(LOT));
  const held = Math.min(100, n(v.shares));
  const out = Array(100).fill("gone").fill("free", 0, held);
  let i = 0;
  for (const [b, amount] of v.pledges) for (let k = n(amount); k > 0 && i < held; k--) out[i++] = b;
  for (let k = Math.min(held, n(v.frozen)), j = held - 1; k > 0; k--, j--) out[j] += " ice";
  return out;
}

function drawCert(node, v, head) {
  const x = t(), id = node.id;
  if (!node.querySelector(".sheet")) {
    node.append(el("header", {}, el("div", {}, el("h2", {}, x.fund), el("span", { className: "who" })), el("span", { className: "price" })),
      el("div", { className: "sums" }, el("p", { className: "total" }), el("p", { className: "cash" })),
      el("div", { className: "sheet", role: "img" }, ...Array.from({ length: 100 }, (_, i) => el("i", { style: `--i:${i}` }))), el("dl"));
  }
  if (!node.querySelector(".rosette")) node.prepend(rosette());
  node.querySelector(".who").textContent = head;
  const tag = node.querySelector(".price");
  tag.hidden = !v.price;
  if (v.price) tag.replaceChildren(dollars(v.price), ` ${x.perShare}`);
  tag.classList.toggle("down", !!v.price && v.price < 0.995);
  node.querySelector(".total").replaceChildren(el("strong", {}, roll(`${id} total`, v.shares)), ` ${x.sharesWord}`);
  node.querySelector(".cash").replaceChildren(...(v.cash == null ? [] : [el("strong", {}, roll(`${id} cash`, v.cash, usd)), ` ${x.cashWord}`]));
  const kinds = squares(v);
  const sheet = node.querySelector(".sheet");
  [...sheet.children].forEach((c, i) => { if (c.className !== kinds[i]) c.className = kinds[i]; });
  const pledged = v.pledges.reduce((a, [, n]) => a + n, 0n);
  const gone = max(FULL - v.shares, 0n);
  const sum = (b) => v.pledges.reduce((a, [k, n]) => (k === b ? a + n : a), 0n);
  const rows = [...BANKS.map((b) => [b, x[b], sum(b)]), ["free", x.free, max(v.shares - v.frozen - pledged, 0n)], ["ice", x.frozen, v.frozen], ["gone", x.sent, gone]]
    .filter(([k, , n]) => n > 0n || k === "free");
  sheet.setAttribute("aria-label", rows.map(([, name, n]) => `${name} ${fmt(n)}`).join(", "));
  node.querySelector("dl").replaceChildren(...rows.map(([k, name, n]) => el("div", {}, el("dt", {}, el("i", { className: k }), name), el("dd", {}, roll(`${id} ${k}`, n)))));
}

function shake(node = $("cert")) {
  const sheet = node.querySelector(".sheet");
  sheet.classList.remove("hold");
  void sheet.offsetWidth;
  sheet.classList.add("hold");
}

function drawWallet() {
  const x = t();
  document.body.classList.toggle("intro", !keys);
  $("app").hidden = !keys;
  if (!keys) return;
  const v = s.snap ?? { shares: 0n, frozen: 0n, pledged: 0n };
  // Oldest first, as the registry lists them: that is the order lenders are paid in.
  const pledges = (s.snap?.liens ?? []).map((l) => [BANKS.find((b) => keys[b].publicKey() === l.secured_party), l.amount]);
  $("cert").classList.toggle("wait", !s.snap);
  drawCert($("cert"), { ...v, pledges, price: sharePrice() }, `${x.you} ${short(keys.borrower.publicKey())}`);
  $("banks").replaceChildren(...(s.snap ? BANKS.map(bankCard) : []));
  $("tokenKnows").textContent = s.snap ? x.tokenKnows(fmt(v.frozen)) : "";
}

const pct = (r) => `${+(r * 100).toFixed(1)}%`;
/** How much of the shares' value a debt uses. The mark is the limit that applies. */
function meter(key, limit) {
  const bar = el("div", { className: "meter", style: `--at:${limit * 100}%`, "aria-hidden": "true" }, el("i"));
  const value = el("b"), node = el("div", { className: "ltv" }, el("span", {}, t().ltvWord, value), bar, el("small", {}, t().limit(pct(limit))));
  const width = (r) => (bar.firstChild.style.width = `${Math.min(100, (r ?? 0) * 100)}%`);
  node.set = (r, slide) => {
    value.textContent = r ? pct(r) : "–";
    node.classList.toggle("bad", r > limit);
    // A redrawn meter starts where the old one stood, so it slides instead of jumping.
    if (slide && !document.hidden) {
      width(shown.get(key));
      requestAnimationFrame(() => requestAnimationFrame(() => width(r)));
    } else width(r);
    shown.set(key, r ?? 0);
    return node;
  };
  return node;
}

function bankCard(b) {
  const x = t(), a = activeOf(b), bank = s.snap[b], held = heldFor(b), r = ratio(b);
  const status = a ? (overdue(b) ? "late" : callLeft(b) !== null ? "call" : "on") : loanOf(b) ? "offer" : bank.shares > 0n ? "owner" : "none";
  const body = held
    ? [el("p", { className: "sum" }, el("strong", {}, roll(`${b} held`, held)), ` ${x.sharesWord}`),
      el("p", {}, `${x.owes(usd(a?.debt ?? 0n))}, `, el("span", { className: "count", "data-bank": b }, a ? dueText(b) : "")),
      r ? meter(`${b} ltv`, CALL).set(r, true) : null]
    : [el("p", { className: "sum" }, el("strong", {}, roll(`${b} cash`, bank.cash, usd)), ` ${x.cashWord}`),
      el("p", {}, bank.shares > 0n ? x.holds(fmt(bank.shares)) : loanOf(b) ? x.waitT : x.ready)];
  return el("section", { className: `bank ${b} is-${status}` }, el("h3", {}, el("i", { className: b }, b), x[b], el("span", { className: "status" }, x.status[status])), ...body.filter(Boolean));
}

// ---- the panel ----
const say = (v, args) => {
  const words = args.map((a) => (typeof a === "string" && a[0] === "@" ? t()[a[1]] : a));
  return typeof v === "function" ? v(...words) : v;
};
function entry(e, tag) {
  const x = t(), good = !!e.ev;
  const why = good ? "" : [say(x.why[e.why[0]], [e.why[1]]), e.hash ? x.onRecord : e.refused ? x.notSent : ""].filter(Boolean).join(" ");
  const clockTime = e.at && tag === "li" ? el("time", {}, new Date(e.at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" })) : null;
  return el(tag, { className: good ? "yes" : "no" }, icon(good ? "ok" : "no"),
    el("div", {}, el("strong", {}, say(good ? x.ev[e.ev] : x.no[e.no], e.args)), why ? el("span", {}, why) : null, e.hash ? txLink(e.hash) : null), clockTime);
}

const working = () => [el("i", { className: "spin", "aria-hidden": "true" }), el("span", { className: "stage-word" }, t().busy.check)];
const button = (name, text, onclick, second) => {
  const mine = s.busy === name;
  return el("button", { type: "button", id: `do-${name.replace(" ", "-")}`, className: `btn${second ? " second" : ""}${mine ? " busy" : ""}`, disabled: !!s.busy, onclick }, ...(mine ? working() : [text]));
};
// The button that was pressed says which part of the transaction is running.
progress.at = (stage) => document.querySelectorAll(".stage-word").forEach((n) => (n.textContent = t().busy[stage]));
const plain = (text, onclick) => el("button", { type: "button", className: "plain", disabled: !!s.busy, onclick }, text);
function field(id, label, box, name, changed) {
  const tidy = (e) => {
    const v = units(e.target.value);
    if (v) e.target.value = box[name] = (Number(v) / 1e7).toLocaleString("en-US", { maximumFractionDigits: 7 });
  };
  return el("label", { htmlFor: `f-${id}` }, label, el("input", { id: `f-${id}`, inputMode: "decimal", autocomplete: "off", value: box[name],
    onchange: tidy, oninput: (e) => { box[name] = e.target.value; e.target.setCustomValidity(""); changed?.(); } }));
}
/** Reads an amount field, or points at it if it is not a usable number. */
function amount(id) {
  const i = $(`f-${id}`), v = units(i.value);
  if (v === null) {
    i.setCustomValidity(t().badNumber);
    i.reportValidity();
  }
  return v;
}
const block = (title, ...k) => el("div", { className: "block" }, title ? el("h2", {}, title) : null, ...k);
const p = (text, cls = "") => el("p", { className: cls }, text);
const go = (tab, focus) => { s.tab = tab; s.latest = null; save(); render(); if (focus) $(`tab-${tab}`).focus(); };

/** The one thing worth doing next, and who does it. */
function next() {
  if (s.snap.shares === 0n) return null;
  const open = BANKS.filter(loanOf), late = open.filter((b) => activeOf(b) && overdue(b));
  if (late.length) return ["claim", late[0]];
  const mute = open.find(unanswered), called = open.find((b) => callLeft(b) !== null), weak = open.find((b) => ratio(b) > CALL);
  if (mute) return ["early", mute];
  if (called) return ["answer", "borrower"];
  if (weak) return ["call", weak];
  const thin = open.find((b) => !activeOf(b) && ratioOf(loanOf(b).terms.repay_amount, loanOf(b).terms.collateral_amount) > START);
  if (thin) return ["thin", thin];
  if (open.some((b) => !activeOf(b) && !overdue(b))) return ["accept", "borrower"];
  if (!open.length) return s.log.some((e) => e.ev === "accept") ? ["free", null] : ["offer", "A"];
  if (!s.log.some((e) => e.no === "send")) return ["try", "borrower"];
  if (open.length < 2 && !loanOf("B") && !s.log.some((e) => e.args?.includes("@B")) && free() >= LOT) return ["second", "B"];
  if (!s.log.some((e) => e.ev === "price")) return ["fall", "issuer"];
  return ["settle", "borrower"];
}

/** The story of the demo in six steps, and the one to take now. */
function drawGuide(todo) {
  const x = t(), did = (ev, who) => s.log.some((e) => e.ev === ev && (!who || e.args.includes(who)));
  const done = [did("offer"), did("accept"), s.log.some((e) => e.no === "send"), did("accept", "@B"), did("price"), did("repay") || did("claim")];
  const pendingB = loanOf("B") && !activeOf("B");
  const now = { offer: 0, accept: pendingB ? 3 : 1, thin: pendingB ? 3 : 1, try: 2, second: 3, fall: 4, call: 4, answer: 4, early: 5, settle: 5, claim: 5 }[todo?.[0]] ?? -1;
  const box = $("guide");
  if (!box.firstChild) box.append(el("ol", {}, ...x.guide.map((name) => el("li", {}, el("i"), el("span", {}, name)))), el("div", { className: "tip", "aria-live": "polite" }));
  [...box.querySelectorAll("li")].forEach((n, i) => {
    n.className = i === now ? "now" : done[i] ? "done" : "";
    if (i === now) n.setAttribute("aria-current", "step"); else n.removeAttribute("aria-current");
    n.firstChild.replaceChildren(...(done[i] && i !== now ? [icon("ok")] : [String(i + 1)]));
  });
  const words = todo ? x.next[todo[0]] : "", tip = box.querySelector(".tip"), who = todo?.[1];
  const key = `${words}${s.tab}`;
  if (tip.dataset.key === key) return void tip.querySelectorAll("button").forEach((b) => (b.disabled = !!s.busy));
  tip.dataset.key = key;
  tip.replaceChildren(p(words), ...(who && who !== s.tab ? [el("button", { type: "button", className: "btn small gold", id: "do-next", disabled: !!s.busy, onclick: () => go(who, true) }, x.next.go(x.roles[who]), icon("go"))] : []));
}

function callBlock(b) {
  const x = t(), title = x.callT(x[b]);
  const count = el("p", { className: "alert" }, el("span", { className: "count", "data-bank": b }, dueText(b)));
  if (!ratio(b)) return block(title, count);
  if (ratio(b) <= START) return block(title, p(x.recovered), button(`end ${b}`, x.endCall, () => endCall(b)));
  const need = answer(b);
  return block(title, count,
    need.shares ? button(`add ${b}`, x.add(fmt(need.shares)), () => addShares(b, need.shares)) : null,
    button(`pay ${b}`, x.pay(usd(need.cash)), () => payPart(b, need.cash), !!need.shares));
}

function borrowerPanel() {
  const x = t(), out = [];
  for (const b of BANKS) {
    const loan = loanOf(b);
    if (!loan) continue;
    if (callLeft(b) !== null) out.push(callBlock(b));
    else if (!activeOf(b) && !overdue(b))
      out.push(block(x.offerT(x[b]), el("p", { className: "big" }, usd(loan.terms.principal), " ", el("span", {}, x.repayWord(usd(loan.terms.repay_amount)))), button(`accept ${b}`, x.accept(fmt(loan.terms.collateral_amount)), () => accept(b))));
  }
  if (!BANKS.some(loanOf)) out.push(block(null, p(x.noOffer, "soft")));
  if (s.snap.shares > 0n) {
    // With a pledge in place, suggest one lot more than is free: that is the point of the demo.
    if (!s.form.send) s.form.send = fmt(s.snap.pledged > 0n ? min(free() + LOT, s.snap.shares) : 5n * LOT);
    out.push(block(x.sendT, el("div", { className: "row" }, field("send", x.sendN, s.form, "send"),
      button("send", x.sendB, () => { const n = amount("send"); if (n) sendShares(n); }, BANKS.some((b) => loanOf(b) && !activeOf(b)))), p(x.sendFree(fmt(free())), "fine")));
  }
  const loans = BANKS.filter(activeOf);
  if (loans.length) out.push(block(null, ...loans.flatMap((b) => [button(`repay ${b}`, x.repay(usd(activeOf(b).debt), x[b]), () => repay(b), true),
    spare(b) ? button(`back ${b}`, x.back(fmt(spare(b)), x[b]), () => takeBack(b, spare(b)), true) : null])));
  return out;
}

function bankPanel(b) {
  const x = t(), loan = loanOf(b), f = s.form[b];
  if (!loan) {
    const room = free();
    if (room < UNIT) return [block(x.lendT, p(x.noFree, "soft"))];
    if (!f.pledge) {
      const round = (v) => v - (v % (v > 1000n * UNIT ? 1000n * UNIT : UNIT));
      const want = round(min((b === "A" ? 60n : 25n) * LOT, room));
      f.pledge = fmt(want);
      const cash = b === "A" && want === 60n * LOT ? 500_000n * UNIT : BigInt(Math.floor((Number(want) * 0.8 * Math.min(1, sharePrice() ?? 1)) / 1e7)) * UNIT;
      const safe = ltv(cash, want) <= START ? cash : (cash * 8n) / 10n;
      f.cash = fmt(max(round(safe), UNIT));
    }
    const bar = meter(`offer ${b}`, START);
    const go_ = button(`offer ${b}`, "", () => { const c = amount(`cash-${b}`), a = c && amount(`pledge-${b}`); if (a && c) offer(b, a, c); });
    const update = () => {
      const c = units(f.cash);
      if (s.busy !== `offer ${b}`) go_.textContent = x.lendB(c ? usd(c) : "$–");
      bar.set(ltv(c, units(f.pledge)));
    };
    update();
    const due = el("select", { id: `f-due-${b}`, onchange: (e) => (f.due = e.target.value) }, new Option(x.day, "86400"), new Option(x.min, "120"));
    due.value = f.due;
    return [block(x.lendT, el("div", { className: "fields" }, field(`cash-${b}`, `${x.lend} ($)`, f, "cash", update), field(`pledge-${b}`, x.against, f, "pledge", update), el("label", { htmlFor: `f-due-${b}` }, x.due, due)), bar, go_)];
  }
  if (!activeOf(b)) return [block(overdue(b) ? null : x.waitT, overdue(b) ? p(x.expired, "soft") : null, button(`cancel ${b}`, x.cancel, () => cancel(b), true))];
  const need = sharesFor(activeOf(b).debt), held = heldFor(b);
  const got = need && min(need, held);
  // A freeze by the issuer, then older pledges, come before this one.
  const older = s.snap.liens.slice(0, s.snap.liens.findIndex((l) => l.secured_party === keys[b].publicKey())).reduce((a, l) => a + l.amount, 0n);
  const within = max(s.snap.shares - s.snap.frozen - older, 0n);
  const ready = overdue(b) || unanswered(b), weak = callLeft(b) === null && !overdue(b) && ratio(b) > CALL;
  return [weak ? block(x.weakT, p(x.weakP(pct(ratio(b)), pct(CALL)), "soft"), button(`call ${b}`, x.call, () => callMargin(b))) : null,
    block(overdue(b) ? x.overdueT : callLeft(b) !== null ? x.calledT : x.claimT, el("p", { className: "big" }, usd(activeOf(b).debt), " ", el("span", { className: "count", "data-bank": b }, dueText(b))),
    button(`claim ${b}`, x.claim, () => claim(b), !ready), got ? p(got > within ? x.claimIce(fmt(within)) : x.claimP(fmt(got), fmt(held - got)), "fine") : null)];
}

function issuerPanel() {
  const x = t();
  return [block(x.priceT, el("div", { className: "row" }, field("price", x.priceN, s.form, "price"),
    button("price", x.priceB, () => { const n = amount("price"); if (n) setPrice(n); })), p(x.priceP, "fine")),
  block(x.freezeT, el("div", { className: "row" }, field("freeze", x.freezeN, s.form, "freeze"),
    button("freeze", x.freezeB, () => { const n = amount("freeze"); if (n) freeze(n); }, true)), p(x.freezeP, "fine"),
    s.snap.frozen > 0n ? plain(x.unfreeze, () => freeze(0n)) : null)];
}

const ORDER = ["borrower", "A", "B", "issuer"];
let lastView = "";
function drawPanel() {
  const x = t(), panel = $("panel");
  document.querySelectorAll("[data-start]").forEach((n) => (n.disabled = !!s.busy));
  const failed = !keys && s.latest?.no;
  $("startNote").textContent = failed ? `${say(x.no.start, [])}. ${say(x.why[s.latest.why[0]], [s.latest.why[1]])}` : x.startNote;
  $("startNote").classList.toggle("failed", !!failed);
  if (!keys) return;
  $("over").disabled = !!s.busy && s.busy !== "load";
  $("guide").hidden = !s.snap;
  if (!s.snap) {
    panel.replaceChildren(block(null, el("button", { type: "button", className: "btn", disabled: !!s.busy, onclick: load }, ...(s.busy ? [el("i", { className: "spin" }), x.loading] : [x.retry]))));
    return;
  }
  const todo = next();
  drawGuide(todo);
  const focused = document.activeElement?.id;
  if (!panel.querySelector(".tabs"))
    panel.replaceChildren(el("div", { className: "tabs", role: "tablist", "aria-label": "Act as" }, el("i", { className: "thumb" }), ...ORDER.map((r, i) =>
      el("button", { type: "button", id: `tab-${r}`, role: "tab", "aria-controls": "role", onclick: () => go(r),
        onkeydown: (e) => { const d = { ArrowRight: 1, ArrowLeft: 3 }[e.key]; if (d) go(ORDER[(i + d) % 4], true); } }, x.roles[r]))),
    el("div", { id: "role", role: "tabpanel" }));
  panel.querySelector(".tabs").style.setProperty("--n", ORDER.indexOf(s.tab));
  for (const r of ORDER) {
    const tab = $(`tab-${r}`);
    tab.className = todo?.[1] === r && s.tab !== r ? "todo" : "";
    tab.setAttribute("aria-selected", String(s.tab === r));
    tab.tabIndex = s.tab === r ? 0 : -1;
  }
  const role = $("role"), view = `${s.tab} ${s.latest?.at ?? ""}`;
  const body = s.tab === "borrower" ? borrowerPanel() : s.tab === "issuer" ? issuerPanel() : bankPanel(s.tab);
  role.setAttribute("aria-labelledby", `tab-${s.tab}`);
  role.replaceChildren(...[s.latest ? el("div", { className: "latest", tabIndex: -1 }, entry(s.latest, "div")) : null, ...body].filter(Boolean));
  // Only a new view slides in. A redraw of the same one stays still.
  role.classList.toggle("in", view !== lastView);
  lastView = view;
  if (focused && focused !== document.activeElement?.id) $(focused)?.focus({ preventScroll: true });
  $("log").replaceChildren(...(s.log.length ? s.log.map((e) => entry(e, "li")) : [el("li", { className: "empty" }, x.logEmpty)]));
}

let wasDue = "";
function tick() {
  if (!s.snap) return;
  document.querySelectorAll(".count").forEach((n) => { if (loanOf(n.dataset.bank)) n.textContent = dueText(n.dataset.bank); });
  const due = BANKS.filter((b) => loanOf(b) && (overdue(b) || unanswered(b))).join("");
  // Do not redraw under someone who is typing.
  if (due !== wasDue && !s.busy && document.activeElement?.tagName !== "INPUT") {
    wasDue = due;
    render();
  }
}

// ---- look up any wallet ----
let lookups = 0;
async function look(address, quiet) {
  const mine = ++lookups; // a slow answer must not cover a newer one
  if (!validAddress(address)) return drawLook({ say: "lookBad" });
  if (!quiet) drawLook({ say: "looking" });
  try {
    const [w, on] = await Promise.all([wallet(address), isProtected()]);
    if (mine === lookups) drawLook({ w, on, address });
  } catch (e) {
    console.error(e);
    if (mine === lookups) drawLook({ say: "lookFail" });
  }
}
function drawLook(r) {
  const x = t(), y = x.looks, out = $("lookOut");
  out.classList.toggle("wait", r.say === "looking");
  if (r.say) return out.replaceChildren(p(x[r.say], "soft"));
  const { w, on } = r;
  const name = (a) => BANKS.find((b) => keys?.[b].publicKey() === a);
  const left = max(w.shares - w.frozen - w.pledged, 0n);
  const kind = (l, i) => name(l.secured_party) ?? BANKS[i % 2];
  const part = (cls, n) => el("i", { className: cls, style: `flex-grow:${Number(n) / 1e7}` });
  out.replaceChildren(
    el("p", { className: "who" }, el("a", { className: "tx", href: `${EXPLORER}/account/${r.address}`, target: "_blank", rel: "noopener" }, short(r.address), icon("out"))),
    w.shares === 0n && !w.liens.length ? p(y.empty) : el("div", {},
      el("div", { className: "figures" }, el("div", {}, y.total, el("strong", {}, fmt(w.shares))), el("div", {}, y.free, el("strong", {}, fmt(left)))),
      el("div", { className: "bar", "aria-hidden": "true" }, ...w.liens.map((l, i) => part(kind(l, i), l.amount)), ...(w.frozen ? [part("ice", w.frozen)] : []), ...(left ? [part("free", left)] : [])),
      w.liens.length ? el("ul", { className: "liens" }, ...w.liens.map((l, i) => el("li", {}, el("i", { className: kind(l, i) }), el("span", {}, name(l.secured_party) ? x[name(l.secured_party)] : short(l.secured_party)), el("strong", {}, fmt(l.amount)), el("small", {}, y.until(time(l.enforceable_after)))))) : p(y.none)),
    el("ul", { className: "checks" }, el("li", { className: on ? "ok" : "bad" }, icon(on ? "ok" : "no"), on ? y.on : y.off), el("li", { className: "warn" }, el("b", {}, "!"), y.force)));
}
$("look").addEventListener("submit", (e) => { e.preventDefault(); look($("lookAddr").value.trim()); });

// ---- the front page ----
const SCENES = [["free", []], ["A", [["A", 60]]], ["B", [["A", 60], ["B", 25]]], ["no", [["A", 60], ["B", 25]]], ["back", [["B", 25]]]];
let scene = 2, playing = !still.matches;
function drawScene() {
  const x = t().story, [key, pledges] = SCENES[scene], card = $("heroCert"), box = $("ticket");
  drawCert(card, { shares: FULL, frozen: 0n, pledges: pledges.map(([b, n]) => [b, BigInt(n) * LOT]) }, t().example);
  if (key === "no") shake(card);
  const flip = el("button", { type: "button", className: "flip", "aria-label": playing ? x.pause : x.play, onclick: () => { playing = !playing; drawScene(); } }, icon(playing ? "pause" : "play"));
  box.className = `ticket ${key}`;
  box.replaceChildren(el("div", { className: "msg" }, icon(key === "no" ? "no" : "ok"), el("p", {}, el("strong", {}, x[key][0]), x[key][1])), flip);
}
function drawFront() {
  const x = t();
  $("ways").replaceChildren(...x.ways.map(([a, b, kind]) => el("article", { className: `way ${kind}` },
    el("div", { className: "pic", "aria-hidden": "true" }, ...Array.from({ length: 20 }, () => el("i"))), el("h3", {}, icon(kind === "ok" ? "ok" : "no"), a), p(b))));
  $("limits").replaceChildren(...x.limits.map((v) => el("li", {}, v)));
  $("contracts").replaceChildren(...Object.entries(x.names).map(([k, v]) => el("li", {}, link(`${EXPLORER}/contract/${C[k]}`, v))));
  drawScene();
}
setInterval(() => {
  if (keys || !playing || document.hidden || s.busy) return;
  scene = (scene + 1) % SCENES.length;
  drawScene();
}, 3200);

/** The wait before the demo opens, step by step. */
function opening(at) {
  const box = $("opening"), x = t();
  box.hidden = at < 0;
  document.body.classList.toggle("locked", at >= 0);
  if (at >= 0) $("stages").replaceChildren(...x.stages.map((v, i) => el("li", { className: i < at ? "done" : i === at ? "now" : "" }, i < at ? icon("ok") : el("i", { className: i === at ? "spin" : "" }), v)));
}
/** Fades from one whole page to another where the browser can. */
const swap = (draw) => (document.startViewTransition && !still.matches && !document.hidden ? document.startViewTransition(draw) : draw());

function render() {
  drawWallet();
  drawPanel();
}

document.querySelectorAll("[data-start]").forEach((n) => n.addEventListener("click", start));
$("over").addEventListener("click", startOver);
$("play").addEventListener("click", () => { $("play").hidden = true; $("movie").controls = true; $("movie").play(); });
setInterval(tick, 1000);
drawFront();
$("lookAddr").value = keys ? keys.borrower.publicKey() : C.OTHER;
look($("lookAddr").value).then(warm);
if (keys) load();
else render();
