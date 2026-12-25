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
  // A transaction is built on the state of a moment ago. If someone else changed that
  // state first (a new price, say), the network rejects it whole, so it is safe to retry.
  for (let left = 1; ; left--) {
    const tx = check(await (await client(id, key))[method](args, { timeoutInSeconds: 60 }));
    const sent = await tx.signAndSend();
    if (sent.getTransactionResponse?.status === "SUCCESS")
      return { result: sent.result, hash: sent.sendTransactionResponse.hash };
    if (sent.getTransactionResponse?.status !== "FAILED" || !left) throw new Error(`transaction ${sent.sendTransactionResponse?.hash}`);
  }
}

export const toHex = (bytes) => Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
export const fromHex = (hex) => Uint8Array.from(hex.match(/../g), (h) => parseInt(h, 16));

export const newKey = () => S.Keypair.random();
export const loadKey = (secret) => S.Keypair.fromSecret(secret);

export async function fund(key) {
  const r = await fetch(`https://friendbot.stellar.org/?addr=${encodeURIComponent(key.publicKey())}`);
  if (!r.ok) throw new Error("friendbot");
}

/** Every pledge on a wallet, as anyone can read it from the chain. */
export async function wallet(owner) {
  const [shares, frozen, liens] = await Promise.all([
    read(C.TOKEN, "balance", { account: owner }),
    read(C.TOKEN, "get_frozen_tokens", { user_address: owner }),
    read(C.REG, "liens_of", { token: C.TOKEN, owner }),
  ]);
  const pledged = liens.reduce((a, l) => a + l.amount, 0n);
  return { shares, frozen, liens, pledged };
}

export const isProtected = () => read(C.REG, "is_protected", { token: C.TOKEN });
export const validAddress = (a) => S.StrKey.isValidEd25519PublicKey(a) || S.StrKey.isValidContract(a);

/** Reads everything the demo shows, in parallel. */
export async function snapshot(borrower, banks, loans) {
  const bank = async (b) => {
    const [shares, cash, loan] = await Promise.all([
      read(C.TOKEN, "balance", { account: banks[b] }),
      read(C.CASH, "balance", { account: banks[b] }),
      loans[b] ? read(C.LOAN, "get_loan", { id: fromHex(loans[b]) }) : undefined,
    ]);
    return { shares, cash, loan };
  };
  const [w, cash, quote, A, B] = await Promise.all([
    wallet(borrower),
    read(C.CASH, "balance", { account: borrower }),
    read(C.LOAN, "get_quote", { collateral: C.TOKEN, cash: C.CASH }),
    bank("A"),
    bank("B"),
  ]);
  return { ...w, cash, quote, A, B };
}
