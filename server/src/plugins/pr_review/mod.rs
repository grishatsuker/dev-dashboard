//! A button on each PR that waits for my review: it opens a Delta thread on the PR's code, with the request typed in.
//! Config: prompt, the text of the request. {url} is the PR's address.
use crate::{delta, plugins::delta_threads::threads, util::*, Cx, Plugin};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Mutex;

pub struct PrReview;

const PROMPT: &str = "Review this pull request: {url}\nDo not push, and do not post on GitHub. \
First explain to me what it changes and why. Then list the problems that you find, the most serious first, with file and line.";
/// A double click must not make two threads.
static ONE: Mutex<()> = Mutex::new(());

/// PR url -> its review thread
fn reviews() -> Value {
    let read = || parse(&std::fs::read_to_string(state_dir().ok()?.join("reviews.json")).ok()?).ok();
    read().filter(Value::is_object).unwrap_or(json!({}))
}

/// The answer has "confirm" when the user must agree first.
fn review(cx: &Cx, p: &Value, confirmed: bool) -> Res<Value> {
    let url = st(p, "url");
    let live: HashSet<String> = list(&threads()?).iter().map(|t| st(t, "id").to_string()).collect();
    let mut done = reviews();
    if let Some(old) = done[url].as_str().filter(|t| live.contains(*t)) {
        delta::open_thread(old)?;
        return Ok(json!({"thread": old, "existing": true}));
    }
    let title = format!("Review {} PR #{}: {}", st(p, "repo"), p["number"], st(p, "title"));
    let prompt = cx.config("prompt").as_str().unwrap_or(PROMPT).replace("{url}", url);
    let made = delta::thread_on_pr(cx, p, &title, &prompt, confirmed)?;
    let Some(id) = made["thread"].as_str() else { return Ok(made) };
    done[url] = json!(id);
    let (dir, text) = (state_dir()?, format!("{done:#}"));
    write_file(&dir.join("reviews.json.tmp"), text.as_bytes(), 0o600)?;
    std::fs::rename(dir.join("reviews.json.tmp"), dir.join("reviews.json")).map_err(|e| format!("reviews.json: {e}"))?;
    delta::open_thread(id)?;
    Ok(made)
}

impl Plugin for PrReview {
    fn id(&self) -> &'static str {
        "pr-review"
    }
    fn needs(&self) -> &'static [&'static str] {
        &["delta-threads", "github"]
    }
    fn action(&self, cx: &Cx, name: &str, request: &Value) -> Res<Value> {
        let prs = cx.data("github");
        let p = list(&prs["all"]).iter().find(|p| st(p, "url") == st(request, "id") && p["review"] == json!(true));
        let (Some(p), "start") = (p, name) else { return Err(UNKNOWN.into()) };
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        review(cx, p, request["confirmed"] == json!(true))
    }
    fn page(&self) -> &'static str {
        include_str!("page.js")
    }
}
