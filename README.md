# Lienhold

**Borrow against tokenized fund shares that never leave your wallet.**

Lienhold is a pledge registry for regulated tokens on Stellar. It plugs into
OpenZeppelin's RWA token (SEP-57) as a compliance module. It records **which lender** a
pledge is for and **how much** is pledged. The pledged part cannot move. The rest can.

**[Try the live demo](https://zhenyan1214.github.io/Lienhold/)** (no wallet, about two minutes) ·
**[Watch it](https://youtu.be/XL4pqCsicW8)** (2 minutes, narrated, [credits](docs/video-credits.md)) ·
**[See the proof](https://zhenyan1214.github.io/Lienhold/proof.html)** (read from testnet as you open it)

![One wallet, 1,000,000 shares: 600,000 pledged to Bank A, 250,000 to Bank B, 150,000 free. The fund price fell to $0.91, so Bank A can make a margin call](docs/demo.jpg)

Testnet prototype, not audited. The fund, its price and the dollars are test assets.
Built from scratch for Stellar Hacks: Full Orbit (first commit 25 December 2026).

## How to run

```sh
python3 -m http.server 4173 --directory web     # then open http://localhost:4173
```

That is the whole demo. No wallet, no keys, no environment variables, no build step. It is
the same page as the [live one](https://zhenyan1214.github.io/Lienhold/) and it uses the
contracts on testnet. (On Windows the command is `python`.)

```sh
cargo test                  # every rule, about 2 minutes the first time
python3 scripts/verify.py   # is the code on testnet this code? needs only Python
```

## Check it yourself

1. **[Open the demo](https://zhenyan1214.github.io/Lienhold/)** and press *Try the live
   demo*. Offer a loan as Bank A, accept it, then send one lot more than is free: the
   refusal is a real failed transaction you can open. As the issuer, lower the fund
   price to $0.91 and see the margin call.
2. **[Open the proof page](https://zhenyan1214.github.io/Lienhold/proof.html).** It asks
   testnet about each claim, and tries a forbidden transfer on a real wallet.
3. **Read the logs.** [`wizard-run.txt`](deployments/wizard-run.txt) installs Lienhold on
   a token made by OpenZeppelin's [RWA Wizard](https://github.com/OpenZeppelin/rwa-wizard),
   with its code unchanged. [`testnet-run.txt`](deployments/testnet-run.txt) is the full
   loan story. [`mainnet-code-run.txt`](deployments/mainnet-code-run.txt) runs a pledge on
   the exact code of a token that is live on mainnet. [`second-app-run.txt`](deployments/second-app-run.txt)
   has two lending apps share one wallet. All list transaction hashes.
4. **Check the code and the logs:** `python3 scripts/verify.py`. No keys, nothing to
   install. It compares the code each testnet contract runs with this repository's build,
   and looks up every transaction in the logs. CI rebuilds that code on every push and
   fails if one byte differs. GitHub also [signed](https://github.com/ZhenYan1214/Lienhold/attestations)
   each contract file (SEP-55), so Stellar Lab shows where it was built, under *Build info*:
   see the links in [deployments/README.md](deployments/README.md).
5. **Run the tests:** `cargo test` (68 tests; 8 of them play 25 random games each). They
   also pass, with no change to our code, on OpenZeppelin's next version (v0.9.0-rc.1).

## The problem

It is Friday evening. A treasurer holds $1,000,000 of a tokenized Treasury fund and must
pay $500,000 before Monday, but the fund redeems on business days. Two banks would lend.
Today the choices on chain are poor:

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
  ["putting these assets to work"](https://stellar.org/blog/foundation-news/stellar-2026-year-in-review).
  Its first example is a tokenized fund share posted as collateral, and it says someone
  still has to build those applications.
- The need shows up after hours. Spiko said more than 40% of its instant redemptions happen
  in the evening, at night or on weekends, and State Street Investment Management said
  pledging fund shares means managers need not sell into a stressed market
  ([Meridian 2026 briefing](https://stellar.org/blog/foundation-news/meridian-2026-institutional-briefing)).
- Borrowing against securities on Stellar has started. Ascend Markets said it closed a repo
  on mainnet in October and seven more since (same briefing). In a repo the shares change
  owner. A pledge leaves them where they are.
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
4. **If the shares lose value**, the lender can make a margin call. The borrower adds
   shares or pays part of the debt. Only if the agreed time runs out can the lender
   collect before the due date.
5. **If the loan is not paid**, there is no auction to wait for. The lender is already an
   approved holder, so it takes the shares it is owed and redeems them with the fund.
6. **Anyone can check a wallet** with `liens_of`, `pledged` and `coverage`, the way a
   bank runs a lien search.

| | Move to a vault | Move to a special account | Issuer freeze | Lienhold |
| --- | --- | --- | --- | --- |
| Shares stay in the wallet the holder already uses | No | No | Yes | Yes |
| Anyone can see which lender it is for | Vault's own books | Account's own rules | No | Yes |
| Several lenders on one wallet | Vault's own rules | Usually one | One mixed number | Yes, oldest is paid first |
| Lender can collect without the issuer | Yes | Yes | No | Yes, unless the holder [revokes](#limits). The shares then stay locked |
| Payouts to holders reach the owner | Only if the vault passes them on | Yes | Yes | Yes |
| Issuer must approve | Every vault | Every account | Every freeze | The module, once. The lender must be an approved holder |

### What is new here

OpenZeppelin's library has compliance modules for limits, countries and lock-up periods,
but none that records a pledge. Other projects on Stellar lend against fund shares by
moving them into a contract, or by freezing them without a record of the lender. Lienhold
is the missing record. It is not another lending market: any lending app can use it, and two
already share it [on testnet](deployments/second-app-run.txt). One could not pledge what the
other had left locked, and a claim in one did not touch the other.

### Who can use it today

I read every contract on Stellar mainnet on 26 December 2026.
[What I found, and how to count again](docs/mainnet.md).

- **Four SEP-57 tokens are live. Lienhold works with the code of three.** It is early: only
  one has any supply, and none uses Lienhold yet.
- **Someone is already trying pledges there, by moving the tokens.** Fifteen contracts wrap
  BENJI, WTGX, USDM1 and others to pledge them. Seven are in use, with small amounts, and
  they hold every pledged token themselves.
- **The largest funds would need an upgrade first.** Spiko's nine funds, about half of the
  value in October, run on contracts their issuer can upgrade.

### Who uses it

| Who | Gets | Does |
| --- | --- | --- |
| Fund issuer | A share its investors can borrow against, with every issuer control still in place | Adds one module |
| Holder | Cash without selling or moving shares | Signs one pledge |
| Lender | A public claim nobody can pledge twice, and a way to collect | Checks the wallet, then lends |
| Lending app | The lock and the default path ready-made | Calls `pledge`, `release`, `give_notice` and `enforce` |

## What is in the repo

| Contract | Job |
| --- | --- |
| `pledge-registry` | The module. Records pledges and rejects transfers and burns that would dip into them |
| `enforcer` | Moves a pledge that is due to where its agent says. No admin |
| `loan` | Example lender app: offer, accept, margin call, return of extra shares, repay, claim default. Never holds the shares. No admin |
| `desk` | A second, much smaller app on the same registry, for a bank that pays by wire |
| `demo-token`, `demo-compliance` | Adapted from OpenZeppelin stellar-contracts v0.8.0 |
| `demo-cash`, `demo-oracle`, `demo-identity`, `demo-playground` | Stand-ins for dollars, the fund's price, identity checks and the issuer, so a visitor can play every role. Never use them in production |

**[Build on it](contracts/interfaces/README.md):** a working lender desk in about 35 lines.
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
  Reflector's live USDC feed) and lends at most 85% of the shares' value.
- Above 90% the lender may make a margin call. It ends once the loan is back at 85%,
  through more shares, a part payment or a better price.
- If the price recovers, the borrower can take back what the loan no longer needs. What
  stays must cover the debt at 85%, and frozen shares do not count.
- No one can collect early without the notice the holder signed with the pledge. The
  registry enforces this itself, so a lending app cannot skip it.
- Shares added later rank after pledges other lenders already have.
- On default the lender gets the debt plus 1% in shares. A bad price stops a claim; after
  3 days without a good one, the price from the loan's start is used.
- A lender who cannot receive cash cannot block repayment. The cash waits for it.
- A bank the issuer has not approved cannot offer a loan. It could never receive the
  shares, and would learn that only after a default.
- If the borrower loses the wallet and the issuer moves the shares to a new one, the
  pledges and the loan follow. The new wallet can repay.
- A loan runs at most 120 days, so it always ends before the allowance that settles it.

## Limits

- **Lenders must trust the issuer.** It can remove the module or move shares by force. A
  seizure of pledged shares emits an `Impaired` event.
- **A holder can revoke the enforcer's allowance.** The shares then stay locked, but the
  lender can collect only if the issuer also gave the enforcer its forced-transfer role.
  The allowance also ends after five to six months and does not follow a wallet recovery;
  the holder can sign it again with `renew`.
- **Other rules of the token still apply.** If the issuer later removes the lender's
  approval, or another module refuses the transfer, the lender cannot collect until that
  is solved.
- **Pledges are public.** Lenders need to see who is ahead of them, but so can everyone else:
  the holder, the lender and the amount are open on the ledger.
- **SEP-57 tokens only.** The standard is a draft, and [four such tokens](docs/mainnet.md)
  are on mainnet so far. Classic assets, about a third of the value in October, cannot call
  a module.
- **A margin call takes time.** If the price crashes during the notice, or the borrower
  does not answer and the shares are worth less than the debt, the lender bears the
  difference. The demo gives two minutes; a real loan would give hours or days.
- **The fund's price is set by a demo contract.** A real fund would need its own feed.
- **This is not legal advice.** Whether a pledge here gives a lender legal control
  depends on the fund's terms and the law that applies.
- No issuer or lender has reviewed this yet.

## Next

- Agree with OpenZeppelin whether the module fits their library. I [proposed it on
  30 December](https://github.com/OpenZeppelin/stellar-contracts/issues/1084); that is a question, not an endorsement.
- Ask one issuer and one lender to review the rules before anything else is built.
- An audit.

## Deploy your own copy

You need Rust and the Stellar CLI. The scripts make throwaway testnet keys.

```sh
./scripts/deploy.sh    # contracts, and the page's settings in web/config.js
./scripts/setup.sh     # what the issuer does once
./scripts/demo.sh      # borrow, repay, default, margin calls and a lost wallet
./scripts/limits.sh    # what the heaviest calls cost, next to the network's limits
./scripts/sample.sh    # leaves two open pledges for the page's wallet check
node scripts/second-app.mjs  # two lending apps on one wallet
python3 scripts/proof.py  # refreshes the proof page from the run logs
node scripts/keep-alive.mjs  # testnet drops unused contracts after 7 days; this adds 120
```

To repeat the wizard proof, generate a project with `@openzeppelin/rwa-wizard-cli`, run
its own build, deploy and `bootstrap-demo-mint.sh` scripts, then
`./scripts/wizard-proof.sh PATH_TO_PROJECT`.

Contract addresses are in [deployments/README.md](deployments/README.md). Steps
marked "refused" were rejected in simulation, so they have no transaction. One forbidden
transfer was sent anyway, and failed on the ledger. The web page
has no build step and ships an unmodified `@stellar/stellar-sdk` 17.5.0.

## License

MIT. `demo-token` and `demo-compliance` are adapted from OpenZeppelin's stellar-contracts
(MIT, see `licenses/`). `web/vendor` holds `@stellar/stellar-sdk` (Apache-2.0).
