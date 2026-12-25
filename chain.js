// Everything that talks to Stellar testnet. No DOM in here.
const S = window.StellarSdk;
export const C = window.LIENHOLD;
const RPC = "https://soroban-testnet.stellar.org";
const PASS = S.Networks.TESTNET;
export const UNIT = 10_000_000n;

const specs = {};
async function client(id, key) {
  const opts = { contractId: id, rpcUrl: RPC, networkPassphrase: PASS };
  if (key) {
    const signer = S.contract.basicNodeSigner(key, PASS);
    Object.assign(opts, { publicKey: key.publicKey(), signTransaction: signer.signTransaction });
  }
  // The contract's own interface is read from the chain once, then reused.
  specs[id] ??= S.contract.Client.from({ contractId: id, rpcUrl: RPC, networkPassphrase: PASS }).then((c) => c.spec);
  try {
    return new S.contract.Client(await specs[id], opts);
  } catch (e) {
    delete specs[id];
    throw e;
  }
}

/** A contract said no. `code` is its error number and `from` the contract that raised it. */
export class Refused extends Error {
  constructor(sim) {
    super(sim.error);
    this.code = Number(/Error\(Contract, #(\d+)\)/.exec(sim.error)?.[1] ?? NaN);
    this.from = origin(sim.events ?? [], this.code);
  }
}

/** Events are oldest first, so the first one with the error names where it began. */
function origin(events, code) {
  const get = (o, k) => (typeof o?.[k] === "function" ? o[k]() : o?.[k]);
  for (const d of events) {
    try {
      const event = get(d, "event");
      const body = get(event, "body");
      const [name, error] = get(get(body, "v0") ?? get(body, "value"), "topics").map(S.scValToNative);
      if (name !== "error" || error?.code !== code) continue;
      let id = get(event, "contractId");
      while (id && !(id instanceof Uint8Array)) id = get(id, "value");
      if (id) return S.StrKey.encodeContract(id);
    } catch {
      // An event of another shape says nothing about the error.
    }
  }
}

function check(tx) {
  if (S.rpc.Api.isSimulationError(tx.simulation)) throw new Refused(tx.simulation);
  return tx;
}

export async function read(id, method, args) {
  return check(await (await client(id))[method](args)).result;
}

export async function send(key, id, method, args) {
  const tx = check(await (await client(id, key))[method](args, { timeoutInSeconds: 60 }));
  const sent = await tx.signAndSend();
  return { result: sent.result, hash: sent.sendTransactionResponse.hash };
}

export const newKey = () => S.Keypair.random();
export const loadKey = (secret) => S.Keypair.fromSecret(secret);

export async function fund(key) {
  const r = await fetch(`https://friendbot.stellar.org/?addr=${encodeURIComponent(key.publicKey())}`);
  if (!r.ok) throw new Error("friendbot");
}

/** Reads everything the page shows, in parallel. */
export async function snapshot(borrower, lender, loanId) {
  const [shares, frozen, liens, lenderShares, cash, lenderCash, quote, loan] = await Promise.all([
    read(C.TOKEN, "balance", { account: borrower }),
    read(C.TOKEN, "get_frozen_tokens", { user_address: borrower }),
    read(C.REG, "liens_of", { token: C.TOKEN, owner: borrower }),
    read(C.TOKEN, "balance", { account: lender }),
    read(C.CASH, "balance", { id: borrower }),
    read(C.CASH, "balance", { id: lender }),
    read(C.LOAN, "get_quote", { collateral: C.TOKEN, cash: C.CASH }),
    loanId ? read(C.LOAN, "get_loan", { id: BigInt(loanId) }) : undefined,
  ]);
  const pledged = liens.reduce((a, l) => a + l.amount, 0n);
  return { shares, frozen, liens, pledged, lenderShares, cash, lenderCash, quote, loan };
}
