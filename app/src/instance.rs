//! One running copy per user: a second launch asks the first to show its
//! window, then exits.
//!
//! On Windows, a per-data-folder named mutex (`CreateMutexW`) enforces single
//! instance atomically without a startup TOCTOU race. The mutex owner also
//! listens on a loopback port written to `<data>/instance.port` so a second
//! launch can ask it to focus its window.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const FILE: &str = "instance.port";
const MESSAGE: &[u8] = b"patchouli:show";

struct ListenerState {
    file: PathBuf,
    address: SocketAddr,
    stop: Arc<AtomicBool>,
}

static LISTENER: Mutex<Option<ListenerState>> = Mutex::new(None);
static INSTALLED: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
struct MutexHandle(windows::Win32::Foundation::HANDLE);

// SAFETY: Win32 mutex handles can be closed/released cleanly during shutdown;
// access is serialized behind `INSTANCE_MUTEX`.
#[cfg(windows)]
unsafe impl Send for MutexHandle {}

#[cfg(windows)]
static INSTANCE_MUTEX: Mutex<Option<MutexHandle>> = Mutex::new(None);

/// Whether this is an installed (not portable, not development) copy, which
/// has a Start menu entry that notifications can use.
pub fn installed() -> bool {
    INSTALLED.load(Ordering::Relaxed)
}

pub fn set_installed(installed: bool) {
    INSTALLED.store(installed, Ordering::Relaxed);
}

#[cfg(windows)]
fn mutex_name(data_dir: &Path) -> String {
    let canonical = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let key = canonical.to_string_lossy().to_ascii_lowercase();
    let hash = key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("Local\\Patchouli.Instance.{hash:016x}")
}

fn try_signal_port(data_dir: &Path) -> bool {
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
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    if stream.write_all(MESSAGE).is_err() {
        return false;
    }
    // The first instance answers with the same text, so an unrelated program
    // that happens to use the port doesn't count.
    let mut reply = [0u8; MESSAGE.len()];
    stream.read_exact(&mut reply).is_ok() && reply == MESSAGE
}

/// Acquires the single-instance lock, or tells a running instance to show
/// itself. Returns `true` if another instance is already running.
pub fn signal_existing(data_dir: &Path) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
        use windows::Win32::System::Threading::CreateMutexW;
        use windows::core::PCWSTR;

        let name = mutex_name(data_dir);
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        match unsafe { CreateMutexW(None, true, PCWSTR(wide.as_ptr())) } {
            Ok(handle) => {
                let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
                if already_exists {
                    let _ = unsafe { CloseHandle(handle) };
                    // The primary instance may still be finishing startup and
                    // binding its activation port; retry briefly.
                    for _ in 0..20 {
                        if try_signal_port(data_dir) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    true
                } else {
                    *INSTANCE_MUTEX.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(MutexHandle(handle));
                    false
                }
            }
            Err(_) => try_signal_port(data_dir),
        }
    }
    #[cfg(not(windows))]
    {
        try_signal_port(data_dir)
    }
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
    let stop = Arc::new(AtomicBool::new(false));
    *LISTENER.lock().unwrap_or_else(|e| e.into_inner()) = Some(ListenerState {
        file,
        address,
        stop: Arc::clone(&stop),
    });
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if stop.load(Ordering::Acquire) {
                break;
            }
            let mut stream = stream;
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
            let mut message = [0u8; MESSAGE.len()];
            if stream.read_exact(&mut message).is_ok() && message == MESSAGE {
                let _ = stream.write_all(MESSAGE);
                on_show();
            }
        }
    });
}

/// Stops listening, removes the port file and releases the single-instance
/// mutex before exiting or restarting.
pub fn release() {
    if let Some(state) = LISTENER.lock().unwrap_or_else(|e| e.into_inner()).take() {
        state.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect_timeout(&state.address, Duration::from_millis(100));
        let _ = std::fs::remove_file(&state.file);
    }
    #[cfg(windows)]
    if let Some(guard) = INSTANCE_MUTEX
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::ReleaseMutex;
        unsafe {
            let _ = ReleaseMutex(guard.0);
            let _ = CloseHandle(guard.0);
        }
    }
}
