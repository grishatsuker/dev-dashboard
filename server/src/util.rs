//! Small helpers: run a command, call an HTTP API, compile a regex once.
use base64::prelude::*;
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

pub type Res<T> = Result<T, String>;
/// An action returns this error for an ID that it does not know. The page gets status 404.
pub const UNKNOWN: &str = "unknown item; reload the page";
pub static HOME: LazyLock<String> = LazyLock::new(|| std::env::var("HOME").expect("HOME is not set"));

/// A regex that compiles once.
#[macro_export]
macro_rules! re {
    ($s:expr) => {{
        static R: std::sync::LazyLock<$crate::regex::Regex> = std::sync::LazyLock::new(|| $crate::regex::Regex::new($s).unwrap());
        &*R
    }};
}

pub fn home(p: &str) -> PathBuf {
    PathBuf::from(&*HOME).join(p)
}
/// Expand a leading ~/.
pub fn expand(p: &str) -> PathBuf {
    p.strip_prefix("~/").map_or_else(|| PathBuf::from(p), home)
}
fn dir(var: &str, default: &str) -> PathBuf {
    std::env::var_os(var).map_or_else(|| home(default), PathBuf::from)
}
/// The folder of config.toml.
pub fn config_dir() -> PathBuf {
    dir("DEV_DASHBOARD_CONFIG", ".config/dev-dashboard")
}
/// Files that the dashboard writes. Only the user can read this folder.
pub fn state_dir() -> Res<PathBuf> {
    let d = dir("DEV_DASHBOARD_STATE", ".local/state/dev-dashboard");
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    Ok(d)
}
/// Write a file with these permissions, also when it exists.
pub fn write_file(path: &Path, data: &[u8], mode: u32) -> Res<()> {
    let run = || {
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(mode).open(path)?;
        f.set_permissions(std::fs::Permissions::from_mode(mode))?;
        f.write_all(data)
    };
    run().map_err(|e| format!("{}: {e}", path.display()))
}
pub fn random_token() -> Res<String> {
    let mut b = [0u8; 24];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).map_err(|e| e.to_string())?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(b))
}
pub fn mtime(p: &Path) -> f64 {
    p.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64())
}
const PATH_CHARS: &AsciiSet = &NON_ALPHANUMERIC.remove(b'/').remove(b'-').remove(b'_').remove(b'.').remove(b'~');
/// Percent-encode for a URL path or query value.
pub fn enc(s: &str) -> String {
    utf8_percent_encode(s, PATH_CHARS).to_string()
}
/// Ticket keys such as ABC-123 in a text, sorted, each once.
pub fn keys_in(s: &str) -> BTreeSet<String> {
    re!(r"\b[A-Z][A-Z0-9]+-\d+\b").find_iter(&s.to_uppercase()).map(|m| m.as_str().to_string()).collect()
}
/// The Authorization header for a user whose password or token is in the macOS Keychain.
pub fn keychain_auth(service: &str, user: &str) -> Res<String> {
    let token = sh(&["security", "find-generic-password", "-s", service, "-a", user, "-w"], 30)
        .map_err(|e| format!("Keychain entry {service} for {user}: {e}"))?;
    Ok(format!("Basic {}", BASE64_STANDARD.encode(format!("{user}:{}", token.trim()))))
}
pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64()
}
pub fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
/// A string field, or "" when it is missing or null.
pub fn st<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
pub fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], |a| a.as_slice())
}
/// The strings in a list.
pub fn strings(v: &Value) -> Vec<String> {
    list(v).iter().filter_map(|x| x.as_str().map(String::from)).collect()
}
pub fn parse(s: &str) -> Res<Value> {
    serde_json::from_str(s).map_err(|e| format!("bad JSON: {e}"))
}

/// Put a text on the clipboard. The page cannot do that after it waited for the server.
pub fn copy(text: &str) -> Res<()> {
    let run = || {
        let mut p = Command::new("pbcopy").env("LC_ALL", "en_US.UTF-8").stdin(Stdio::piped()).spawn()?;
        p.stdin.take().unwrap().write_all(text.as_bytes())?; // the pipe closes here, so pbcopy ends
        p.wait()
    };
    run().map_err(|e: std::io::Error| format!("pbcopy: {e}")).and_then(|s| if s.success() { Ok(()) } else { Err("pbcopy failed".into()) })
}

/// Run a command and return its stdout. An exit code or a timeout is an error with the command's own message.
pub fn sh(argv: &[&str], timeout: u64) -> Res<String> {
    let mut c = Command::new(argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{}: {e}", argv[0]))?;
    // Read both pipes on threads: a full pipe would block the command.
    let read = |mut r: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = r.read_to_end(&mut b);
            String::from_utf8_lossy(&b).into_owned()
        })
    };
    let (out, err) = (read(Box::new(c.stdout.take().unwrap())), read(Box::new(c.stderr.take().unwrap())));
    let end = Instant::now() + Duration::from_secs(timeout);
    let status = loop {
        match c.try_wait().map_err(|e| e.to_string())? {
            Some(s) => break s,
            None if Instant::now() > end => {
                let _ = c.kill();
                let _ = c.wait();
                return Err(format!("{} did not finish in {timeout} s", argv[0]));
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if !status.success() {
        let m = if err.trim().is_empty() { &out } else { &err };
        return Err(cut(m.trim(), 300));
    }
    Ok(out)
}

/// verify = false accepts any certificate: only for a lab server with a self-signed one.
pub fn agent(verify: bool) -> ureq::Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .disable_verification(!verify)
        .build();
    ureq::Agent::config_builder().tls_config(tls).build().new_agent()
}
pub static WEB: LazyLock<ureq::Agent> = LazyLock::new(|| agent(true));

pub fn get(a: &ureq::Agent, url: &str, header: Option<(&str, &str)>, timeout: u64) -> Res<Value> {
    let mut r = a.get(url).config().timeout_global(Some(Duration::from_secs(timeout))).build().header("Accept", "application/json");
    if let Some((k, v)) = header {
        r = r.header(k, v);
    }
    let mut r = r.call().map_err(|e| e.to_string())?;
    let body = r.body_mut().with_config().limit(256 << 20).read_to_string().map_err(|e| e.to_string())?;
    parse(&body)
}
