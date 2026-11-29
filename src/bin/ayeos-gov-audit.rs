#![deny(clippy::float_arithmetic)]

use ayeos::gov_defense::build_gov_defense_assurance_report;
use std::env;

fn main() {
    let args: Vec<String> = env::args().collect();
    let rep = build_gov_defense_assurance_report();

    if args.iter().any(|a| a == "--markdown") {
        println!("# AyeOS Sovereign Enterprise & Government Assurance Report (v{})", rep.version);
        println!();
        println!(
            "- Verified Controls: `{}/{}` (`p/q = {}/{}`) | `FP_OPS = {}`",
            rep.verified_controls,
            rep.total_controls,
            rep.assurance_ratio_pq.p,
            rep.assurance_ratio_pq.q,
            rep.fp_ops
        );
        println!();
        println!("| Control | Threat Addressed | Frameworks | Zero-Float / Authority |");
        println!("|---|---|---|---|");
        for c in &rep.controls {
            println!(
                "| `{}` | {} | {} | `FP_OPS={}` / `AUTH={}` |",
                c.control_id, c.threat_addressed, c.frameworks, c.fp_ops, c.authority_bits
            );
        }
        println!();
        println!("## Sovereign Commercial Tiers");
        println!("| Tier | Audience | Minimum Annual USD | Privacy Invariant |");
        println!("|---|---|---:|---|");
        for t in &rep.commercial_tiers {
            println!(
                "| `{}` | {} | `${}` | {} |",
                t.tier_id, t.audience, t.annual_usd_min, t.privacy_invariant
            );
        }
        return;
    }

    println!("{}", serde_json::to_string_pretty(&rep).unwrap());
}
