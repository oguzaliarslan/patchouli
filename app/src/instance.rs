//! One running copy per user: a second launch asks the first to show its
//! window, then exits.
//!
//! The first instance listens on a loopback port and writes it to
//! `<data>/instance.port`. A new instance that can connect to that port sends
//! `show` and quits.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const FILE: &str = "instance.port";
const MESSAGE: &[u8] = b"patchouli:show";

static PORT_FILE: OnceLock<PathBuf> = OnceLock::new();
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// Whether this is an installed (not portable, not development) copy, which
/// has a Start menu entry that notifications can use.
pub fn installed() -> bool {
    INSTALLED.load(Ordering::Relaxed)
}

pub fn set_installed(installed: bool) {
    INSTALLED.store(installed, Ordering::Relaxed);
}

/// Tells a running instance to show itself. `true` if there was one.
pub fn signal_existing(data_dir: &Path) -> bool {
    let Some(port) = std::fs::read_to_string(data_dir.join(FILE))
        .ok()
        .and_then(|s| s.trim().parse::<u16>().ok())
    else {
        return false;
    };
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, Duration::from_millis(500)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    if stream.write_all(MESSAGE).is_err() {
        return false;
    }
    // The first instance answers with the same text, so an unrelated program
    // that happens to use the port doesn't count.
    let mut reply = [0u8; MESSAGE.len()];
    stream.read_exact(&mut reply).is_ok() && reply == MESSAGE
}

/// Listens for later launches; `on_show` runs for each one.
pub fn listen(data_dir: &Path, on_show: impl Fn() + Send + 'static) {
    let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) {
        Ok(listener) => listener,
        Err(e) => {
            log::warn!("Single instance: {e}");
            return;
        }
    };
    let Ok(address) = listener.local_addr() else {
        return;
    };
    let file = data_dir.join(FILE);
    if let Err(e) = std::fs::write(&file, address.port().to_string()) {
        log::warn!("Single instance: {e}");
    }
    let _ = PORT_FILE.set(file);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut message = [0u8; MESSAGE.len()];
            if stream.read_exact(&mut message).is_ok() && message == MESSAGE {
                let _ = stream.write_all(MESSAGE);
                on_show();
            }
        }
    });
}

/// Forgets the port before exiting, so the next launch doesn't wait on it.
pub fn release() {
    if let Some(file) = PORT_FILE.get() {
        let _ = std::fs::remove_file(file);
    }
}
