# Lienhold

**Borrow against tokenized fund shares that never leave your wallet.**

Lienhold is a pledge registry for regulated tokens on Stellar. It plugs into
OpenZeppelin's RWA token (SEP-57) as a compliance module. It records **which lender** a
pledge is for and **how much** is pledged. The pledged part cannot move. The rest can.

Testnet prototype, not audited. The fund, its price and the dollars are test assets.

## See it work

| | |
| --- | --- |
| **In the browser** | Run `python -m http.server 4173 --bind 127.0.0.1 --directory web`, open http://localhost:4173 and press *Try the live demo*. No wallet or sign-up. Lend as Bank A, accept, then try to send one lot more than is free |
| **Proof page** | Same server, http://localhost:4173/proof.html. It checks every claim below against testnet while you watch |
| **On a token we did not write** | [`deployments/wizard-run.txt`](deployments/wizard-run.txt): Lienhold installed on a token made by OpenZeppelin's [RWA Wizard](https://github.com/OpenZeppelin/rwa-wizard), with its code unchanged |
| **Full loan story, with transaction hashes** | [`deployments/testnet-run.txt`](deployments/testnet-run.txt): borrow, refuse, repay, default |
| **Tests** | `cargo test`: 42 tests, 8 of them play 25 random games each |

## The problem

A treasurer holds $1,000,000 of a tokenized Treasury fund and needs $500,000 until
tomorrow. Two banks would lend. Today the choices on chain are poor:

- **Move the shares to the lender or a vault.** The holder of record changes, and a
  regulated issuer must approve every vault.
- **Ask the issuer to freeze them.** The token stores one frozen number per wallet. It
  cannot say if that is a court order or collateral, or for which bank. A second bank
  cannot tell what is already promised.

Traditional markets solved this long ago. At DTC, the main US securities depository,
pledged securities stay in the pledgor's account
[with a note that they are pledged](https://www.federalregister.gov/d/2021-13912) until
the lender releases them or makes a demand. Stellar's token standard has no such note.
Lienhold adds it.

**Why now**

- The Stellar Development Foundation's plan for 2027 is
  [putting assets to work](https://stellar.org/blog/foundation-news/stellar-2026-year-in-review).
  Its first example is a tokenized fund share posted as collateral, and it says someone
  still has to build those applications.
- Real-world assets on Stellar passed $6 billion on 17 December 2026 (same post). In
  October, RedStone counted [about 0.1% of them backing a
  loan](https://www.redstone.finance/research/next-phase-rwa-stellar-2026/), and named
  holder approval, freeze and clawback as what keeps lenders away.
- DTCC plans to connect its tokenization service to Stellar in the first half of 2027
  (same SDF post).

## How it works

```
holder signs a pledge ──► pledge-registry ◄── token asks before every transfer
                               │
        due and unpaid ──► enforcer ──► lender gets what it is owed, the rest unlocks
```

1. **The issuer adds the module** to a token it already runs. One command, no new
   token, and Lienhold gets no role on it:
   `scripts/install.sh TOKEN_CONTRACT ISSUER_KEY`
2. **The holder signs a pledge**: how much, for whom, until when. The same signature
   lets the enforcer settle a default.
3. **The token refuses** any transfer or burn that would touch pledged shares.
4. **Anyone can check a wallet** with `liens_of`, `pledged` and `coverage`, the way a
   bank runs a lien search.

| | Move to a vault | Issuer freeze | Lienhold |
| --- | --- | --- | --- |
| Shares stay in the holder's wallet | No | Yes | Yes |
| Says which lender it is for | Vault's own books | No | Yes |
| Several lenders on one wallet | Vault's own rules | One mixed number | Yes, oldest is paid first |
| Lender can collect without the issuer | Yes | No | Yes |
| Issuer must approve | Every vault | Every freeze | The module, once |

## What is in the repo

| Contract | Job |
| --- | --- |
| `pledge-registry` | The module. Records pledges and rejects transfers and burns that would dip into them |
| `enforcer` | Moves a pledge that is due to where its agent says. No admin |
| `loan` | Example lender app: offer, accept, repay, claim default. Never holds the shares. No admin |
| `demo-token`, `demo-compliance` | Adapted from OpenZeppelin stellar-contracts v0.8.0 |
| `demo-cash`, `demo-oracle`, `demo-identity`, `demo-playground` | Stand-ins for dollars, the fund's price, identity checks and the issuer, so a visitor can play every role. Never use them in production |

Any lending app can use the registry. A pledge names a **secured party** (the bank) and
an **agent** (who may release or enforce: the bank itself, or a contract such as `loan`).

### Rules the tests hold

- The same shares cannot be pledged twice. Older pledges are paid first, also after a
  wallet recovery merges two wallets.
- Shares frozen by the issuer are never used to pay a lender.
- A pledge is refused if the token does not really call the module.
- Revoking the enforcer's allowance does not free pledged shares.
- Users never write the same storage entry, so many can pledge in the same ledger.
- The example loan needs fresh prices from SEP-40 oracles (the dollar side is
  Reflector's live USDC feed) and lends at most 90% of the shares' value.
- On default the lender gets the debt plus 1% in shares. A bad price stops a claim; after
  3 days without a good one, the price from the loan's start is used.
- A lender who cannot receive cash cannot block repayment. The cash waits for it.

## Limits

- **Lenders must trust the issuer.** It can remove the module or move shares by force. A
  seizure of pledged shares emits an `Impaired` event.
- **A holder can revoke the enforcer's allowance.** The shares then stay locked, but the
  lender can collect only if the issuer also gave the enforcer its forced-transfer role.
  The allowance also ends after five to six months and does not follow a wallet recovery.
- **SEP-57 tokens only.** The standard is a draft, and many assets on Stellar today are
  classic assets, which cannot call a module.
- **No margin calls.** If the shares lose value before the due date, the lender bears
  the loss beyond the pledge.
- **The fund's price is set by a demo contract.** A real fund would need its own feed.
- **This is not legal advice.** Whether a pledge here gives a lender legal control
  depends on the fund's terms and the law that applies.
- No issuer or lender has reviewed this yet.

## Run it yourself

```sh
cargo test
./scripts/deploy.sh    # throwaway testnet keys in the Stellar CLI keystore; writes web/config.js
./scripts/setup.sh     # what the issuer does once
./scripts/demo.sh      # borrow, repay and default on testnet
./scripts/sample.sh    # leaves two open pledges for the web page's wallet check
python scripts/proof.py  # refreshes the proof page from the run logs
```

To repeat the wizard proof, generate a project with `@openzeppelin/rwa-wizard-cli`, run
its own build, deploy and `bootstrap-demo-mint.sh` scripts, then
`./scripts/wizard-proof.sh PATH_TO_PROJECT`.

Contract addresses are in [`deployments/testnet.env`](deployments/testnet.env). Steps
marked "refused" were rejected in simulation, so they have no transaction. The web page
has no build step and ships an unmodified `@stellar/stellar-sdk` 17.5.0.

## License

MIT. `demo-token` and `demo-compliance` are adapted from OpenZeppelin's stellar-contracts
(MIT, see `licenses/`). `web/vendor` holds `@stellar/stellar-sdk` (Apache-2.0).
