//! The HTTP side: the page, its data, and the actions. It listens on 127.0.0.1 only.
use crate::{util::*, Core, Plugin};
use serde_json::{json, Value};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;
use tiny_http::{Header, Method, Request, Response, Server};

struct Site {
    core: Arc<Core>,
    html: String,
    /// Changes with the page, so that an open page knows when to reload itself.
    version: String,
}
type Reply = (u16, &'static str, Vec<u8>);
fn reply(code: u16, v: Value) -> Reply {
    (code, "application/json", v.to_string().into_bytes())
}
fn header<'a>(r: &'a Request, name: &'static str) -> &'a str {
    r.headers().iter().find(|h| h.field.equiv(name)).map_or("", |h| h.value.as_str())
}

impl Site {
    fn new(core: Core) -> Site {
        let html = include_str!("../page/index.html").replace("<!--plugins-->", &core.scripts());
        let mut h = DefaultHasher::new();
        html.hash(&mut h);
        Site { core: Arc::new(core), version: format!("{:x}", h.finish()), html }
    }

    fn get(&self, path: &str) -> Reply {
        match path {
            "/" | "/index.html" => (200, "text/html; charset=utf-8", self.html.clone().into_bytes()),
            "/data.json" => {
                self.core.kick(true);
                let mut v = self.core.snapshot();
                v["page"] = json!(self.version);
                reply(200, v)
            }
            "/attention" => {
                self.core.kick(false);
                reply(200, self.core.attention())
            }
            _ => reply(404, json!({"error": "not found"})),
        }
    }

    /// POST /do/PLUGIN/ACTION
    fn post(&self, path: &str, r: &mut Request) -> Reply {
        // Only the page can call this: a browser sends a custom header cross-origin only after a CORS preflight,
        // which this server never answers, so another site cannot start an action. The Host check stops DNS rebinding.
        let host = header(r, "Host").split(':').next().unwrap_or("").to_string();
        if header(r, "X-Dashboard") != "1" || !["127.0.0.1", "localhost"].contains(&host.as_str()) {
            return reply(403, json!({"error": "forbidden"}));
        }
        let Some((plugin, action)) = path.strip_prefix("/do/").and_then(|p| p.split_once('/')) else {
            return reply(404, json!({"error": "not found"}));
        };
        let mut body = String::new();
        if r.as_reader().take(64 << 10).read_to_string(&mut body).is_err() {
            return reply(400, json!({"error": "the request is not text"}));
        }
        match parse(&body).and_then(|b| self.core.action(plugin, action, &b)) {
            Ok(v) => reply(200, v),
            Err(e) => reply(if e == UNKNOWN { 404 } else { 500 }, json!({"error": cut(&e, 300)})),
        }
    }

    fn handle(&self, mut r: Request) {
        let path = r.url().split('?').next().unwrap_or("").to_string();
        let (code, kind, body) = match r.method() {
            Method::Get | Method::Head => self.get(&path),
            Method::Post => self.post(&path, &mut r),
            _ => reply(405, json!({"error": "method not allowed"})),
        };
        let h = |k: &str, v: &str| Header::from_bytes(k, v).unwrap();
        // no-store: a cached old page does not match a new server
        let _ = r.respond(Response::from_data(body).with_status_code(code).with_header(h("Content-Type", kind)).with_header(h("Cache-Control", "no-store")));
    }
}

/// Serve the plugins on the port of the first argument (default 8765). This does not return.
pub fn run(plugins: Vec<Box<dyn Plugin>>) {
    let port: u16 = std::env::args().nth(1).map_or(8765, |p| p.parse().expect("usage: dev-dashboard-server [PORT]"));
    let core = Core::new(plugins, read_config());
    core.notices.iter().for_each(|n| eprintln!("{n}"));
    let server = Server::http(("127.0.0.1", port)).unwrap_or_else(|e| panic!("cannot listen on port {port}: {e}"));
    let site = Arc::new(Site::new(core));
    let first = site.core.clone();
    std::thread::spawn(move || {
        // Scan everything once at the start. Some plugins wait for others.
        while !first.all_scanned() {
            first.kick(true);
            std::thread::sleep(Duration::from_millis(300));
        }
    });
    loop {
        match server.recv() {
            Ok(r) => {
                let site = site.clone();
                std::thread::spawn(move || site.handle(r));
            }
            Err(e) => eprintln!("accept: {e}"),
        }
    }
}

fn read_config() -> Res<Value> {
    let path = config_dir().join("config.toml");
    match std::fs::read_to_string(&path) {
        Ok(s) => toml::from_str(&s).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}
