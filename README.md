# Transaction Processor

Async CSV transaction processor with concurrent batching. Designed for high-throughput transaction processing.

## Assumptions

- Floats with greater than 4 decimal places are truncated (not rounded)
- System should be ready for deployment in concurrent server environments handling multiple transaction streams (currently single-file for spec compliance)
- Dispute operations require client ownership verification to prevent cross-client attacks
- The file path may not be absolute and might be in multiple places

## Implementation

**Async Batching**: Uses `tokio::select!` to process transactions in batches of 5000 OR flush every 100ms, whichever comes first. This provides consistent latency under varying load conditions.

**Concurrency**: DashMap provides lock-free concurrent access to account and transaction state across async tasks.

**Precision**: Decimal arithmetic with `trunc_with_scale(4)` for true truncation (no rounding) to 4 decimal places.

**Validation**: 
- Client ownership validation for dispute/resolve/chargeback operations
- Rejects negative amounts for deposits and withdrawals
- Insufficient funds checking for withdrawals
- Transaction existence validation for dispute operations

**Error Handling**: Serde drops malformed CSV lines; CSV trim removes whitespace; invalid operations are ignored per spec.

**File Resolution**: Searches multiple directories (current, src/, target/, target/debug/, target/release/) for input files.

## Key Features

- Ready for concurrent file stream processing (currently single-file for spec compliance)
- Time-based batch flushing prevents transaction starvation
- Account locking after chargebacks with state preservation
- Dispute state tracking in stored transactions
- Sorted client output for deterministic results

## Performance
High-throughput concurrent processing with superlinear scaling:

- 4.7M+ transactions/second: 18 million transactions (6x3 files) processed in 3.8 seconds
- Superlinear efficiency gains: 3 files in 1.23s vs 18 files in 3.8s (nearly 2x better per-file throughput at higher concurrency)
- Realistic workload: Benchmarks use proper financial transaction patterns with 5% dispute activity

## Architecture

The processor maintains two concurrent hash maps:
- `accounts`: Client balances and lock status
- `transactions`: Historical transaction data for dispute resolution

All operations are async and designed to handle high transaction volumes efficiently while maintaining decimal precision and security constraints.

## Testing

Validated against edge cases including insufficient funds, account locking, dispute cycles, and precision handling. Benchmarked with large randomly-generated datasets.

`main` provides two config vars:

```
    const CONCURRENT: bool = false; // Set to true for multiple file processing
    const WITH_BENCH: bool = false; // To print elapsed time for benchmark 
```

**Note**: An LLM assisted throughout the process, most notably in rapid prototyping multiple concurrency models (as I remember):
- Actor maintaining each map (transactions, accounts) with channels for concurrency: ~9s for single file, ~15s for 3 files
- Actor maintaining each map with one-shot channels per transaction: ~11s for single file, ~25s for 3 files
- Mutex-based synchronization: abandoned due to poor performance
- Rayon based model with dashmap experienced what appeared to be dead locks and was abandoned
- RwLock implementation: ~3s for single file, ~15s for 3 files
- Current DashMap implementation: ~3s baseline, ~1.13s with cargo optimizations (chosen for superior performance)