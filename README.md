# Migration Privacy Feedback

Portable, read-only privacy feedback for Orchard migration plans in Zcash light wallets.

This component consumes a user migration plan, a raw mempool stream from `GetMempoolStream`, and a recent confirmed-history window from the same lightwallet gRPC endpoint. It parses full raw transactions with `zcash_primitives::transaction::Transaction::read`, extracts the cleartext Orchard `value_balance`, treats positive Orchard value balance as an outflow from old Orchard, and computes a live anonymity read over exact `(net_amount_zat, time_bucket)` collisions.

This crate does not build, sign, broadcast, or modify transactions. It does not hook into a wallet sync loop. It only reports whether planned migration chunks currently blend with others or stand out as uniquely linkable. The output is a live snapshot, not a guarantee.

## What It Reports

- Per planned migration transaction:
  - amount
  - anonymity set size
  - whether it is currently uniquely linkable
- Residual handling:
  - the residual is flagged explicitly
  - if it is the only observed transaction with that exact `(amount, bucket)` key, it is reported as uniquely linkable
- Overall summary:
  - singleton rate by count
  - singleton rate by value
  - plain-language snapshot summary

## How It Works

1. `GetMempoolStream` yields full `RawTransaction` values.
2. `parse_raw_transaction` deserializes the bytes and reads `orchard_bundle().value_balance()`.
3. Positive Orchard value balance is interpreted as value leaving old Orchard.
4. Recent confirmed history is loaded by:
   - fetching a recent compact block range
   - selecting transactions with Orchard actions
   - fetching each full raw transaction with `GetTransaction`
   - parsing the same Orchard value balance
5. The observed set is reduced to exact `(net_amount_zat, time_bucket)` keys.
6. Planned amounts are looked up against that observed frequency map.

## Vizor-Modeled Denomination Planning

The staged demo models the current Vizor migration policy:

- reserve the prep fee first
- decompose the whole-ZEC portion greedily using `1000`, `100`, `10`, and `1` ZEC outputs
- emit the residual as its own migration tx only if `residual > migration_fee + minimum_output`
- otherwise keep the residual as Orchard change or dust it into fee
- cap a run at `64` prepared notes

The demo plan input `2_345_688_901` zatoshis becomes:

- `1_000_000_000`
- `1_000_000_000`
- `100_000_000`
- `100_000_000`
- `100_000_000`
- `45_678_901` residual

## Running The Staged Demo

The staged demo is the fastest way to see the component working before real post-Ironwood migration traffic exists:

```bash
cargo run --example staged_feedback_demo
```

or:

```bash
bash scripts/run_staged_demo.sh
```

This run is explicitly labeled as staged/mock data. It models the Vizor denomination policy and a realistic heavy-tailed balance distribution, so standard denominations collide while high-entropy residuals stay unique. Pending staged transactions are injected through the real mempool raw-parse path. Recent confirmed staged transactions are also serialized v5 Orchard transactions that are parsed before evaluation.

The live Zaino/lightwalletd plumbing was verified separately against a real endpoint. Real anonymity signal only starts once actual migration traffic exists post-Ironwood.

### Sample Staged Output

```text
Migration privacy feedback (staged mock data)
==============================================
This run uses staged/mock Orchard migration traffic modeled on the Vizor denomination policy and a heavy-tailed balance distribution.
Pending traffic is injected through the real mempool raw-parse path. Recent confirmed traffic is synthesized as real raw v5 Orchard transactions and then parsed before evaluation.
The live Zaino/lightwalletd plumbing was verified separately. Real anonymity signal only starts once post-Ironwood migration traffic exists.

Observed staged set: 216 pending txs + 156 recent confirmed txs = 372 total observed migrations
Modeled plan input: 2345688901 zatoshis

Per-chunk anonymity read
------------------------
- denomination: 1000000000 zatoshis | anonymity set 38 | blends with others
- denomination: 1000000000 zatoshis | anonymity set 38 | blends with others
- denomination: 100000000 zatoshis | anonymity set 97 | blends with others
- denomination: 100000000 zatoshis | anonymity set 97 | blends with others
- denomination: 100000000 zatoshis | anonymity set 97 | blends with others
- residual: 45678901 zatoshis | anonymity set 1 | uniquely linkable

Summary
-------
5 of 6 planned migration transactions currently blend with others. Your residual of 45678901 zatoshis is currently uniquely linkable. This is a live snapshot, not a guarantee.
Singleton rate: 16.7% by count | 1.9% by value
Residual flag: 45678901 zatoshis is currently uniquely linkable in the staged observed set.
Planned chunks: 5 standard denomination txs + 1 residual txs
```

## Running The Live Demo

The live demo connects to a real lightwallet gRPC endpoint and consumes the raw mempool stream:

```bash
cargo run --example feedback_demo -- \
  --endpoint http://127.0.0.1:8137 \
  --bucket-seconds 300 \
  --recent-blocks 20 \
  --pending-ttl-seconds 1800 \
  --denominations 100000000,50000000,10000000 \
  --total-amount 260000013
```

You can also provide an explicit plan:

```bash
cargo run --example feedback_demo -- \
  --endpoint http://127.0.0.1:8137 \
  --bucket-seconds 300 \
  --plan-amounts 100000000,100000000,50000000,10000013 \
  --denominations 100000000,50000000,10000000
```

When no real Orchard migration traffic exists yet, the observed set may be empty. That is expected. The staged demo above exists to show the feature behavior before the live network naturally supplies those collisions.

## Notes

- Matching is exact. Collisions require the same amount and the same time bucket.
- The output intentionally says "uniquely linkable", never "identified".
- Pending status is derived from the mempool stream source itself, not from `RawTransaction.height`.
- The staged demo is honest mock data, not a claim about current mainnet or testnet migration anonymity.
