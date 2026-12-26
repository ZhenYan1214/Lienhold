# Who can use it today

I read every contract on Stellar mainnet to find out: all 120,464,220 ledger entries in the
network's official snapshot of 26 December 2026 (ledger 66,198,975), and the compiled code of
all 72,585 live contracts in it. Classic assets' built-in contracts are not counted.

![4 SEP-57 tokens are live on mainnet. Lienhold works with the code of 3](assets/mainnet.png)

## 1. Four SEP-57 tokens are live

| Token | In supply | Lienhold |
| --- | --- | --- |
| [RTDUSD](https://stellar.expert/explorer/public/contract/CCWXGSHWM235OWOE7JPFKFAIWJYPF2JKXDABMQOMB6BXTBLAT5CK5YT2), a tokenized bank deposit | 7,118.04 | Tested on this code |
| [Ascend Tokenized Deposit](https://stellar.expert/explorer/public/contract/CAS7JHAV2NCRO7Z5JKKMJYDIULASLEJAWZARAXTOERDQICTAST7UNQFT) | 0 | Same code as RTDUSD |
| [Ascend MMF SEP57 Test](https://stellar.expert/explorer/public/contract/CAWIP2HIPRZ6HNADQ7U7PCFCY6WYNQDMHHIWST2DM4ZJ23X6TY3FNW3I) | 0 | Same code as RTDUSD |
| [Strata Vault USDC](https://stellar.expert/explorer/public/contract/CADLAFSSH3HKO42WVAF24DV6D2WB5UUP6F2XRRCUO45BKWSYBT7NL6VV) | 0 | Its own version, not tested |

This is early: one token has any supply. None of the four has a module on the two events
Lienhold uses. The names are the ones on the contracts. I have not spoken with the
people who run them.

The test copied the first token's code and its compliance contract, byte for byte, to
testnet. Then it installed Lienhold and ran one pledge from start to default:
[log](../deployments/mainnet-code-run.txt), [script](../scripts/mainnet-code-proof.sh).
Only the identity check was replaced, so that test accounts could hold the token.

## 2. Someone is already trying pledges there, by moving the tokens

Fifteen live contracts share one code that keeps a pledge count (`pledged_of`,
`total_pledged`). They wrap tokens such as BENJI, WisdomTree's WTGX and USDM1. Seven hold
pledges today, and in all seven the contract itself holds every pledged token.
[See the largest](https://stellar.expert/explorer/public/contract/CBDE4BWBDZY3B6ZTS7HJ3ATR5WECE5EE334N6KB3QHVEDDYLSR7RTA44).

It looks like a trial: the amounts are small, the BENJI and WTGX ones are empty, and five of
the seven in use wrap tokens whose issuer names no website. Still, it shows how a pledge is
made today: the tokens leave the holder. With Lienhold they stay in the holder's wallet.

## 3. The largest funds would need an upgrade first

| Share of value in October | Token type | Could it use Lienhold? |
| --- | --- | --- |
| 51.6% | Spiko's nine funds: contracts with an `upgrade` function, and no function to freeze or pledge part of a balance | After the issuer upgrades them to ask a compliance contract |
| about 15% | Other contract tokens | Depends on the token |
| about 33% | Classic assets, such as BENJI and USDY | No. They cannot call a contract before a transfer |

Shares of value: [RedStone Research](https://www.redstone.finance/research/next-phase-rwa-stellar-2026/),
16 October 2026, $3.56B in total.

## Count it again

```sh
tools/mainnet-count/run.sh    # needs Rust, curl and Python; streams about 5 GB
```

A contract counts as an SEP-57 token if its code offers `balance`, `transfer`, `decimals`,
`compliance`, `set_compliance`, `identity_verifier` and `freeze_partial_tokens`. The last
result is in [result.json](../tools/mainnet-count/result.json). It also lists
one more SEP-57 token, LINKFIN, in the archive of expired entries.
