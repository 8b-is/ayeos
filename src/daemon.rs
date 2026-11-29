#![deny(clippy::float_arithmetic)]

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;

use ayeos::{
    genesis, genesis_node, seed_hash_hex, MemnetAddress, MemnetCapsule, MemnetNode, TernaryMatrix,
    LINOSV_SEED,
};

const MAX_ACTIVE_CONNS: usize = 32;

/// A named ternary matrix loaded from a capsule.
#[derive(Clone)]
struct NamedMatrix {
    name: String,
    matrix: TernaryMatrix,
}

struct ConnGuard(Arc<AtomicUsize>);
impl Drop for ConnGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn format_bps_pct(bps: u64) -> String {
    format!("{}.{:02}%", bps / 100, bps % 100)
}

fn main() {
    let hash = seed_hash_hex();
    let short_hash = &hash[..16];

    println!("ayeOS daemon v0.4.0 — zero-float ternary matrix inference node");
    println!("seed: LINOSV");
    println!("hash: {}...", short_hash);
    println!();

    let genesis_m = genesis(256, 64);
    let ratio = genesis_m.compression_ratio_pq();
    println!(
        "genesis matrix: {}x{}, {} groups, {}x ({}/{}) compression, {} sparsity",
        genesis_m.dim,
        genesis_m.dim,
        genesis_m.dim * genesis_m.dim / genesis_m.group_size,
        ratio.format_2dp(),
        ratio.p,
        ratio.q,
        format_bps_pct(genesis_m.sparsity_bps()),
    );
    println!();

    let store: Arc<RwLock<Vec<NamedMatrix>>> = Arc::new(RwLock::new(vec![NamedMatrix {
        name: "genesis".into(),
        matrix: genesis_m,
    }]));

    let node = Arc::new(genesis_node("127.0.0.1", 9876));
    println!(
        "MEMNET node: {}:{} ({})",
        node.host, node.port, node.address.role
    );
    println!();

    // AyeFire covenant — ayeosd serves MEMNET on a 0600 local UNIX socket, no default IP listener.
    let sock_path = std::env::var("AYEOSD_SOCK").unwrap_or_else(|_| "/tmp/ayeosd.sock".to_string());
    if let Err(e) = remove_stale_socket(&sock_path) {
        eprintln!("ayeosd: failed to prepare unix socket {sock_path}: {e}");
        std::process::exit(1);
    }
    let unix_listener = match UnixListener::bind(&sock_path) {
        Ok(l) => {
            if let Err(e) = std::fs::set_permissions(&sock_path, std::fs::Permissions::from_mode(0o600)) {
                eprintln!("ayeosd: warning: chmod 0600 {sock_path} failed: {e}");
            }
            l
        }
        Err(e) => {
            eprintln!("ayeosd: failed to bind unix socket {sock_path}: {e}");
            std::process::exit(1);
        }
    };
    println!("MEMNET listening on unix:{sock_path} (mode 0600, AyeFire covenant)");
    println!("commands: matrix, capsule [name], list, load <path>, stats, seed, help, quit");
    println!();

    let active_conns = Arc::new(AtomicUsize::new(0));

    // Legacy IP listener is opt-in: AYEOSD_TCP=<port> (binds 127.0.0.1 by default; AYEOSD_TCP_BIND overrides).
    if let Ok(port_str) = std::env::var("AYEOSD_TCP") {
        match port_str.parse::<u16>() {
            Ok(port) => {
                let bind_host =
                    std::env::var("AYEOSD_TCP_BIND").unwrap_or_else(|_| "127.0.0.1".to_string());
                let listener = bind_tcp(&bind_host, port);
                println!("MEMNET listening on {bind_host}:{port} (AYEOSD_TCP, bounded={MAX_ACTIVE_CONNS})");
                println!();
                let store_clone = Arc::clone(&store);
                let node_clone = Arc::clone(&node);
                let conns_clone = Arc::clone(&active_conns);
                thread::spawn(move || {
                    for stream in listener.incoming().flatten() {
                        if conns_clone.load(Ordering::Acquire) >= MAX_ACTIVE_CONNS {
                            drop(stream);
                            continue;
                        }
                        conns_clone.fetch_add(1, Ordering::AcqRel);
                        let s = Arc::clone(&store_clone);
                        let n = Arc::clone(&node_clone);
                        let g = ConnGuard(Arc::clone(&conns_clone));
                        thread::spawn(move || {
                            let _guard = g;
                            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                            let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(5)));
                            handle_memnet(stream, &s, &n);
                        });
                    }
                });
            }
            Err(_) => eprintln!("ayeosd: AYEOSD_TCP must be a port number, got {port_str:?}"),
        }
    }

    let store_clone = Arc::clone(&store);
    let node_clone = Arc::clone(&node);
    let conns_clone = Arc::clone(&active_conns);
    thread::spawn(move || {
        for stream in unix_listener.incoming().flatten() {
            if conns_clone.load(Ordering::Acquire) >= MAX_ACTIVE_CONNS {
                drop(stream);
                continue;
            }
            conns_clone.fetch_add(1, Ordering::AcqRel);
            let s = Arc::clone(&store_clone);
            let n = Arc::clone(&node_clone);
            let g = ConnGuard(Arc::clone(&conns_clone));
            thread::spawn(move || {
                let _guard = g;
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(5)));
                handle_memnet(stream, &s, &n);
            });
        }
    });

    let stdin = BufReader::new(std::io::stdin());
    for line in stdin.lines().map_while(Result::ok) {
        let trimmed = line.trim().to_string();
        let parts: Vec<&str> = trimmed.splitn(3, ' ').collect();
        let cmd = parts[0];
        let arg = parts.get(1).copied().unwrap_or("");

        match cmd {
            "matrix" => {
                let store = store.read().unwrap();
                if let Some(nm) = store.first() {
                    print_matrix_stats(&nm.matrix);
                }
            }
            "capsule" => {
                let store = store.read().unwrap();
                let target = if arg.is_empty() { "genesis" } else { arg };
                if let Some(nm) = store.iter().find(|m| m.name == target) {
                    print_capsule(&nm.matrix, &node, &nm.name);
                } else {
                    println!("no capsule named '{target}' — try 'list'");
                }
            }
            "load" => {
                if arg.is_empty() {
                    println!("usage: load <path> [name]");
                } else {
                    let path = arg;
                    let name = parts.get(2).copied().unwrap_or(
                        std::path::Path::new(path)
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("unnamed"),
                    );
                    const MAX_CAPSULE_JSON_BYTES: u64 = 64 * 1024 * 1024;
                    match std::fs::metadata(path) {
                        Ok(meta) if meta.len() > MAX_CAPSULE_JSON_BYTES => {
                            println!("load refused (AYE-AUDIT-15): file exceeds 64 MiB safety cap");
                        }
                        Ok(_) => match std::fs::read_to_string(path) {
                            Ok(json_str) => match TernaryMatrix::from_capsule_json(&json_str) {
                                Ok(mat) => {
                                    let mut store = store.write().unwrap();
                                    if let Some(existing) = store.iter_mut().find(|m| m.name == name) {
                                        existing.matrix = mat;
                                        existing.name = name.to_string();
                                        println!("replaced capsule '{name}'");
                                    } else {
                                        store.push(NamedMatrix {
                                            name: name.to_string(),
                                            matrix: mat,
                                        });
                                        println!("loaded capsule '{name}'");
                                    }
                                }
                                Err(e) => println!("load failed: {e}"),
                            },
                            Err(e) => println!("read error: {e}"),
                        },
                        Err(e) => println!("stat error: {e}"),
                    }
                }
            }
            "list" => {
                let store = store.read().unwrap();
                println!("loaded capsules ({}):", store.len());
                for (i, nm) in store.iter().enumerate() {
                    let m = &nm.matrix;
                    let ratio = m.compression_ratio_pq();
                    println!(
                        "  [{i}] {}: {}x{}, {} groups, {}x ({}/{}), {} sparsity",
                        nm.name,
                        m.dim,
                        m.dim,
                        m.dim * m.dim / m.group_size,
                        ratio.format_2dp(),
                        ratio.p,
                        ratio.q,
                        format_bps_pct(m.sparsity_bps()),
                    );
                }
            }
            "stats" => {
                let store = store.read().unwrap();
                let nm = store.first().unwrap();
                print_stats(&nm.matrix);
            }
            "seed" => println!("{}", LINOSV_SEED),
            "help" => print_help(),
            "quit" | "exit" => break,
            "" => {}
            cmd => println!("unknown: {cmd}"),
        }
    }
    loop {
        thread::park();
    }
}

/// Remove only a refused stream socket; preserve other paths and connection errors.
fn remove_stale_socket(path: &str) -> io::Result<()> {
    let original = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if !original.file_type().is_socket() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "refusing to replace a non-socket path (including symlinks)",
        ));
    }
    match UnixStream::connect(path) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            "another daemon is already listening",
        )),
        Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
            let current = match std::fs::symlink_metadata(path) {
                Ok(metadata) => metadata,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(e),
            };
            if !current.file_type().is_socket()
                || (current.dev(), current.ino()) != (original.dev(), original.ino())
            {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "socket path changed during stale-socket check",
                ));
            }
            std::fs::remove_file(path)
        }
        Err(e) => Err(e),
    }
}

/// Optional IP listener (AYEOSD_TCP=<port>) — loopback by default, reuse-address.
fn bind_tcp(bind_host: &str, port: u16) -> TcpListener {
    let addr: std::net::SocketAddr = format!("{bind_host}:{port}").parse().expect("bad addr");
    let socket = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::STREAM,
        Some(socket2::Protocol::TCP),
    )
    .expect("socket creation failed");
    socket.set_reuse_address(true).expect("set_reuse_address");
    socket.set_nonblocking(true).ok();
    socket
        .bind(&addr.into())
        .expect("Failed to bind MEMNET port");
    socket.listen(128).expect("Failed to listen on MEMNET port");
    socket.set_nonblocking(false).ok();
    TcpListener::from(socket)
}

fn print_matrix_stats(m: &TernaryMatrix) {
    let ratio = m.compression_ratio_pq();
    println!("dim: {}x{}", m.dim, m.dim);
    println!("group_size: {}", m.group_size);
    println!(
        "weights: {} q16 ({} bytes)",
        m.weights_q16.len(),
        m.weights_q16.len() * 4
    );
    println!(
        "codes:   {} packed bytes ({} uint32 words)",
        m.codes.len(),
        m.codes.len() / 4
    );
    println!(
        "scales:  {} q16 ({} bytes)",
        m.scales_q16.len(),
        m.scales_q16.len() * 4
    );
    println!("ratio:   {}x ({}/{})", ratio.format_2dp(), ratio.p, ratio.q);
    println!("sparsity: {}", format_bps_pct(m.sparsity_bps()));
    println!("seed: {}", m.seed_hash);
}

fn print_capsule(m: &TernaryMatrix, _node: &MemnetNode, name: &str) {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let capsule = MemnetCapsule {
        capsule_id: format!("{}-{}", name, m.seed_hash),
        address: MemnetAddress {
            geo: None,
            role: "matrix.ternary".into(),
            tags: vec![name.into(), "ternary".into(), "ayeos".into()],
            vector_hash: None,
        },
        payload_type: "ternary_matrix".into(),
        payload_b64: STANDARD.encode(&m.codes),
        relevance_q10: 1024,
        timestamp: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    };
    println!("{}", serde_json::to_string_pretty(&capsule).unwrap());
}

fn print_stats(m: &TernaryMatrix) {
    println!("ayeOS v0.4.0 (zero-float)");
    print_matrix_stats(m);
    println!();
    println!("architecture:");
    println!("  CPU (hearth):  kernel8 — Rust bare-metal kernel, cooperative async executor");
    println!("  GPU (brain):   MLX-QUANT — ternary Metal kernels, 12.80x compression");
    println!("  COORD:         vaked — capability-graph language, flake-native");
    println!("  MESH:          MEMNET — contextual routing, intent-based resolution");
    println!("  CAPSULES:      Hot-load trained ternary models via 'load <path>'");
}

fn print_help() {
    println!("ayeOS daemon commands:");
    println!("  matrix          - show genesis matrix stats");
    println!("  capsule [name]  - show MEMNET capsule JSON for named matrix");
    println!("  list            - list all loaded capsules");
    println!("  load <path> [n] - load a trained quantal capsule JSON");
    println!("  stats           - show full system stats");
    println!("  seed            - print the LINOSV seed text");
    println!("  help            - this message");
    println!("  quit            - shutdown");
}

fn handle_memnet<S: Read + Write>(
    mut stream: S,
    store: &Arc<RwLock<Vec<NamedMatrix>>>,
    node: &MemnetNode,
) {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let mut buf = [0u8; 1024];
    if let Ok(n) = stream.read(&mut buf) {
        let request = String::from_utf8_lossy(&buf[..n]);
        let trimmed = request.trim();
        let parts: Vec<&str> = trimmed.splitn(2, ' ').collect();
        let cmd = parts[0];
        let arg = parts.get(1).copied().unwrap_or("");

        let response = match (cmd, arg) {
            ("capsule", name) if !name.is_empty() => {
                let s = store.read().unwrap();
                if let Some(nm) = s.iter().find(|m| m.name == name) {
                    let capsule = MemnetCapsule {
                        capsule_id: format!("{}-{}", nm.name, nm.matrix.seed_hash),
                        address: node.address.clone(),
                        payload_type: "ternary_matrix".into(),
                        payload_b64: STANDARD.encode(&nm.matrix.codes),
                        relevance_q10: 1024,
                        timestamp: std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap()
                            .as_secs(),
                    };
                    serde_json::to_string(&capsule).unwrap()
                } else {
                    serde_json::json!({ "error": format!("no capsule '{name}'") }).to_string()
                }
            }
            ("capsule", _) | ("get matrix", _) => {
                let s = store.read().unwrap();
                if let Some(nm) = s.first() {
                    let capsule = MemnetCapsule {
                        capsule_id: format!("{}-{}", nm.name, nm.matrix.seed_hash),
                        address: node.address.clone(),
                        payload_type: "ternary_matrix".into(),
                        payload_b64: STANDARD.encode(&nm.matrix.codes),
                        relevance_q10: 1024,
                        timestamp: std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap()
                            .as_secs(),
                    };
                    serde_json::to_string(&capsule).unwrap()
                } else {
                    r#"{"error":"no matrices loaded"}"#.into()
                }
            }
            ("list", _) => {
                let s = store.read().unwrap();
                let names: Vec<String> = s.iter().map(|nm| nm.name.clone()).collect();
                serde_json::json!({ "capsules": names }).to_string()
            }
            ("ping", _) => "pong".into(),
            ("matvec", dim_str) => {
                let s = store.read().unwrap();
                let dim = dim_str.parse::<usize>().unwrap_or(256);
                if let Some(nm) = s.first() {
                    let m = &nm.matrix;
                    let x_q16 = vec![65_536i32; dim.min(m.dim)];
                    let y_q16 = ayeos::ternary_matvec_auto(
                        &x_q16,
                        &m.codes,
                        &m.scales_q16,
                        m.dim,
                        m.group_size,
                    );
                    let top5_q16: Vec<i32> = y_q16.iter().take(5).copied().collect();
                    serde_json::json!({
                        "matrix": nm.name,
                        "dim": m.dim,
                        "input_dim": x_q16.len(),
                        "output_dim": y_q16.len(),
                        "scale_q": 65536,
                        "top5_q16": top5_q16,
                    })
                    .to_string()
                } else {
                    r#"{"error":"no matrices loaded"}"#.into()
                }
            }
            ("metal", dim_str) => {
                let s = store.read().unwrap();
                let dim = dim_str.parse::<usize>().unwrap_or(256);
                if let Some(nm) = s.first() {
                    let m = &nm.matrix;
                    let x_q16 = vec![65_536i32; dim.min(m.dim)];
                    match ayeos::ternary_matvec_metal(
                        &x_q16,
                        &m.codes,
                        &m.scales_q16,
                        m.dim,
                        m.group_size,
                    ) {
                        Some(y_q16) => {
                            let top5_q16: Vec<i32> = y_q16.iter().take(5).copied().collect();
                            serde_json::json!({
                                "matrix": nm.name,
                                "dim": m.dim,
                                "backend": "metal",
                                "scale_q": 65536,
                                "top5_q16": top5_q16,
                            })
                            .to_string()
                        }
                        None => {
                            r#"{"error":"Metal unavailable — install MLX: pip install mlx"}"#.into()
                        }
                    }
                } else {
                    r#"{"error":"no matrices loaded"}"#.into()
                }
            }
            ("stats", _) => serde_json::to_string(&node.address).unwrap(),
            _ => serde_json::json!({ "error": format!("unknown: {cmd}") }).to_string(),
        };
        let _ = stream.write_all(response.as_bytes());
    }
}
