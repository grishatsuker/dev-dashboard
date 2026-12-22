//! Terminals inside the page, drawn by ttyd.
use crate::util::*;
use std::net::{SocketAddr, TcpStream};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

pub fn answers(port: u16) -> bool {
    TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(300)).is_ok()
}
pub fn free_port(start: u16) -> Res<u16> {
    (start..start + 100).find(|p| !answers(*p)).ok_or_else(|| format!("no free local port from {start} to {}", start + 99))
}

/// Run a shell script in a terminal. Give the URL to `dash.terminal` on the page. The script stops when the terminal closes.
/// name: a file name for the script; the next terminal with this name replaces it.
pub fn open(name: &str, script: &str) -> Res<String> {
    let path = state_dir()?.join(name);
    write_file(&path, script.as_bytes(), 0o700)?;
    serve(&path)
}

/// Serve a script as a terminal web page on 127.0.0.1 and return its URL. The random path is the password.
/// ttyd starts the script when the page connects, and exits when that page goes away.
fn serve(script: &Path) -> Res<String> {
    let (port, token) = (free_port(7681)?, random_token()?);
    let mut cmd = Command::new("ttyd");
    cmd.args(["-p", &port.to_string(), "-i", "127.0.0.1", "-b", &format!("/{token}"), "-W", "-O", "-o"])
        .args(["-t", "fontSize=12", "-t", "disableLeaveAlert=true", "sh", &script.to_string_lossy()])
        .env("LANG", "en_US.UTF-8")
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // SAFETY: setsid is async-signal-safe. In a new session, a server restart does not kill open terminals.
    unsafe { cmd.pre_exec(|| if libc::setsid() < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }) };
    let mut p = cmd.spawn().map_err(|e| format!("ttyd did not start ({e}). Install it: brew install ttyd"))?;
    for _ in 0..50 {
        if answers(port) {
            std::thread::spawn(move || {
                // After 60 s with no page connected, no script runs: do not leave the port open.
                std::thread::sleep(Duration::from_secs(60));
                let pid = p.id().to_string();
                let idle = || Command::new("pgrep").args(["-P", &pid]).stdout(Stdio::null()).status().is_ok_and(|s| !s.success());
                if matches!(p.try_wait(), Ok(None)) && idle() {
                    let _ = p.kill();
                }
                let _ = p.wait();
            });
            return Ok(format!("http://127.0.0.1:{port}/{token}/"));
        }
        if !matches!(p.try_wait(), Ok(None)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = p.kill();
    let _ = p.wait();
    Err("ttyd did not start".into())
}
