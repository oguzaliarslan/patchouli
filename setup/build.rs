//! Picks up the NSIS installer to embed and the app version.
//!
//! The release script sets:
//!   PATCHOULI_NSIS_SETUP     path to the Tauri-built NSIS `*-setup.exe`
//!   PATCHOULI_PAYLOAD_BYTES  bytes the install writes (for the progress bar)
//! Without them (e.g. `cargo check --workspace`) an empty payload is embedded
//! and the window shows a "development build" notice instead of installing.

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=PATCHOULI_NSIS_SETUP");
    println!("cargo:rerun-if-env-changed=PATCHOULI_PAYLOAD_BYTES");
    println!("cargo:rerun-if-changed=../src-tauri/tauri.conf.json");

    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let payload = match env::var("PATCHOULI_NSIS_SETUP") {
        Ok(path) if !path.is_empty() => {
            let path = PathBuf::from(path);
            assert!(path.is_file(), "PATCHOULI_NSIS_SETUP does not exist: {}", path.display());
            println!("cargo:rerun-if-changed={}", path.display());
            path
        }
        _ => {
            let empty = out.join("empty-payload.bin");
            fs::write(&empty, []).unwrap();
            empty
        }
    };
    println!("cargo:rustc-env=PATCHOULI_PAYLOAD={}", payload.display());

    let bytes = env::var("PATCHOULI_PAYLOAD_BYTES").unwrap_or_else(|_| "0".into());
    let bytes: u64 = bytes.trim().parse().expect("PATCHOULI_PAYLOAD_BYTES must be a number");
    println!("cargo:rustc-env=PATCHOULI_PAYLOAD_BYTES={bytes}");

    // Version and product name come from the app's own Tauri config.
    let conf = fs::read_to_string("../src-tauri/tauri.conf.json").unwrap();
    let conf: serde_json::Value = serde_json::from_str(&conf).unwrap();
    println!("cargo:rustc-env=PATCHOULI_VERSION={}", conf["version"].as_str().unwrap());
    println!("cargo:rustc-env=PATCHOULI_PRODUCT={}", conf["productName"].as_str().unwrap());

    tauri_build::build();
}
