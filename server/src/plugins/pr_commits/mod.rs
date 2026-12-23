//! The number of commits of each open PR, with a menu on my own PRs: ask a Delta thread to squash them and push.
use crate::{delta, plugins::github, re, util::*, Cx, Plugin};
use serde_json::{json, Value};
use std::sync::Mutex;

pub struct PrCommits;
/// A double click must not make two threads.
static ONE: Mutex<()> = Mutex::new(());

/// The request to the agent. The push is a forced one, so it names the exact commit that it can replace.
fn request(p: &Value) -> Res<String> {
    let (head, base, sha) = (st(p, "head"), st(p, "base"), st(p, "head_sha"));
    // These go into commands that the agent runs.
    let safe = |s: &str| re!(r"^[\w][\w./+-]*$").is_match(s);
    if !safe(head) || !safe(base) || !re!(r"^[0-9a-f]{40}$").is_match(sha) {
        return Err("the branch name has unusual characters: squash this PR by hand".into());
    }
    Ok(format!("Squash the {} commits of my PR {} into one commit, and push it.

1. Run `git fetch origin`. Stop and tell me if `origin/{head}` is not {sha}, or if there is uncommitted or unpushed work for this branch.
2. Make one commit from the merge base with `origin/{base}` to {sha}, with the same content. Do not rebase. Write the message from what the commits do, in the style of this repository, and keep the ticket key.
3. Check that `git diff {sha} HEAD` is empty.
4. Push only this branch: `git push --force-with-lease={head}:{sha} origin HEAD:refs/heads/{head}`. If the push is refused, stop and tell me.
5. Tell me the new commit and its message.
", p["commits"], st(p, "url")))
}

impl Plugin for PrCommits {
    fn id(&self) -> &'static str {
        "pr-commits"
    }
    fn needs(&self) -> &'static [&'static str] {
        &["delta-threads", "github"]
    }
    /// squash: `thread` is one of the PR's threads, or empty for a new one.
    fn action(&self, cx: &Cx, name: &str, r: &Value) -> Res<Value> {
        let prs = cx.data("github");
        let mine = |p: &&Value| st(p, "url") == st(r, "id") && st(p, "author") == st(&prs, "me") && st(p, "state") == "OPEN" && p["commits"].as_u64() > Some(1);
        let (Some(p), "squash") = (list(&prs["all"]).iter().find(mine), name) else { return Err(UNKNOWN.into()) };
        let text = request(p)?;
        let thread = st(r, "thread");
        if !thread.is_empty() {
            let known = |i: &crate::Item| i.thread.as_deref() == Some(thread) && github::prs_of(i, &prs).iter().any(|q| q["url"] == p["url"]);
            if !cx.items().iter().any(known) {
                return Err(UNKNOWN.into());
            }
            // Delta has no way to type into a thread that exists, so the user pastes.
            copy(&text)?;
            delta::open_thread(thread)?;
            return Ok(json!({"paste": true}));
        }
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let made = delta::thread_on_pr(cx, p, &format!("Squash {} PR #{}: {}", st(p, "repo"), p["number"], st(p, "title")), &text, r["confirmed"] == json!(true))?;
        if let Some(id) = made["thread"].as_str() {
            delta::open_thread(id)?;
        }
        Ok(made)
    }
    fn page(&self) -> &'static str {
        include_str!("page.js")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{core::tests::with_data, plugins::{delta_threads::DeltaThreads, github::Github}};

    fn pr(over: Value) -> Value {
        let mut p = json!({"url": "u1", "repo": "cart", "number": 1, "title": "x", "state": "OPEN", "author": "me", "commits": 3, "keys": ["AB-1"],
            "head": "me/AB-1_fix", "base": "main", "head_sha": "0123456789012345678901234567890123456789"});
        over.as_object().unwrap().iter().for_each(|(k, v)| p[k] = v.clone());
        p
    }

    #[test]
    fn the_push_can_replace_only_the_known_commit() {
        let t = request(&pr(json!({}))).unwrap();
        assert!(t.contains("--force-with-lease=me/AB-1_fix:0123456789012345678901234567890123456789 origin HEAD:refs/heads/me/AB-1_fix"));
        for over in [json!({"head": "x;rm"}), json!({"head": "$(x)"}), json!({"head": "-f"}), json!({"base": "a b"}), json!({"head_sha": null})] {
            assert!(request(&pr(over.clone())).is_err(), "{over}");
        }
    }

    #[test]
    fn it_refuses_what_is_not_mine_to_squash() {
        for (over, thread) in [(json!({"author": "x"}), ""), (json!({"state": "MERGED"}), ""), (json!({"commits": 1}), ""), (json!({"commits": null}), ""), (json!({}), "other")] {
            let threads = json!([{"id": "a", "name": "AB-1"}, {"id": "other", "name": "AB-2"}]);
            let c = with_data(vec![Box::new(DeltaThreads), Box::new(Github::default()), Box::new(PrCommits)], json!({}),
                &[("delta-threads", threads), ("github", json!({"me": "me", "all": [pr(over.clone())]}))]);
            assert_eq!(c.action("pr-commits", "squash", &json!({"id": "u1", "thread": thread})).unwrap_err(), UNKNOWN, "{over} {thread}");
        }
    }
}
