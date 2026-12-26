// Everything that talks to Stellar testnet. No DOM in here.
const S = window.StellarSdk;
export const C = window.LIENHOLD;
const RPC = "https://soroban-testnet.stellar.org";
const PASS = S.Networks.TESTNET;
export const UNIT = 10_000_000n;

/** The page listens here to show which part of a transaction is running. */
export const progress = { at: () => {} };

const server = new S.rpc.Server(RPC);
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

/**
 * Public testnet servers drop a request now and then, and turn some away when they are busy.
 * Keeps trying for about 20 seconds. Only for work that is safe to repeat.
 */
export async function steady(work) {
  for (let i = 0; ; i++) {
    try {
      return await work();
    } catch (e) {
      if (e instanceof Refused || i === 8) throw e;
      await sleep(Math.min(500 * 2 ** i, 3000));
    }
  }
}

const specs = {};
/** A visitor's own loan contract and price feed run the same code as the published ones. */
export function useDesk(desk) {
  specs[desk.loan] = specFor(C.LOAN);
  specs[desk.oracle] = specFor(C.NAV);
}
/** The contract's own interface is read from the chain once, then reused. */
function specFor(id) {
  const found = (specs[id] ??= steady(() => S.contract.Client.from({ contractId: id, rpcUrl: RPC, networkPassphrase: PASS })).then((c) => c.spec));
  found.catch(() => delete specs[id]);
  return found;
}
/** Fetches the interfaces the demo needs while the visitor still reads, so it opens sooner. */
export const warm = () => [C.PLAY, C.LOAN, C.NAV, C.CASH].forEach(specFor);
async function client(id, key) {
  const opts = { contractId: id, rpcUrl: RPC, networkPassphrase: PASS };
  if (key) {
    const signer = S.contract.basicNodeSigner(key, PASS);
    Object.assign(opts, { publicKey: key.publicKey(), signTransaction: signer.signTransaction });
  }
  return new S.contract.Client(await specFor(id), opts);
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

export const read = (id, method, args) =>
  steady(async () => check(await (await client(id))[method](args)).result);

/**
 * Submits one signed transaction and waits until its fate is certain. Sending the same
 * signed transaction again is harmless: the network runs it once at most.
 */
async function settle(signed) {
  const hash = toHex(signed.hash());
  const expires = Number(signed.timeBounds.maxTime);
  let sent = false, unsure = false;
  for (;;) {
    try {
      if (!sent) {
        const { status } = await server.sendTransaction(signed);
        // After a lost answer, an error can mean that the first try already went through.
        if (status === "ERROR" && !unsure) return { hash, status: "FAILED" };
        sent = status !== "TRY_AGAIN_LATER";
      }
      const r = await server.getTransaction(hash);
      if (r.status !== "NOT_FOUND") return { hash, status: r.status, value: r.returnValue, ledger: r.ledger };
      if (Number(r.latestLedgerCloseTime) > expires) return { hash, status: "FAILED" };
    } catch (e) {
      unsure = true;
      if (Date.now() / 1000 > expires + 30) throw e;
    }
    await sleep(800);
  }
}

export async function send(key, id, method, args) {
  // A transaction is built on the state of a moment ago. If someone else changed that
  // state first (a new price, say), the network rejects it whole, so it is safe to rebuild.
  for (let left = 1; ; left--) {
    progress.at("check");
    const tx = await steady(async () => check(await (await client(id, key))[method](args, { timeoutInSeconds: 60 })));
    progress.at("sign");
    await tx.sign();
    progress.at("confirm");
    const { hash, status, value } = await settle(tx.signed);
    if (status === "SUCCESS") return { hash, result: value && tx.options.parseResultXdr(value) };
    if (!left) throw new Error(`transaction ${hash}`);
  }
}

/**
 * Puts a refusal on the ledger. Wallets stop at the simulation, which leaves no trace.
 * `allowed` is the same call with arguments that pass: it tells the network which
 * entries the call touches. Then the real arguments go in, and the network says no itself.
 */
export async function sendAnyway(key, id, method, args, allowed) {
  const { InvokeContractArgs, SorobanAuthorizationEntry, SorobanAuthorizedFunction, SorobanAuthorizedInvocation, SorobanCredentials } = S.xdr;
  const tx = await steady(async () => check(await (await client(id, key))[method](allowed, { timeoutInSeconds: 60 })));
  const scArgs = (await specFor(id)).funcArgsToScVals(method, args);
  const call = new InvokeContractArgs({ contractAddress: S.Address.fromString(id).toScAddress(), functionName: method, args: scArgs });
  const rootInvocation = new SorobanAuthorizedInvocation({
    function: SorobanAuthorizedFunction.sorobanAuthorizedFunctionTypeContractFn(call), subInvocations: [],
  });
  const auth = [new SorobanAuthorizationEntry({ credentials: SorobanCredentials.sorobanCredentialsSourceAccount(), rootInvocation })];
  const signed = S.TransactionBuilder.cloneFrom(tx.built, { sorobanData: tx.simulationData.transactionData })
    .clearOperations()
    .addOperation(S.Operation.invokeContractFunction({ contract: id, function: method, args: scArgs, auth }))
    .build();
  signed.sign(key);
  progress.at("confirm");
  const { hash, status, ledger } = await settle(signed);
  // Only a transaction that made it into a ledger and failed there proves anything.
  return ledger && status === "FAILED" ? hash : null;
}

export const toHex = (bytes) => Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
export const fromHex = (hex) => Uint8Array.from(hex.match(/../g), (h) => parseInt(h, 16));

export const newKey = () => S.Keypair.random();
export const loadKey = (secret) => S.Keypair.fromSecret(secret);

export const fund = (key) =>
  steady(async () => {
    const r = await fetch(`https://friendbot.stellar.org/?addr=${encodeURIComponent(key.publicKey())}`);
    // It also says no when an earlier try worked but its answer was lost.
    if (!r.ok) await server.getAccount(key.publicKey());
  });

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

const MAINNET = "https://mainnet.sorobanrpc.com";
/** The hash of the code a contract runs. The only thing this site ever asks mainnet. */
export const codeOf = (id, mainnet = false) => steady(async () => {
  const from = mainnet ? new S.rpc.Server(MAINNET) : server;
  const { entries } = await from.getLedgerEntries(new S.Contract(id).getFootprint());
  return JSON.stringify(entries[0].val).match(/"wasm":"([0-9a-f]{64})"/)[1];
});

export const isProtected = () => read(C.REG, "is_protected", { token: C.TOKEN });
export const validAddress = (a) => S.StrKey.isValidEd25519PublicKey(a) || S.StrKey.isValidContract(a);

/** Reads everything the demo shows, in parallel. */
export async function snapshot(borrower, banks, loans, loanApp) {
  const bank = async (b) => {
    const [shares, cash, loan] = await Promise.all([
      read(C.TOKEN, "balance", { account: banks[b] }),
      read(C.CASH, "balance", { account: banks[b] }),
      loans[b] ? read(loanApp, "get_loan", { id: fromHex(loans[b]) }) : undefined,
    ]);
    return { shares, cash, loan };
  };
  const [w, cash, quote, A, B] = await Promise.all([
    wallet(borrower),
    read(C.CASH, "balance", { account: borrower }),
    read(loanApp, "get_quote", { collateral: C.TOKEN, cash: C.CASH }),
    bank("A"),
    bank("B"),
  ]);
  return { ...w, cash, quote, A, B };
}
