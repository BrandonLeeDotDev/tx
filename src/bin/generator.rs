use rand::{thread_rng, Rng};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::env;

#[derive(Debug)]
struct Transaction {
    tx_type: String,
    client: u16,
    tx_id: u32,
    amount: Option<f64>,
}

struct Generator {
    client_count: u16,
    next_tx_id: u32,
    // Store completed transactions per client for dispute referencing
    client_transactions: HashMap<u16, Vec<u32>>,
    // Track disputed transactions
    disputed: HashMap<u32, u16>,
    // Simple balance tracking
    balances: HashMap<u16, f64>,
}

impl Generator {
    fn new(client_count: u16) -> Self {
        Self {
            client_count,
            next_tx_id: 1,
            client_transactions: HashMap::new(),
            disputed: HashMap::new(),
            balances: HashMap::new(),
        }
    }
    
    fn generate_all(&mut self, count: usize) -> Vec<Transaction> {
        let mut transactions = Vec::with_capacity(count);
        let mut rng = thread_rng();
        
        // Give each client an initial deposit
        for client_id in 1..=self.client_count {
            let amount = rng.gen_range(500.0..3000.0);
            let tx = self.create_deposit(client_id, amount);
            self.track_transaction(&tx);
            transactions.push(tx);
            
            if transactions.len() >= count {
                return transactions;
            }
        }
        
        // Generate remaining transactions
        while transactions.len() < count {
            let client_id = rng.gen_range(1..=self.client_count);
            let rand_value = rng.gen_range(0.0..1.0);
            
            let tx = match rand_value {
                // 50% deposits
                r if r < 0.5 => {
                    let amount = rng.gen_range(10.0..1000.0);
                    self.create_deposit(client_id, amount)
                }
                
                // 40% withdrawals
                r if r < 0.9 => {
                    let balance = self.balances.get(&client_id).copied().unwrap_or(0.0);
                    if balance > 20.0 {
                        let amount = rng.gen_range(5.0..(balance * 0.8));
                        self.create_withdrawal(client_id, amount)
                    } else {
                        let amount = rng.gen_range(50.0..300.0);
                        self.create_deposit(client_id, amount)
                    }
                }
                
                // 6% disputes
                r if r < 0.96 => {
                    if let Some(tx_id) = self.get_disputeable_tx(client_id, &mut rng) {
                        self.create_dispute(client_id, tx_id)
                    } else {
                        let amount = rng.gen_range(50.0..300.0);
                        self.create_deposit(client_id, amount)
                    }
                }
                
                // 3% resolves  
                r if r < 0.99 => {
                    if let Some(tx_id) = self.get_disputed_tx(client_id, &mut rng) {
                        self.create_resolve(client_id, tx_id)
                    } else {
                        let amount = rng.gen_range(50.0..300.0);
                        self.create_deposit(client_id, amount)
                    }
                }
                
                // 1% chargebacks
                _ => {
                    if let Some(tx_id) = self.get_disputed_tx(client_id, &mut rng) {
                        self.create_chargeback(client_id, tx_id)
                    } else {
                        let amount = rng.gen_range(50.0..300.0);
                        self.create_deposit(client_id, amount)
                    }
                }
            };
            
            self.track_transaction(&tx);
            transactions.push(tx);
        }
        
        transactions
    }
    
    fn create_deposit(&mut self, client: u16, amount: f64) -> Transaction {
        let tx_id = self.next_tx_id;
        self.next_tx_id += 1;
        
        Transaction {
            tx_type: "deposit".to_string(),
            client,
            tx_id,
            amount: Some((amount * 100.0).round() / 100.0),
        }
    }
    
    fn create_withdrawal(&mut self, client: u16, amount: f64) -> Transaction {
        let tx_id = self.next_tx_id;
        self.next_tx_id += 1;
        
        Transaction {
            tx_type: "withdrawal".to_string(),
            client,
            tx_id,
            amount: Some((amount * 100.0).round() / 100.0),
        }
    }
    
    fn create_dispute(&self, client: u16, referenced_tx: u32) -> Transaction {
        Transaction {
            tx_type: "dispute".to_string(),
            client,
            tx_id: referenced_tx,  // Reference existing transaction
            amount: None,
        }
    }
    
    fn create_resolve(&self, client: u16, referenced_tx: u32) -> Transaction {
        Transaction {
            tx_type: "resolve".to_string(),
            client,
            tx_id: referenced_tx,
            amount: None,
        }
    }
    
    fn create_chargeback(&self, client: u16, referenced_tx: u32) -> Transaction {
        Transaction {
            tx_type: "chargeback".to_string(),
            client,
            tx_id: referenced_tx,
            amount: None,
        }
    }
    
    fn track_transaction(&mut self, tx: &Transaction) {
        match tx.tx_type.as_str() {
            "deposit" => {
                if let Some(amount) = tx.amount {
                    *self.balances.entry(tx.client).or_insert(0.0) += amount;
                    self.client_transactions.entry(tx.client).or_insert_with(Vec::new).push(tx.tx_id);
                }
            }
            "withdrawal" => {
                if let Some(amount) = tx.amount {
                    let balance = self.balances.entry(tx.client).or_insert(0.0);
                    *balance -= amount;
                    self.client_transactions.entry(tx.client).or_insert_with(Vec::new).push(tx.tx_id);
                }
            }
            "dispute" => {
                self.disputed.insert(tx.tx_id, tx.client);
            }
            "resolve" | "chargeback" => {
                self.disputed.remove(&tx.tx_id);
            }
            _ => {}
        }
    }
    
    fn get_disputeable_tx(&self, client: u16, rng: &mut impl Rng) -> Option<u32> {
        let client_txs = self.client_transactions.get(&client)?;
        if client_txs.is_empty() {
            return None;
        }
        
        // Filter out already disputed transactions
        let available: Vec<u32> = client_txs.iter()
            .filter(|&&tx_id| !self.disputed.contains_key(&tx_id))
            .copied()
            .collect();
            
        if available.is_empty() {
            None
        } else {
            let idx = rng.gen_range(0..available.len());
            Some(available[idx])
        }
    }
    
    fn get_disputed_tx(&self, client: u16, rng: &mut impl Rng) -> Option<u32> {
        let disputed_by_client: Vec<u32> = self.disputed.iter()
            .filter(|(_, c)| **c == client)
            .map(|(&tx_id, _)| tx_id)
            .collect();
            
        if disputed_by_client.is_empty() {
            None
        } else {
            let idx = rng.gen_range(0..disputed_by_client.len());
            Some(disputed_by_client[idx])
        }
    }
}

fn write_to_csv(transactions: &[Transaction], filename: &str) -> std::io::Result<()> {
    let file = File::create(filename)?;
    let mut writer = BufWriter::new(file);
    
    writeln!(writer, "type,client,tx,amount")?;
    
    for tx in transactions {
        match tx.tx_type.as_str() {
            "deposit" | "withdrawal" => {
                writeln!(writer, "{},{},{},{:.2}", 
                    tx.tx_type, tx.client, tx.tx_id, tx.amount.unwrap())?;
            }
            "dispute" | "resolve" | "chargeback" => {
                writeln!(writer, "{},{},{},", 
                    tx.tx_type, tx.client, tx.tx_id)?;
            }
            _ => {}
        }
    }
    
    writer.flush()?;
    Ok(())
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = env::args().collect();
    
    let (count, clients, filename) = if args.len() >= 4 {
        (
            args[1].parse().unwrap_or(1000000),
            args[2].parse().unwrap_or(10000), 
            args[3].clone()
        )
    } else {
        println!("Usage: {} <count> <clients> <filename>", args[0]);
        (1000000, 10000, "transactions.csv".to_string())
    };
    
    println!("Generating {} transactions for {} clients...", count, clients);
    
    let start = std::time::Instant::now();
    let mut generator = Generator::new(clients);
    let transactions = generator.generate_all(count);
    
    println!("Generated in {:?}", start.elapsed());
    
    let write_start = std::time::Instant::now();
    write_to_csv(&transactions, &filename)?;
    println!("Written to {} in {:?}", filename, write_start.elapsed());
    
    // Show distribution
    let mut type_counts = HashMap::new();
    for tx in &transactions {
        *type_counts.entry(&tx.tx_type).or_insert(0) += 1;
    }
    
    println!("\nDistribution:");
    for (tx_type, count) in type_counts {
        let pct = (count as f64 / transactions.len() as f64) * 100.0;
        println!("  {}: {} ({:.1}%)", tx_type, count, pct);
    }
    
    Ok(())
}