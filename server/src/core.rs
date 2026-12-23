//! Runs the plugins: which are on, when they scan, and what they found.
use crate::{util::*, Item, Plugin};
use serde_json::{json, Map, Value};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone, Default)]
struct State {
    data: Arc<Value>,
    error: Option<String>,
    /// when the last scan ended; 0: never
    at: f64,
    /// do not scan before this time
    hold: f64,
    busy: bool,
}

pub struct Core {
    plugins: Vec<Box<dyn Plugin>>,
    config: Value,
    state: Mutex<Vec<State>>,
    pub notices: Vec<String>,
}

/// What a plugin can use: its config, and the data of the other plugins.
pub struct Cx<'a> {
    core: &'a Core,
    id: &'static str,
}
impl Cx<'_> {
    /// A value from the plugin's own config section; null when it is not set.
    pub fn config(&self, key: &str) -> &Value {
        &self.core.config[self.id][key]
    }
    /// The last good data of a plugin; null when it is off or not loaded yet.
    pub fn data(&self, id: &str) -> Arc<Value> {
        self.core.find(id).map(|i| self.core.state()[i].data.clone()).unwrap_or_default()
    }
    /// The work items as they are now. Do not call this from `work`.
    pub fn items(&self) -> Vec<Item> {
        self.core.items()
    }
    /// The folders that hold the user's repositories.
    pub fn repo_folders(&self) -> Vec<String> {
        let l = strings(&self.core.config["core"]["repo_folders"]);
        if l.is_empty() { ["~/work", "~/code", "~/src", "~/dev", "~/projects", "~/repos"].map(String::from).into() } else { l }
    }
}

fn guard<T>(what: &str, f: impl FnOnce() -> Res<T>) -> Res<T> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Err(format!("{what} crashed; the server log has the details")))
}

impl Core {
    /// Turn on each plugin that is configured. A problem becomes a notice on the page, and the server still starts.
    pub fn new(all: Vec<Box<dyn Plugin>>, config: Res<Value>) -> Core {
        let mut notices = vec![];
        let config = config.unwrap_or_else(|e| {
            notices.push(format!("The config file has an error, so the defaults are in use. {e}"));
            json!({})
        });
        for k in config.as_object().into_iter().flat_map(|o| o.keys()) {
            if k != "core" && !all.iter().any(|p| p.id() == k) {
                notices.push(format!("The config has a section [{k}], but there is no plugin with that name."));
            }
        }
        let mut plugins: Vec<Box<dyn Plugin>> = vec![];
        for p in all {
            let (id, section) = (p.id(), &config[p.id()]);
            assert!(plugins.iter().all(|x| x.id() != id), "two plugins have the name {id}");
            if section["enabled"] == json!(false) {
                continue;
            }
            if let Err(e) = p.check(section) {
                if !section.is_null() {
                    notices.push(format!("{id} is off: {e}"));
                }
                continue;
            }
            if let Some(n) = p.needs().iter().find(|n| !plugins.iter().any(|x| x.id() == **n)) {
                notices.push(format!("{id} is off, because it needs {n}."));
                continue;
            }
            plugins.push(p);
        }
        let state = Mutex::new(vec![State::default(); plugins.len()]);
        Core { plugins, config, state, notices }
    }

    fn state(&self) -> MutexGuard<'_, Vec<State>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn find(&self, id: &str) -> Option<usize> {
        self.plugins.iter().position(|p| p.id() == id)
    }
    fn cx(&self, i: usize) -> Cx<'_> {
        Cx { core: self, id: self.plugins[i].id() }
    }

    /// Start each scan whose time has come. open: the page is open.
    pub fn kick(self: &Arc<Self>, open: bool) {
        let t = now();
        for i in self.due(open, t) {
            let me = self.clone();
            std::thread::spawn(move || me.refresh(i));
        }
    }
    /// Mark the scans that must start now as busy, and return them.
    fn due(&self, open: bool, t: f64) -> Vec<usize> {
        let mut s = self.state();
        let loaded: Vec<&str> = self.plugins.iter().zip(s.iter()).filter(|(p, x)| p.every().is_none() || x.at > 0.0).map(|(p, _)| p.id()).collect();
        let mut out = vec![];
        for (i, p) in self.plugins.iter().enumerate() {
            let Some(every) = p.every() else { continue };
            let Some(gap) = (if open { Some(every.open) } else { every.closed }) else { continue };
            let waits = p.needs().iter().chain(p.after()).any(|d| self.find(d).is_some() && !loaded.contains(d));
            if !s[i].busy && !waits && t - s[i].at >= gap as f64 && t >= s[i].hold {
                s[i].busy = true;
                out.push(i);
            }
        }
        out
    }
    fn refresh(&self, i: usize) {
        let r = guard("the scan", || self.plugins[i].scan(&self.cx(i)));
        let (t, mut s) = (now(), self.state());
        let s = &mut s[i];
        (s.at, s.busy, s.hold) = (t, false, 0.0);
        match r {
            Ok(d) => (s.data, s.error) = (Arc::new(d), None),
            Err(e) => {
                if e.contains("rate limit") {
                    s.hold = t + 300.0;
                }
                s.error = Some(cut(&e, 300));
            }
        }
    }
    pub fn all_scanned(&self) -> bool {
        self.plugins.iter().zip(self.state().iter()).all(|(p, s)| p.every().is_none() || s.at > 0.0)
    }

    /// Everything in progress. Items that need the user come first (a reason can put its item on top), then the busy ones, then the newest.
    pub fn items(&self) -> Vec<Item> {
        let mut items = vec![];
        for (i, p) in self.plugins.iter().enumerate() {
            if let Err(e) = guard("work", || Ok(p.work(&self.cx(i), &mut items))) {
                eprintln!("{}: {e}", p.id());
            }
            for r in items.iter_mut().flat_map(|i| &mut i.attn).filter(|r| r.source.is_empty()) {
                r.source = p.id().into();
            }
        }
        items.sort_by(|a, b| b.at.cmp(&a.at));
        items.sort_by_key(|i| (i.attn.is_empty(), !i.attn.iter().any(|r| r.first), !i.busy));
        items
    }

    pub fn action(&self, plugin: &str, name: &str, request: &Value) -> Res<Value> {
        let i = self.find(plugin).ok_or(UNKNOWN)?;
        guard("the action", || self.plugins[i].action(&self.cx(i), name, request))
    }

    /// For the page.
    pub fn snapshot(&self) -> Value {
        let items = self.items();
        let s = self.state();
        let plugins: Map<String, Value> = self.plugins.iter().zip(s.iter()).filter(|(p, _)| p.every().is_some())
            .map(|(p, s)| (p.id().to_string(), json!({"data": *s.data, "error": s.error, "at": s.at}))).collect();
        json!({"plugins": plugins, "items": items, "notices": self.notices, "generated": now()})
    }
    /// For the button app: the items that need the user, and which plugins have data.
    pub fn attention(&self) -> Value {
        let items: Vec<Item> = self.items().into_iter().filter(|i| !i.attn.is_empty()).collect();
        let s = self.state();
        let loaded: Vec<&str> = self.plugins.iter().zip(s.iter()).filter(|(_, s)| !s.data.is_null()).map(|(p, _)| p.id()).collect();
        json!({"loaded": loaded, "items": items})
    }
    pub fn scripts(&self) -> String {
        // Each plugin gets its own scope, so two plugins can use the same names.
        self.plugins.iter().filter(|p| !p.page().is_empty()).map(|p| format!("<script>(() => {{\n{}\n}})();</script>\n", p.page())).collect()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{Every, Reason};

    /// A core with one plugin's data already loaded, for the tests of the plugins.
    pub fn with_data(plugins: Vec<Box<dyn Plugin>>, config: Value, data: &[(&str, Value)]) -> Core {
        let c = Core::new(plugins, Ok(config));
        for (id, d) in data {
            let i = c.find(id).unwrap_or_else(|| panic!("{id} is off: {:?}", c.notices));
            (c.state()[i].data, c.state()[i].at) = (Arc::new(d.clone()), 1.0);
        }
        c
    }

    struct Fake(&'static str, fn() -> Res<Value>);
    impl Plugin for Fake {
        fn id(&self) -> &'static str { self.0 }
        fn needs(&self) -> &'static [&'static str] { if self.0 == "child" { &["good"] } else { &[] } }
        fn every(&self) -> Option<Every> { Some(Every { open: 5, closed: None }) }
        fn check(&self, c: &Value) -> Res<()> { if self.0 == "setup" && c["url"].is_null() { Err("set url".into()) } else { Ok(()) } }
        fn scan(&self, _: &Cx) -> Res<Value> { self.1() }
        fn work(&self, _: &Cx, items: &mut Vec<Item>) {
            if self.0 == "crash" { panic!("test") }
            items.push(Item { id: self.0.into(), attn: vec![Reason::default()], ..Default::default() });
        }
    }
    fn ok() -> Res<Value> { Ok(json!(1)) }

    #[test]
    fn one_bad_plugin_does_not_stop_the_others() {
        let c = Core::new(vec![Box::new(Fake("crash", || panic!("test"))), Box::new(Fake("fail", || Err("API rate limit".into()))), Box::new(Fake("good", ok))], Ok(json!({})));
        assert_eq!(c.due(true, 100.0), [0, 1, 2]);
        assert!(c.due(true, 100.0).is_empty(), "a busy scan must not start again");
        (0..3).for_each(|i| c.refresh(i));
        let s = c.snapshot();
        assert_eq!(s["plugins"]["good"]["data"], 1);
        assert_eq!(s["plugins"]["fail"]["error"], "API rate limit");
        assert!(st(&s["plugins"]["crash"], "error").contains("crashed"));
        assert_eq!(c.items().iter().map(|i| (i.id.as_str(), i.attn[0].source.as_str())).collect::<Vec<_>>(), [("fail", "fail"), ("good", "good")]);
        assert_eq!(c.due(true, now() + 10.0), [0, 2], "wait after a rate limit");
        assert!(c.due(false, now() + 10.0).is_empty(), "closed: None means no scan");
    }

    #[test]
    fn a_failed_scan_keeps_the_last_good_data() {
        let c = with_data(vec![Box::new(Fake("fail", || Err("down".into())))], json!({}), &[("fail", json!("old"))]);
        c.refresh(0);
        assert_eq!(c.snapshot()["plugins"]["fail"]["data"], "old");
    }

    #[test]
    fn a_plugin_waits_for_the_one_it_needs() {
        let c = Core::new(vec![Box::new(Fake("good", ok)), Box::new(Fake("child", ok))], Ok(json!({})));
        assert_eq!(c.due(true, 100.0), [0]);
        c.refresh(0);
        assert_eq!(c.due(true, 101.0), [1]);
    }

    #[test]
    fn config_problems_become_notices() {
        let all = || -> Vec<Box<dyn Plugin>> { vec![Box::new(Fake("good", ok)), Box::new(Fake("child", ok)), Box::new(Fake("setup", ok))] };
        let on = |c: &Core| c.plugins.iter().map(|p| p.id()).collect::<Vec<_>>();
        let c = Core::new(all(), Ok(json!({})));
        assert_eq!((on(&c), c.notices.len()), (vec!["good", "child"], 0), "no section: off with no notice");
        let c = Core::new(all(), Ok(json!({"good": {"enabled": false}, "setup": {}, "typo": {}})));
        assert!(on(&c).is_empty());
        assert_eq!(c.notices, ["The config has a section [typo], but there is no plugin with that name.", "child is off, because it needs good.", "setup is off: set url"]);
        let c = Core::new(all(), Err("line 3".into()));
        assert!(on(&c).len() == 2 && c.notices[0].contains("line 3"));
    }
}
