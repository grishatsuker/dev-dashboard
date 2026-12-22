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

/// The request is typed but not sent: Delta lets only a running agent start another one, so the user presses Enter.
/// The answer has "confirm" when the user must agree first.
fn review(cx: &Cx, p: &Value, confirmed: bool) -> Res<Value> {
    let (url, number) = (st(p, "url"), &p["number"]);
    let live: HashSet<String> = list(&threads()?).iter().map(|t| st(t, "id").to_string()).collect();
    let mut done = reviews();
    if let Some(old) = done[url].as_str().filter(|t| live.contains(*t)) {
        delta::open_thread(old)?;
        return Ok(json!({"thread": old, "existing": true}));
    }
    let key = delta::remote_key(&format!("https://github.com/{}", st(p, "full")));
    let all = delta::repos(cx);
    let repo = all.iter().find(|r| key.is_some() && r["key"].as_str() == key.as_deref());
    if let Some(r) = repo.filter(|r| r["repo"].is_null() && !confirmed) {
        return Ok(json!({"confirm": format!("{} is new to Delta. Delta will import {}, and it can upload the repository's files to its servers.", st(r, "name"), st(r, "where"))}));
    }
    let field = |out: String, k: &str| parse(&out)?[k].as_str().map(String::from).ok_or_else(|| format!("Delta gave no {k}"));
    let mut tree = None;
    if let Some(r) = repo {
        let head = format!("refs/dev-dashboard/pr-{number}"); // a named ref, so git does not delete the commit
        sh(&["git", "-C", st(r, "path"), "fetch", "--quiet", "origin", &format!("+refs/pull/{number}/head:{head}")], 120)?;
        tree = Some(field(sh(&[delta::DELTA, "--json", "worktree", "create", st(r, "path"), &head], 120)?, "reference")?);
    }
    let title = cut(&format!("Review {} PR #{number}: {}", st(p, "repo"), st(p, "title")), 120);
    let prompt = cx.config("prompt").as_str().unwrap_or(PROMPT).replace("{url}", url);
    let made = sh(&[delta::DELTA, "--json", "thread", "create", &format!("--title={title}"), &format!("--prompt={prompt}")], 30)?;
    let id = field(made, "thread_id")?;
    if let Some(t) = &tree {
        sh(&[delta::DELTA, "worktree", "attach", t, "--thread", &id], 60)?;
    }
    done[url] = json!(id);
    let (dir, text) = (state_dir()?, format!("{done:#}"));
    write_file(&dir.join("reviews.json.tmp"), text.as_bytes(), 0o600)?;
    std::fs::rename(dir.join("reviews.json.tmp"), dir.join("reviews.json")).map_err(|e| format!("reviews.json: {e}"))?;
    delta::open_thread(&id)?;
    Ok(json!({"thread": id, "checkout": tree.is_some()}))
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
