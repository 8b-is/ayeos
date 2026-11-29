//! `ayeos-pool` — CLI utility for the `https://ayeos.com/pool/` WavePool protocol
//! (`FP_OPS = 0`, G.711 mu-law 16 kHz, `0x01` spatial binary frames, integer FDTD check).

#![deny(clippy::float_arithmetic)]

use ayeos::pool::{
    decode_inbound_voice_frame, encode_outbound_voice_frame, linear16_to_ulaw,
    step_pool_fdtd_i32, synthesize_pool_harmonic_chime, POOL_N, POOL_W,
};
use std::env;
use std::fs;

fn main() {
    let args: Vec<String> = env::args().collect();

    if args.iter().any(|a| a == "--self-test") {
        let chime = synthesize_pool_harmonic_chime(64);
        let out = encode_outbound_voice_frame(500, 500, &chime);
        let mut wire = Vec::with_capacity(11 + chime.len());
        wire.push(0x01);
        wire.extend_from_slice(&1u16.to_le_bytes());
        wire.extend_from_slice(&out[1..]);
        let decoded = decode_inbound_voice_frame(&wire).expect("self-test decode");

        let mut prev = vec![0i32; POOL_N];
        let mut cur = vec![0i32; POOL_N];
        let mut next = vec![0i32; POOL_N];
        cur[60 * POOL_W + 100] = 22_000;
        step_pool_fdtd_i32(&mut prev, &mut cur, &mut next);

        println!(
            "{{\"ok\":true,\"protocol\":\"wss://ayeos.com/ws/pool\",\"fp_ops\":0,\"codec\":\"g711_ulaw_16khz\",\"outbound_frame_bytes\":{},\"decoded_samples\":{},\"energy_0_1000\":{},\"fdtd_neighbor_val\":{}}}",
            out.len(),
            decoded.pcm16.len(),
            decoded.energy,
            cur[60 * POOL_W + 101]
        );
        return;
    }

    if let Some(pos) = args.iter().position(|a| a == "--encode-wav") {
        let in_path = args.get(pos + 1).expect("missing <in.wav>");
        let out_path = args.get(pos + 2).expect("missing <out.ulaw>");
        let wav = fs::read(in_path).expect("read input wav");
        if wav.len() <= 44 {
            eprintln!("ayeos-pool: wav too short");
            std::process::exit(1);
        }
        let mut ulaw = Vec::with_capacity((wav.len() - 44) / 2);
        for pair in wav[44..].as_chunks::<2>().0 {
            let s = i16::from_le_bytes(*pair);
            ulaw.push(linear16_to_ulaw(s));
        }
        fs::write(out_path, &ulaw).expect("write ulaw");
        println!(
            "{{\"ok\":true,\"input_wav\":\"{}\",\"output_ulaw\":\"{}\",\"bytes\":{}}}",
            in_path,
            out_path,
            ulaw.len()
        );
        return;
    }

    if let Some(pos) = args.iter().position(|a| a == "--probe-status") {
        let state_path = args
            .get(pos + 1)
            .map(String::as_str)
            .unwrap_or("/Users/peterlodri/workspace/dyad-mapping/.ultramesh-mem/ayeos-pool-state.json");
        match fs::read_to_string(state_path) {
            Ok(txt) => println!("{txt}"),
            Err(e) => {
                eprintln!("ayeos-pool: could not read {state_path}: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    println!("ayeos-pool v0.4.0 (zero-float WavePool protocol tool)");
    println!("Usage:");
    println!("  ayeos-pool --self-test");
    println!("  ayeos-pool --encode-wav <in_16khz_pcm.wav> <out.ulaw>");
    println!("  ayeos-pool --probe-status [state.json]");
}
