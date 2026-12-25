# Lienhold (working title): a pledge registry for regulated tokens on Stellar

Pledge tokenized fund shares without moving them. A compliance module for
OpenZeppelin's Stellar RWA token records **who** a pledge is for and **how much**
is pledged. The pledged part cannot leave the wallet; the rest stays usable.

**Status:** testnet prototype. Not audited. The fund share is a demo asset with no
value, and the cash is testnet XLM. No issuer or lender has reviewed this yet.

## Why

OpenZeppelin's RWA token can freeze part of a wallet, but it stores one number per
wallet. It does not say if the freeze is a legal hold or collateral, or for which
lender. This module keeps those apart.

## Contracts

| Contract | Job |
| --- | --- |
| `pledge-registry` | The module. Records pledges and rejects transfers and burns that would dip into them |
| `enforcer` | The only contract with the forced-transfer role. Moves a pledge that is due, to where the secured party asks. No admin |
| `loan` | Example lender app: offer, accept, repay, claim default. Never holds the collateral. No admin |
| `demo-token`, `demo-compliance` | Adapted from OpenZeppelin stellar-contracts v0.8.0 (MIT) |
| `demo-oracle` | Stands in for the fund's daily price, with the SEP-40 read interface. Anyone can restamp the price's time, so the demo keeps working. Never do that in production |
| `demo-identity` | Plain allowlist standing in for a real identity check |
| `demo-playground` | Lets a web visitor play the issuer for their own wallet only. Holds the demo token's manager role |

The registry and enforcer are separate because Soroban forbids re-entry: the token
calls the registry while a forced transfer is running.

## Rules

- Older pledges are paid first. The same tokens cannot be pledged twice.
- Tokens frozen by the issuer are never used for enforcement.
- Wallet recovery carries the pledge to the new wallet.
- A pledge is refused if the token does not really call the module.

The example loan adds:

- A loan starts only with fresh prices for both sides and debt within 90% of the
  collateral's value. Any SEP-40 oracle works; the testnet deployment reads XLM from
  Reflector.
- On default the lender gets shares worth the debt plus 1%. The rest unlocks.
- A missing, stale, zero or future price stops a claim. If prices stay unusable for 3
  days after the due date, the price from the loan's start is used.
- If the issuer has frozen part of the wallet, the loan stays open for the unpaid part.
- A lender who cannot receive cash cannot block repayment. The cash waits for them.

## Try the web demo

```sh
python -m http.server 4173 --bind 127.0.0.1 --directory web
```

Open http://localhost:4173. No wallet or install is needed: the page makes two
throwaway testnet accounts and keeps their keys in the browser tab. You can lend,
borrow, try to move pledged shares, repay, default, and freeze shares as the issuer.

The site is plain HTML, CSS and JavaScript with no build step. It includes an
unmodified copy of `@stellar/stellar-sdk` 17.5.0 (Apache-2.0) in `web/vendor`.

## Run the contracts

```sh
cargo test                # 35 tests, 8 of them random-call tests
./scripts/deploy.sh       # throwaway testnet keys, kept in the Stellar CLI keystore; also writes web/config.js
./scripts/setup.sh        # what an issuer does once
./scripts/demo.sh         # borrow, repay, default on testnet
```

Addresses: `deployments/testnet.env`. Last run with transaction hashes:
`deployments/testnet-run.txt`. Steps marked "refused" were rejected in simulation,
so they have no transaction.

## Limits

- The issuer can still remove the module or force-move pledged tokens. A seizure
  emits an `Impaired` event, but lenders must trust the issuer.
- It works only with tokens built on this RWA standard (SEP-57, a draft). It does
  not work with classic Stellar assets.
- The loan trusts its price feeds. The fund price here is set by one demo key.
- There are no margin calls. If the shares fall below the debt before the due date,
  the lender gets the whole pledge and bears the rest of the loss.

## License

MIT, see `LICENSE`. `demo-token` and `demo-compliance` are adapted from OpenZeppelin's
stellar-contracts (MIT, `licenses/`). `web/vendor` holds `@stellar/stellar-sdk`
(Apache-2.0).
