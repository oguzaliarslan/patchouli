//! Picks up the NSIS installer to embed.
//!
//! The release script sets:
//!   PATCHOULI_NSIS_SETUP     path to the NSIS `*-setup.exe` (cargo-packager)
//!   PATCHOULI_PAYLOAD_BYTES  bytes the install writes (for the progress bar)
//! Without them (e.g. `cargo check --workspace`) an empty payload is embedded
//! and the window shows a "development build" notice instead of installing.
//! The version is the workspace's, which the app shares.

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=PATCHOULI_NSIS_SETUP");
    println!("cargo:rerun-if-env-changed=PATCHOULI_PAYLOAD_BYTES");

    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let payload = match env::var("PATCHOULI_NSIS_SETUP") {
        Ok(path) if !path.is_empty() => {
            let path = PathBuf::from(path);
            assert!(
                path.is_file(),
                "PATCHOULI_NSIS_SETUP does not exist: {}",
                path.display()
            );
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
    let bytes: u64 = bytes
        .trim()
        .parse()
        .expect("PATCHOULI_PAYLOAD_BYTES must be a number");
    println!("cargo:rustc-env=PATCHOULI_PAYLOAD_BYTES={bytes}");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=../app/icons/icon.ico");
        embed_resource::compile("setup.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
}
