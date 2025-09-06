use dashmap::DashMap;
use rust_decimal::Decimal;
use serde::{Deserialize, Deserializer};
use std::env;
use std::fs::File;
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

fn deserialize_decimal<'de, D>(deserializer: D) -> Result<Option<Decimal>, D::Error>
where
    D: Deserializer<'de>,
{
    let s = String::deserialize(deserializer)?;
    let trimmed = s.trim();

    if trimmed.is_empty() {
        return Ok(None);
    }

    match Decimal::from_str(trimmed) {
        Ok(decimal) => {
            // Ensure max 4 decimal places
            Ok(Some(decimal.trunc_with_scale(4)))
        }
        Err(_) => Err(serde::de::Error::custom(format!(
            "Invalid decimal: '{}'",
            trimmed
        ))),
    }
}

#[derive(Debug, Clone, Deserialize)]
struct Transaction {
    #[serde(rename = "type")]
    tx_type: String,
    client: u16,
    tx: u32,
    #[serde(deserialize_with = "deserialize_decimal")]
    amount: Option<Decimal>,
}

#[derive(Debug, Clone)]
struct Account {
    available: Decimal,
    held: Decimal,
    total: Decimal,
    locked: bool,
}

impl Account {
    fn new() -> Self {
        Self {
            available: Decimal::ZERO,
            held: Decimal::ZERO,
            total: Decimal::ZERO,
            locked: false,
        }
    }
}

#[derive(Debug, Clone)]
struct StoredTransaction {
    client: u16,
    amount: Decimal,
    disputed: bool,
}

struct TransactionProcessor {
    accounts: Arc<DashMap<u16, Account>>,
    transactions: Arc<DashMap<u32, StoredTransaction>>,
}

impl TransactionProcessor {
    fn new() -> Self {
        Self {
            accounts: Arc::new(DashMap::new()),
            transactions: Arc::new(DashMap::new()),
        }
    }

    async fn process_transaction_batch(&self, transactions: Vec<Transaction>) {
        for transaction in transactions {
            match transaction.tx_type.as_str() {
                "deposit" => self.handle_deposit(transaction).await,
                "withdrawal" => self.handle_withdrawal(transaction).await,
                "dispute" => self.handle_dispute(transaction).await,
                "resolve" => self.handle_resolve(transaction).await,
                "chargeback" => self.handle_chargeback(transaction).await,
                _ => {}
            }
        }
    }

    async fn handle_deposit(&self, tx: Transaction) {
        let Some(amount) = tx.amount else {
            return;
        };
        if amount < Decimal::ZERO {
            return;
        }

        self.transactions.insert(
            tx.tx,
            StoredTransaction {
                client: tx.client,
                amount,
                disputed: false,
            },
        );

        let mut account = self.accounts.entry(tx.client).or_insert_with(Account::new);
        if account.locked {
            return;
        }
        account.available += amount;
        account.total += amount;
    }

    async fn handle_withdrawal(&self, tx: Transaction) {
        let Some(amount) = tx.amount else {
            return;
        };
        if amount < Decimal::ZERO {
            return;
        }

        let mut account = self.accounts.entry(tx.client).or_insert_with(Account::new);
        if account.locked || account.available < amount {
            return;
        }

        account.available -= amount;
        account.total -= amount;

        self.transactions.insert(
            tx.tx,
            StoredTransaction {
                client: tx.client,
                amount,
                disputed: false,
            },
        );
    }

    async fn handle_dispute(&self, tx: Transaction) {
        let original_tx = match self.transactions.get(&tx.tx) {
            Some(tx) => tx.clone(),
            None => return,
        };

        if original_tx.client != tx.client || original_tx.disputed {
            return;
        }

        let mut account = self.accounts.entry(tx.client).or_insert_with(Account::new);
        if account.locked || account.available < original_tx.amount {
            return;
        }

        account.available -= original_tx.amount;
        account.held += original_tx.amount;

        if let Some(mut tx_account) = self.transactions.get_mut(&tx.tx) {
            tx_account.disputed = true;
        }
    }

    async fn handle_resolve(&self, tx: Transaction) {
        let original_tx = match self.transactions.get(&tx.tx) {
            Some(tx) => tx.clone(),
            None => return,
        };

        if original_tx.client != tx.client || !original_tx.disputed {
            return;
        }

        let mut account = self.accounts.entry(tx.client).or_insert_with(Account::new);
        if account.locked {
            return;
        }

        account.held -= original_tx.amount;
        account.available += original_tx.amount;

        if let Some(mut tx_account) = self.transactions.get_mut(&tx.tx) {
            tx_account.disputed = false;
        }
    }

    async fn handle_chargeback(&self, tx: Transaction) {
        let original_tx = match self.transactions.get(&tx.tx) {
            Some(tx) => tx.clone(),
            None => return,
        };

        if original_tx.client != tx.client || !original_tx.disputed {
            return;
        }

        let mut account = self.accounts.entry(tx.client).or_insert_with(Account::new);
        account.held -= original_tx.amount;
        account.total -= original_tx.amount;
        account.locked = true;

        if let Some(mut tx_account) = self.transactions.get_mut(&tx.tx) {
            tx_account.disputed = false;
        }
    }

    async fn print_final_state(&self) {
        println!("client,available,held,total,locked");
        let mut clients: Vec<_> = self.accounts.iter().map(|entry| *entry.key()).collect();
        clients.sort();

        for client_id in clients {
            if let Some(account) = self.accounts.get(&client_id) {
                println!(
                    "{},{},{},{},{}",
                    client_id,
                    account.available.round_dp(4),
                    account.held.round_dp(4),
                    account.total.round_dp(4),
                    account.locked
                );
            }
        }
    }
}

async fn process_file(filename: String, processor: Arc<TransactionProcessor>) {
    use tokio::time::{MissedTickBehavior, interval};
    const BATCH_SIZE: usize = 5000;
    const FLUSH_INTERVAL_MS: u64 = 100;

    let file = File::open(&filename).unwrap();
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(file);

    let mut transactions_iter = reader.deserialize::<Transaction>();
    let mut flush_timer = interval(Duration::from_millis(FLUSH_INTERVAL_MS));
    flush_timer.set_missed_tick_behavior(MissedTickBehavior::Skip);

    let mut batch = Vec::new();
    let mut iter_exhausted = false;

    loop {
        if iter_exhausted && batch.is_empty() {
            break;
        }

        tokio::select! {
            // Try to read next transaction
            _ = async {
                if !iter_exhausted {
                    if let Some(result) = transactions_iter.next() {
                        if let Ok(transaction) = result {
                            batch.push(transaction);
                        }
                    } else {
                        iter_exhausted = true;
                    }
                }
            } => {
                // Check if batch is full
                if batch.len() >= BATCH_SIZE {
                    processor.process_transaction_batch(std::mem::take(&mut batch)).await;
                }
            }
            // Timer tick - flush any pending transactions
            _ = flush_timer.tick() => {
                if !batch.is_empty() {
                    processor.process_transaction_batch(std::mem::take(&mut batch)).await;
                }
            }
        }
    }
}

fn find_file(filename: &str) -> Option<String> {
    // Try project directory (current working directory)
    if Path::new(filename).exists() {
        return Some(filename.to_string());
    }
    // Try src directory
    let src_path = format!("src/{}", filename);
    if Path::new(&src_path).exists() {
        return Some(src_path);
    }
    // Try target directory
    let target_path = format!("target/{}", filename);
    if Path::new(&target_path).exists() {
        return Some(target_path);
    }
    // Try target/debug directory
    let target_debug_path = format!("target/debug/{}", filename);
    if Path::new(&target_debug_path).exists() {
        return Some(target_debug_path);
    }
    // Try target/release directory
    let target_release_path = format!("target/release/{}", filename);
    if Path::new(&target_release_path).exists() {
        return Some(target_release_path);
    }
    // Treat as absolute path (last resort)
    if Path::new(filename).is_absolute() && Path::new(filename).exists() {
        return Some(filename.to_string());
    }
    None
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::Instant;

    const CONCURRENT: bool = false; // Set to true for multiple file processing
    const WITH_BENCH: bool = false; // To print elapsed time for benchmark 

    let args: Vec<String> = env::args().collect();

    if !CONCURRENT && args.len() != 2 {
        eprintln!("Usage: cargo run -- transactions.csv > accounts.csv");
        std::process::exit(1);
    } else if CONCURRENT && args.len() < 2 {
        eprintln!("Usage: cargo run -- file1.csv file2.csv ... > accounts.csv");
        std::process::exit(1);
    }

    let mut filenames = Vec::new();
    for filename in &args[1..] {
        let resolved_path = match find_file(filename) {
            Some(path) => path,
            None => {
                eprintln!(
                    "Error: Could not find file '{}' in any of the following locations:",
                    filename
                );
                eprintln!("  - Current directory: {}", filename);
                eprintln!("  - src/: src/{}", filename);
                eprintln!("  - target/: target/{}", filename);
                eprintln!("  - target/debug/: target/debug/{}", filename);
                eprintln!("  - target/release/: target/release/{}", filename);
                eprintln!("  - Absolute path: {}", filename);
                std::process::exit(1);
            }
        };
        filenames.push(resolved_path);
    }

    let start_time = if WITH_BENCH {
        Some(Instant::now())
    } else {
        None
    };

    let processor = Arc::new(TransactionProcessor::new());
    let mut tasks = Vec::new();

    for filename in filenames {
        let processor_clone = Arc::clone(&processor);
        let task = tokio::spawn(process_file(filename, processor_clone));
        tasks.push(task);
    }

    for task in tasks {
        task.await?;
    }

    processor.print_final_state().await;

    if let Some(start_time) = start_time {
        let elapsed = start_time.elapsed();
        eprintln!("Processing completed in: {:?}", elapsed);
    }

    Ok(())
}
