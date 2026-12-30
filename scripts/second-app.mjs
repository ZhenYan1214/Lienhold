// Two lending apps on one wallet, sharing one record. Runs on testnet with throwaway
// accounts, so it needs no key of ours, and writes deployments/second-app-run.txt.
//
//   node scripts/second-app.mjs PATH_TO/desk.wasm   deploys the desk first
//   node scripts/second-app.mjs                     uses the desk in deployments/testnet.env
import { appendFileSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { createHash } from "node:crypto";

const at = (path) => new URL(`../${path}`, import.meta.url);
const S = createRequire(import.meta.url)("../web/vendor/stellar-sdk.min.js");
globalThis.window = { StellarSdk: S };
new Function("window", readFileSync(at("web/config.js"), "utf8"))(window);
const { C, UNIT, Refused, send, sendAnyway, newKey, fund, useDesk, wallet, steady } = await import("../web/chain.js");
const net = { rpcUrl: "https://soroban-testnet.stellar.org", networkPassphrase: S.Networks.TESTNET };

const lines = [];
const say = (line) => (console.log(line), lines.push(line));
const pass = (label, hash) => say(`PASS  ${label}  tx=${hash}`);
const must = (ok, label) => {
  if (!ok) throw new Error(`FAILED: ${label}`);
  say(`PASS  ${label}`);
};

async function deployDesk(key, wasm) {
  const server = new S.rpc.Server(net.rpcUrl);
  const upload = new S.TransactionBuilder(await steady(() => server.getAccount(key.publicKey())), { fee: "1000000", networkPassphrase: net.networkPassphrase })
    .addOperation(S.Operation.uploadContractWasm({ wasm })).setTimeout(60).build();
  const ready = await server.prepareTransaction(upload);
  ready.sign(key);
  const { hash } = await server.sendTransaction(ready);
  const { status } = await server.pollTransaction(hash, { attempts: 40 });
  if (status !== "SUCCESS") throw new Error(`upload ${status} ${hash}`);
  const { signTransaction } = S.contract.basicNodeSigner(key, net.networkPassphrase);
  const wasmHash = createHash("sha256").update(wasm).digest("hex");
  const tx = await S.contract.Client.deploy({ registry: C.REG, enforcer: C.ENF }, { ...net, wasmHash, publicKey: key.publicKey(), signTransaction });
  return (await tx.signAndSend()).result.options.contractId;
}

const [holder, bankA, bankB, issuer] = [newKey(), newKey(), newKey(), newKey()];
const id = (key) => key.publicKey();
await Promise.all([holder, bankA, bankB, issuer].map(fund));
if (process.argv[2]) {
  C.DESK = await deployDesk(issuer, readFileSync(process.argv[2]));
  const keep = (path, find, line) => writeFileSync(at(path), readFileSync(at(path), "utf8").replace(find, line));
  const env = readFileSync(at("deployments/testnet.env"), "utf8");
  if (/^DESK=/m.test(env)) {
    keep("deployments/testnet.env", /^DESK=.*$/m, `DESK=${C.DESK}`);
    keep("web/config.js", /^  DESK: .*$/m, `  DESK: "${C.DESK}",`);
  } else {
    appendFileSync(at("deployments/testnet.env"), `DESK=${C.DESK}\n`);
    keep("web/config.js", /^};/m, `  DESK: "${C.DESK}",\n};`);
  }
}
const [mine] = await Promise.all([
  send(issuer, C.PLAY, "open_desk", { account: id(issuer) }),
  ...[holder, bankA, bankB].map((k) => send(k, C.PLAY, "join", { account: id(k), borrower: k === holder })),
]);
useDesk(mine.result);
const loanApp = mine.result.loan;
const now = () => Math.floor(Date.now() / 1000);

say("== Two apps, one wallet, one record");
say(`Registry   ${C.REG}`);
say(`Loan app   ${loanApp}`);
say(`Desk app   ${C.DESK}`);
say(`Holder     ${id(holder)}`);
const terms = {
  lender: id(bankA), borrower: id(holder), cash: C.CASH, principal: 500_000n * UNIT, repay_amount: 500_250n * UNIT,
  collateral: C.TOKEN, collateral_amount: 600_000n * UNIT, due: BigInt(now() + 90 * 86_400),
};
const offer = await send(bankA, loanApp, "offer", { terms });
pass("loan app: holder pledges 600,000 shares to bank A and gets the cash", (await send(holder, loanApp, "accept", { id: offer.result })).hash);
const open = (shares, due) => send(holder, C.DESK, "open", { holder: id(holder), fund: C.TOKEN, bank: id(bankB), shares: shares * UNIT, due: BigInt(due) });
const over = await open(400_001n, now() + 40).catch((e) => e);
must(over instanceof Refused && over.from === C.REG && over.code === 3, "desk app: pledging one share more than the loan app left free is refused");
const due = now() + 45;
const pledge = await open(250_000n, due);
pass("desk app: the same holder pledges 250,000 shares to bank B", pledge.hash);
const agents = async () => (await wallet(id(holder))).liens.map((l) => l.agent);
must((await agents()).join() === [loanApp, C.DESK].join(), "the registry lists both pledges, each with its own app");
const move = (n) => ({ from: id(holder), to: id(bankB), amount: n * UNIT });
const refused = await sendAnyway(holder, C.TOKEN, "transfer", move(150_001n), move(150_000n));
must(refused, "150,001 shares are more than both apps left free");
pass("the transfer sent anyway, failed on the ledger", refused);
await new Promise((done) => setTimeout(done, Math.max(0, due + 8 - now()) * 1000));
pass("desk app: bank B was not paid and collects its 250,000 shares", (await send(bankB, C.DESK, "collect", { pledge: pledge.result })).hash);
const after = await wallet(id(holder));
must(after.pledged === 600_000n * UNIT && after.liens.length === 1, "bank A's pledge in the other app did not change");
pass("desk app: a longer pledge of 100,000 shares, left open for the proof page", (await open(100_000n, now() + 60 * 86_400)).hash);
must((await agents()).join() === [loanApp, C.DESK].join(), "both apps hold a pledge on this wallet now");
say("ALL PASSED");
writeFileSync(at("deployments/second-app-run.txt"), lines.join("\n") + "\n");
process.exit(0);
