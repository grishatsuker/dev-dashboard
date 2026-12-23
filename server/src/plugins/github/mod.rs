//! My pull requests, the ones that wait for my review, and what is new on them. It uses the login of `gh`.
use crate::{re, util::*, Cx, Every, Item, Plugin, Reason};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

/// PR id -> (updatedAt, fetched at, reviewThreads)
type Threads = HashMap<String, (String, f64, Value)>;
#[derive(Default)]
pub struct Github {
    threads: Mutex<Threads>,
}

const PR_FIELDS: &str = "id number title url state isDraft updatedAt headRefName headRefOid baseRefName
mergeCommit { oid }
repository { name nameWithOwner }
author { login }
reviewDecision mergeable mergeStateStatus
commits(last: 1) { totalCount nodes { commit { committedDate statusCheckRollup { state
  contexts(first: 30) { nodes { ... on StatusContext { context state targetUrl } } } } } } }
reviewRequests(first: 10) { nodes { requestedReviewer { ... on User { login } ... on Team { name } } } }
viewerLatestReview { state submittedAt }
latestReviews(first: 20) { nodes { state submittedAt author { login __typename } } }
comments(last: 1) { nodes { createdAt author { login __typename } } }";

/// Review threads cost about 1 rate-limit point per PR. In the search they made each search cost 32 of the 5000 an hour.
const THREADS_QUERY: &str = "query=query($ids: [ID!]!) { nodes(ids: $ids) { ... on PullRequest { id reviewThreads(first: 100) \
{ nodes { isResolved comments(last: 1) { nodes { createdAt author { login __typename } } } } } } } }";
fn gh_search(q: &str) -> Res<(String, Vec<Value>)> {
    let query = format!("query=query($q: String!) {{ viewer {{ login }} search(query: $q, type: ISSUE, first: 30) {{ nodes {{ ... on PullRequest {{ {PR_FIELDS} }} }} }} }}");
    let mut d = parse(&sh(&["gh", "api", "graphql", "-f", &query, "-f", &format!("q={q}")], 60)?)?;
    let me = st(&d["data"]["viewer"], "login").to_string();
    let nodes = match d["data"]["search"]["nodes"].take() {
        Value::Array(a) => a.into_iter().filter(|n| n["url"].is_string()).collect(),
        _ => return Err("GitHub search returned no list".into()),
    };
    Ok((me, nodes))
}

/// Fetch review threads only for PRs that changed, or every 10 min: resolving a thread may not touch updatedAt.
fn add_review_threads(cache: &Mutex<Threads>, ps: &mut Map<String, Value>) -> Res<()> {
    let t = now();
    let due: Vec<(String, String)> = {
        let c = cache.lock().unwrap();
        ps.values()
            .map(|p| (st(p, "id").to_string(), st(p, "updatedAt").to_string()))
            .filter(|(id, up)| c.get(id).is_none_or(|(u, at, _)| u != up || t - at > 600.0))
            .collect()
    };
    for part in due.chunks(50) {
        let ids: Vec<String> = part.iter().map(|(id, _)| format!("ids[]={id}")).collect();
        let mut argv = vec!["gh", "api", "graphql", "-f", THREADS_QUERY];
        ids.iter().for_each(|i| argv.extend(["-f", i.as_str()]));
        let d = parse(&sh(&argv, 60)?)?;
        let mut got: HashMap<&str, Value> = list(&d["data"]["nodes"]).iter().map(|n| (st(n, "id"), n["reviewThreads"].clone())).collect();
        let mut c = cache.lock().unwrap();
        for (id, up) in part {
            c.insert(id.clone(), (up.clone(), t, got.remove(id.as_str()).unwrap_or(json!({"nodes": []}))));
        }
    }
    let c = cache.lock().unwrap();
    for p in ps.values_mut() {
        p["reviewThreads"] = c.get(st(p, "id")).map_or(Value::Null, |x| x.2.clone());
    }
    Ok(())
}

fn is_bot(bots: &[String], a: &Value) -> bool {
    a.is_null() || st(a, "__typename") == "Bot" || re!(r"(?i)\[bot\]$|-bot$").is_match(st(a, "login")) || bots.iter().any(|b| b.eq_ignore_ascii_case(st(a, "login")))
}

/// The CI result of a PR. One failed check is enough, also while others run.
fn ci(rollup: &Value) -> Value {
    let failed = list(&rollup["contexts"]["nodes"]).iter().any(|c| ["FAILURE", "ERROR"].contains(&st(c, "state")));
    if failed && ["PENDING", "EXPECTED"].contains(&st(rollup, "state")) { json!("FAILURE") } else { rollup["state"].clone() }
}
/// Only an old branch stops the merge: approved, no failing or running check, and GitHub says BEHIND.
/// GitHub says that only where the base branch asks for up-to-date branches.
fn behind(p: &Value, ci: &Value) -> bool {
    let approved = match st(p, "reviewDecision") {
        "" => list(&p["latestReviews"]["nodes"]).iter().any(|r| st(r, "state") == "APPROVED"), // the repository requires no review
        d => d == "APPROVED",
    };
    st(p, "state") == "OPEN" && p["isDraft"] != json!(true) && approved && (ci.is_null() || ci == "SUCCESS") && st(p, "mergeStateStatus") == "BEHIND"
}

/// What a card needs to know about a PR: state, CI, threads, and news since my last move.
fn pr_summary(p: &Value, me: &str, review: bool, bots: &[String]) -> Value {
    let commit = &p["commits"]["nodes"][0]["commit"];
    let ci = ci(&commit["statusCheckRollup"]);
    let threads = list(&p["reviewThreads"]["nodes"]);
    let last = |t: &Value| t["comments"]["nodes"][0].clone();
    let unresolved: Vec<_> = threads.iter().filter(|t| t["isResolved"] != json!(true)).collect();
    let open = unresolved.iter().filter(|t| !is_bot(bots, &last(t)["author"])).count();
    let author = &p["author"]["login"];

    // Events: (time, who, what, is a bot). "New" means someone else (not a bot) acted after my last act.
    let mut ev: Vec<(String, String, String, bool)> = vec![];
    let mut add = |at: &str, a: &Value, what: String, bot: bool| {
        if !at.is_empty() {
            ev.push((at.into(), st(a, "login").into(), what, bot));
        }
    };
    for c in threads.iter().map(last).chain(list(&p["comments"]["nodes"]).iter().cloned()) {
        add(st(&c, "createdAt"), &c["author"], "commented".into(), is_bot(bots, &c["author"]));
    }
    for r in list(&p["latestReviews"]["nodes"]) {
        add(st(r, "submittedAt"), &r["author"], st(r, "state").to_lowercase().replace('_', " "), is_bot(bots, &r["author"]));
    }
    add(st(commit, "committedDate"), &p["author"], "pushed commits".into(), is_bot(bots, &p["author"]));
    add(st(&p["viewerLatestReview"], "submittedAt"), &json!({"login": me}), "reviewed".into(), false);
    let mine = ev.iter().filter(|e| e.1 == me).map(|e| e.0.clone()).max().unwrap_or_default();
    ev.retain(|e| e.1 != me && !e.3 && e.0 > mine);
    ev.sort_by(|a, b| b.cmp(a));

    let waiting: Vec<_> = list(&p["reviewRequests"]["nodes"])
        .iter()
        .map(|r| if r["requestedReviewer"]["login"].is_string() { &r["requestedReviewer"]["login"] } else { &r["requestedReviewer"]["name"] })
        .collect();
    json!({
        "repo": p["repository"]["name"], "full": p["repository"]["nameWithOwner"], "number": p["number"],
        "title": p["title"], "url": p["url"], "state": p["state"], "draft": p["isDraft"], "author": author,
        "updated": p["updatedAt"], "behind": behind(p, &ci), "ci": ci, "decision": p["reviewDecision"],
        "conflicts": p["mergeable"] == json!("CONFLICTING"),
        "threads": threads.len(), "open": open, "open_bot": unresolved.len() - open, "waiting": waiting,
        "news": ev.iter().take(3).map(|e| json!({"at": e.0, "who": e.1, "what": e.2})).collect::<Vec<_>>(),
        "keys": keys_in(&format!("{} {}", st(p, "title"), st(p, "headRefName"))),
        "commits": p["commits"]["totalCount"], "head": p["headRefName"], "head_sha": p["headRefOid"],
        "review": review, "base": p["baseRefName"], "merge_sha": p["mergeCommit"]["oid"],
        // for the plugins of CI systems
        "checks": commit["statusCheckRollup"]["contexts"]["nodes"],
    })
}

fn behind_title(p: &Value) -> String {
    format!("Approved, but behind {}. Open the PR and click Update branch.", p["base"].as_str().unwrap_or("its base branch"))
}
/// What on a PR needs the user.
fn attention(p: &Value, me: &str) -> Vec<Reason> {
    let mut a: Vec<Reason> = vec![];
    if st(p, "state") != "OPEN" {
        return a;
    }
    let mut add = |key: &str, text: String, tone| a.push(reason(p, key, text, tone));
    let ci = st(p, "ci");
    for (on, key, text) in [
        (p["review"] == json!(true), "review", "review requested"),
        (["FAILURE", "ERROR"].contains(&ci), "ci", "CI failing"),
        (p["conflicts"] == json!(true), "conflicts", "conflicts"),
        (st(p, "decision") == "CHANGES_REQUESTED", "changes", "changes requested"),
    ] {
        if on {
            add(key, text.into(), "bad");
        }
    }
    if let Some(n) = list(&p["news"]).first() {
        add(&format!("news {}", st(n, "at")), format!("new: {} {}", st(n, "who"), st(n, "what")), "wait");
    }
    let open = p["open"].as_u64().unwrap_or(0);
    if open > 0 {
        add(&format!("open {open}"), format!("{open} unresolved comment{}", if open > 1 { "s" } else { "" }), "wait");
    }
    if p["behind"] == json!(true) && st(p, "author") == me {
        let r = reason(p, "behind", "update branch".into(), "wait");
        // GitHub can say UNKNOWN for one scan, so this reason comes and goes: do not notify each time.
        a.push(Reason { link: Some(st(p, "url").into()), title: behind_title(p), first: true, notify: false, ..r });
    }
    if a.is_empty() && st(p, "author") == me && st(p, "decision") == "APPROVED" && p["draft"] != json!(true) && ["SUCCESS", ""].contains(&ci) {
        a.push(reason(p, "merge", "approved, ready to merge".into(), "ok"));
    }
    a
}
/// A reason about a PR. The key starts with the PR's URL.
pub fn reason(p: &Value, key: &str, text: String, tone: &'static str) -> Reason {
    Reason { key: format!("{} {key}", st(p, "url")), text, tone, notify: true, ..Default::default() }
}
/// Add a reason to an item. A thread can have several PRs, so there the text starts with the PR's name.
pub fn add_reason(item: &mut Item, p: &Value, mut r: Reason) {
    if item.thread.is_some() {
        r.text = format!("{}#{}: {}", st(p, "repo"), p["number"], r.text);
    }
    item.attn.push(r);
}
/// The PRs of a work item. prs: the data of this plugin.
pub fn prs_of<'a>(item: &Item, prs: &'a Value) -> Vec<&'a Value> {
    let urls = strings(item.data.get("github").unwrap_or(&Value::Null));
    list(&prs["all"]).iter().filter(|p| urls.iter().any(|u| u == st(p, "url"))).collect()
}

/// Links by name only: a shared Jira key, or "PR 36"/"#36" plus a repo-name word in the thread name.
fn prs_for_name<'a>(name: &str, ps: &'a [Value]) -> Vec<&'a Value> {
    let (keys, low) = (keys_in(name), name.to_lowercase());
    let nums: HashSet<u64> = re!(r"(?:pr\s*#?|#)(\d+)").captures_iter(&low).filter_map(|c| c[1].parse().ok()).collect();
    ps.iter()
        .filter(|p| {
            list(&p["keys"]).iter().any(|k| keys.contains(k.as_str().unwrap_or("")))
                || (p["number"].as_u64().is_some_and(|n| nums.contains(&n))
                    && st(p, "repo").to_lowercase().split('-').any(|w| w.chars().count() > 3 && low.contains(w)))
        })
        .collect()
}

impl Plugin for Github {
    fn id(&self) -> &'static str {
        "github"
    }
    fn after(&self) -> &'static [&'static str] {
        &["delta-threads"] // it searches for the ticket keys in the thread names
    }
    /// The limit of 5000 points an hour is shared with every other tool that uses this login.
    fn every(&self) -> Option<Every> {
        Some(Every { open: 60, closed: Some(120) })
    }
    fn scan(&self, cx: &Cx) -> Res<Value> {
        let days = cx.config("review_days").as_u64().unwrap_or(61);
        let since = sh(&["date", &format!("-v-{days}d"), "+%F"], 5)?;
        let (me, involved) = gh_search("is:open is:pr archived:false involves:@me")?;
        let (_, review) = gh_search(&format!("is:open is:pr archived:false review-requested:@me created:>={}", since.trim()))?;
        let review_urls: HashSet<String> = review.iter().map(|p| st(p, "url").to_string()).collect();
        let mut by_url = Map::new();
        let mut add = |l: Vec<Value>| l.into_iter().for_each(|p| drop(by_url.insert(st(&p, "url").to_string(), p)));
        add(involved);
        add(review);
        // PRs for the threads' ticket keys, merged or closed ones too: a thread can outlive its PR.
        let keys: Vec<String> = list(&cx.data("delta-threads")).iter().flat_map(|t| keys_in(st(t, "name"))).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        for part in keys.chunks(5) {
            // GitHub search allows at most 5 OR operators
            add(gh_search(&format!("is:pr {} in:title sort:updated-desc", part.join(" OR ")))?.1);
        }
        add_review_threads(&self.threads, &mut by_url)?;
        let bots = strings(cx.config("bots"));
        let all: Vec<Value> = by_url.iter().map(|(u, p)| pr_summary(p, &me, review_urls.contains(u), &bots)).collect();
        Ok(json!({"me": me, "all": all}))
    }

    /// Link the PRs to the items, then add my open PRs that have no item.
    fn work(&self, cx: &Cx, items: &mut Vec<Item>) {
        let data = cx.data(self.id());
        let (all, me) = (list(&data["all"]), st(&data, "me"));
        let mut linked = HashSet::new();
        let mut put = |item: &mut Item, prs: Vec<&Value>| {
            item.data.insert("github".into(), prs.iter().map(|p| p["url"].clone()).collect());
            for p in prs {
                linked.insert(st(p, "url").to_string());
                item.keys.extend(strings(&p["keys"]));
                item.search += &format!(" {} #{} {}", st(p, "repo"), p["number"], st(p, "title"));
                attention(p, me).into_iter().for_each(|r| add_reason(item, p, r));
            }
        };
        for item in items.iter_mut() {
            let prs = prs_for_name(&item.name, all);
            put(item, prs);
        }
        let mine: Vec<&Value> = all.iter().filter(|p| st(p, "author") == me && st(p, "state") == "OPEN").collect();
        for p in mine {
            if linked.contains(st(p, "url")) {
                continue;
            }
            let mut item = Item {
                id: format!("p:{}", st(p, "url")),
                name: format!("{} #{} {}", st(p, "repo"), p["number"], st(p, "title")),
                at: st(p, "updated").into(),
                link: Some(st(p, "url").into()),
                data: Map::from_iter([("github".to_string(), json!([p["url"]]))]),
                keys: strings(&p["keys"]).into_iter().collect(),
                ..Default::default()
            };
            attention(p, me).into_iter().for_each(|r| add_reason(&mut item, p, r));
            items.push(item);
        }
    }
    fn page(&self) -> &'static str {
        include_str!("page.js")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{core::tests::with_data, plugins::delta_threads::DeltaThreads};
    use std::collections::BTreeMap;

    fn pr(n: u64, over: Value) -> Value {
        let mut p = json!({"repo": "cart-manager", "number": n, "url": format!("u{n}"), "title": "x", "state": "OPEN", "draft": false, "author": "me",
            "updated": "2", "ci": "SUCCESS", "decision": null, "conflicts": false, "open": 0, "news": [], "keys": [], "review": false});
        over.as_object().unwrap().iter().for_each(|(k, v)| p[k] = v.clone());
        p
    }

    #[test]
    fn work_lists_what_needs_me_first() {
        let th = |id: &str, name: &str, status: Value| json!({"id": id, "name": name, "status": status, "created": "1"});
        let threads = json!([th("a", "quiet", Value::Null), th("b", "AB-1 thing", Value::Null), th("c", "done", json!("unread")),
                             th("d", "runs", json!("streaming")), th("e", "manager PR 7", Value::Null)]);
        let prs = json!({"me": "me", "all": [pr(1, json!({"keys": ["AB-1"], "open": 2})), pr(2, json!({})), pr(3, json!({"author": "x"})),
            pr(4, json!({"decision": "APPROVED"})), pr(7, json!({"ci": "FAILURE"}))]});
        let c = with_data(vec![Box::new(DeltaThreads), Box::new(Github::default())], json!({}), &[("delta-threads", threads), ("github", prs)]);
        let w = c.items();
        let got: BTreeMap<&str, Vec<&str>> = w.iter().map(|i| (i.id.as_str(), i.attn.iter().map(|a| a.text.as_str()).collect())).collect();
        let want = BTreeMap::from([("t:b", vec!["cart-manager#1: 2 unresolved comments"]), ("t:c", vec!["agent finished, not read yet"]),
            ("t:e", vec!["cart-manager#7: CI failing"]), ("p:u4", vec!["approved, ready to merge"]), ("t:d", vec![]), ("t:a", vec![]), ("p:u2", vec![])]);
        assert_eq!(got, want);
        assert!(w[..4].iter().all(|i| !i.attn.is_empty()));
        assert_eq!(w[4].id, "t:d");
        assert_eq!(w.iter().filter(|i| i.attn.iter().any(|a| !a.notify)).map(|i| i.id.as_str()).collect::<Vec<_>>(), ["t:c"], "Delta notifies about its agents");
    }

    #[test]
    fn only_an_old_branch_stops_the_merge() {
        let pr = |over: Value| {
            let mut p = json!({"state": "OPEN", "isDraft": false, "reviewDecision": "APPROVED", "mergeStateStatus": "BEHIND"});
            over.as_object().unwrap().iter().for_each(|(k, v)| p[k] = v.clone());
            p
        };
        let ok = json!("SUCCESS");
        assert!(behind(&pr(json!({})), &ok));
        assert!(behind(&pr(json!({})), &Value::Null), "no checks at all");
        assert!(behind(&pr(json!({"reviewDecision": null, "latestReviews": {"nodes": [{"state": "APPROVED"}]}})), &ok), "no required review");
        for over in [json!({"state": "MERGED"}), json!({"isDraft": true}), json!({"reviewDecision": "REVIEW_REQUIRED"}), json!({"reviewDecision": "CHANGES_REQUESTED"}),
            json!({"reviewDecision": null}), json!({"mergeStateStatus": "CLEAN"}), json!({"mergeStateStatus": "BLOCKED"}), json!({"mergeStateStatus": "UNKNOWN"}), json!({"mergeStateStatus": null})] {
            assert!(!behind(&pr(over.clone()), &ok), "{over}");
        }
        for state in ["PENDING", "EXPECTED", "FAILURE", "ERROR"] {
            assert!(!behind(&pr(json!({})), &json!(state)), "{state}");
        }
    }

    #[test]
    fn a_pr_behind_its_base_comes_first_and_is_not_ready_to_merge() {
        let prs = json!({"me": "me", "all": [pr(1, json!({"ci": "FAILURE", "updated": "9"})), pr(2, json!({"decision": "APPROVED", "behind": true, "base": "main"})),
            pr(3, json!({"author": "x", "behind": true, "keys": ["AB-3"]}))]});
        let threads = json!([{"id": "a", "name": "AB-3 of x", "status": "streaming", "created": "9"}]);
        let c = with_data(vec![Box::new(DeltaThreads), Box::new(Github::default())], json!({}), &[("delta-threads", threads), ("github", prs)]);
        let w = c.items();
        assert_eq!(w.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["p:u2", "p:u1", "t:a"]);
        let r = &w[0].attn[0];
        assert_eq!((w[0].attn.len(), r.text.as_str(), r.link.as_deref()), (1, "update branch", Some("u2")));
        assert!(r.title.contains("behind main"));
        assert!(w[2].attn.is_empty(), "only the author can be expected to update it");
    }

    #[test]
    fn a_failed_check_wins_over_a_running_one() {
        let r = |state: Value, checks: &[&str]| ci(&json!({"state": state, "contexts": {"nodes": checks.iter().map(|s| json!({"state": s})).collect::<Vec<_>>()}}));
        assert_eq!(r(json!("PENDING"), &["PENDING", "FAILURE"]), "FAILURE");
        assert_eq!(r(json!("PENDING"), &["PENDING", "SUCCESS"]), "PENDING");
        assert_eq!(r(json!("SUCCESS"), &["SUCCESS"]), "SUCCESS");
        assert_eq!(ci(&Value::Null), Value::Null);
    }

    #[test]
    fn news_is_what_others_did_after_me() {
        let c = |at: &str, who: &str, kind: &str| json!({"createdAt": at, "author": {"login": who, "__typename": kind}});
        let t = |done: bool, c: Value| json!({"isResolved": done, "comments": {"nodes": [c]}});
        let p = json!({"title": "AB-5 fix", "headRefName": "ab-6-x", "state": "OPEN", "repository": {"name": "r", "nameWithOwner": "o/r"}, "author": {"login": "me"},
            "commits": {"nodes": [{"commit": {"committedDate": "2026-01-02"}}]}, "comments": {"nodes": [c("2026-01-03", "dana", "User")]},
            "reviewThreads": {"nodes": [t(false, c("2026-01-01", "old", "User")), t(false, c("2026-01-04", "code-reviewer", "User")), t(true, c("2026-01-05", "x[bot]", "Bot"))]}});
        let s = pr_summary(&p, "me", false, &["code-reviewer".into()]);
        assert_eq!(s["news"], json!([{"at": "2026-01-03", "who": "dana", "what": "commented"}]));
        assert_eq!((&s["open"], &s["open_bot"], &s["threads"]), (&json!(1), &json!(1), &json!(3)));
        assert_eq!(s["keys"], json!(["AB-5", "AB-6"]));
    }
}
