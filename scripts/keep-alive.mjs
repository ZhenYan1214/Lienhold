// Testnet removes a contract from its live state seven days after the last extension.
// This gives everything the demo and the proof page need 120 more days. Anyone may do
// that, so it needs no key of ours: it makes throwaway accounts.
//
//   node scripts/keep-alive.mjs           extend
//   node scripts/keep-alive.mjs --check   only print how long things live
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const S = createRequire(import.meta.url)("../web/vendor/stellar-sdk.min.js");
const file = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const DAY = 17_280; // ledgers
const EXTEND = 120 * DAY;
const server = new S.rpc.Server("https://soroban-testnet.stellar.org");
const chunks = (list, n) => Array.from({ length: Math.ceil(list.length / n) }, (_, i) => list.slice(i * n, (i + 1) * n));
const lines = file("deployments/live-entries.txt").split("\n").filter((l) => l && !l.startsWith("#"));

async function look() {
  const found = [];
  let now;
  for (const part of chunks(lines, 100)) {
    const r = await server._getLedgerEntries(...part.map((k) => S.xdr.LedgerKey.fromXDR(k, "base64")));
    now = r.latestLedger;
    found.push(...(r.entries ?? []));
  }
  const days = found.map((e) => (e.liveUntilLedgerSeq - now) / DAY);
  console.log(`${found.length} of ${lines.length} entries are live. The first one ends in ${Math.floor(Math.min(...days))} days.`);
  return found.filter((e) => e.liveUntilLedgerSeq - now < EXTEND - DAY).map((e) => e.key);
}

const due = await look();
if (!process.argv.includes("--check") && due.length) {
  const jobs = chunks(due, 4); // the rent for more would pass the highest fee one transaction can carry
  await Promise.all([1, 2, 3, 4].map(async () => {
    const key = S.Keypair.random();
    await server.requestAirdrop(key.publicKey());
    for (let part; (part = jobs.pop()); ) {
      const tx = new S.TransactionBuilder(await server.getAccount(key.publicKey()), { fee: "1000000", networkPassphrase: S.Networks.TESTNET })
        .setSorobanData(new S.SorobanDataBuilder().setReadOnly(part.map((k) => S.xdr.LedgerKey.fromXDR(k, "base64"))).build())
        .addOperation(S.Operation.extendFootprintTtl({ extendTo: EXTEND }))
        .setTimeout(60)
        .build();
      const ready = await server.prepareTransaction(tx);
      ready.sign(key);
      const { hash, status } = await server.sendTransaction(ready);
      const end = status === "PENDING" ? (await server.pollTransaction(hash, { attempts: 40 })).status : status;
      console.log(end, hash);
      if (end !== "SUCCESS") process.exitCode = 1;
    }
  }));
  await look();
}
