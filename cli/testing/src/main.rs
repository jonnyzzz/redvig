//! The test-only fake core (specs/distribution/test-strategy.md, Layer 4):
//! a binary that stands in for the real redvig core in the Windows script
//! lanes. It prints one line per argument it receives and one line per
//! REDVIG_ environment variable it sees (deliberately REDVIG_-only: the lane
//! logs the output, so the host machine's other variables never reach it),
//! sleeps when REDVIG_FAKE_CORE_SLEEP_MS is set, records its start in the
//! file named by REDVIG_FAKE_CORE_STARTED_MARKER, and exits with the code in
//! REDVIG_FAKE_CORE_EXIT.
//!
//! The whole binary is test-only: no release target builds it and nothing in
//! the release path imports it.

use std::env;
use std::process::exit;

fn main() {
    let sleep_ms: u64 = option_value("REDVIG_FAKE_CORE_SLEEP_MS")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let exit_code: u8 = option_value("REDVIG_FAKE_CORE_EXIT")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);

    let args: Vec<String> = env::args().skip(1).collect();
    println!("ARGS: {}", args.len());
    for (i, arg) in args.iter().enumerate() {
        println!("ARG {i}: {arg}");
    }
    for (name, value) in env::vars() {
        if name.starts_with("REDVIG_") {
            println!("ENV {name}: {value}");
        }
    }

    if let Some(marker) = option_value("REDVIG_FAKE_CORE_STARTED_MARKER") {
        if let Some(parent) = std::path::Path::new(&marker).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(&marker, b"") {
            eprintln!("fake_core: could not create the started marker {}: {e}", marker);
        }
    }

    if sleep_ms > 0 {
        std::thread::sleep(std::time::Duration::from_millis(sleep_ms));
    }

    exit(exit_code as i32);
}

fn option_value(name: &str) -> Option<String> {
    let value = env::var(name).ok()?;
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}
