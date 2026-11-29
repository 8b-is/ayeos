#![deny(clippy::float_arithmetic)]

use std::env;

use ayeos::{dequantize, genesis, seed_hash_hex};

fn main() {
    let args: Vec<String> = env::args().collect();
    let dim: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(256);
    let group_size: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(64);

    let hash = seed_hash_hex();
    eprintln!("ayeOS matrix — LINOSV seed (SHA-256: {}...)", &hash[..16]);
    eprintln!("generating {}x{} matrix, group_size={}...", dim, dim, group_size);

    let m = genesis(dim, group_size);
    let recovered = dequantize(&m.codes, &m.scales_q16, m.dim, m.group_size);

    println!("first 8x8 patch of dequantized ternary weights {{-1, 0, +1}}:");
    for i in 0..8.min(m.dim) {
        for j in 0..8.min(m.dim) {
            let idx = i * m.dim + j;
            let g = idx / group_size;
            let scale = m.scales_q16[g];
            let label = if recovered[idx] > scale / 2 {
                "1"
            } else if recovered[idx] < -(scale / 2) {
                "-1"
            } else {
                "0"
            };
            print!("{:>4} ", label);
        }
        println!();
    }

    let ratio = m.compression_ratio_pq();
    let bps = m.sparsity_bps();
    println!();
    println!("stats:");
    println!("  dim:          {}x{}", m.dim, m.dim);
    println!("  group_size:   {}", m.group_size);
    println!(
        "  weights:      {} q16 ({} bytes)",
        m.weights_q16.len(),
        m.weights_q16.len() * 4
    );
    println!("  packed:       {} bytes", m.codes.len());
    println!(
        "  scales:       {} q16 ({} bytes)",
        m.scales_q16.len(),
        m.scales_q16.len() * 4
    );
    println!("  ratio:        {}x ({}/{})", ratio.format_2dp(), ratio.p, ratio.q);
    println!("  sparsity:     {}.{:02}%", bps / 100, bps % 100);
    println!("  seed:         LINOSV");
    println!("  seed_hash:    {}", &hash[..16]);
}
