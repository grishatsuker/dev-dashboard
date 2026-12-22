//! Jenkins builds: the PR build while a PR is open, the build of the merge after it.
//! Config: url, and optionally job ("{repo}" is the repository name), context, user and keychain.
use crate::{plugins::github, util::*, Cx, Every, Item, Plugin};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::Mutex;

type Auth<'a> = Option<(&'static str, &'a str)>;
#[derive(Default)]
pub struct Jenkins {
    /// (repo, merge sha) -> its finished build, which never changes
    done: Mutex<HashMap<(String, String), Value>>,
}

/// The commit of this repository that a build used. A build records several repos (pipeline library, devtools, ...).
fn built_sha<'a>(b: &'a Value, repo: &str) -> &'a str {
    let end = format!("/{}", repo.to_lowercase());
    list(&b["actions"])
        .iter()
        .find(|a| {
            a["lastBuiltRevision"].is_object()
                && list(&a["remoteUrls"]).iter().any(|u| {
                    let u = u.as_str().unwrap_or("").trim_end_matches('/');
                    u.strip_suffix(".git").unwrap_or(u).to_lowercase().ends_with(&end)
                })
        })
        .map_or("", |a| st(&a["lastBuiltRevision"], "SHA1"))
}

impl Jenkins {
    /// The build that matters for a PR now, or null.
    fn build(&self, cx: &Cx, auth: Auth, p: &Value) -> Value {
        let context = cx.config("context").as_str().unwrap_or("continuous-integration/jenkins");
        let pr = list(&p["checks"]).iter().find(|c| st(c, "context").starts_with(context))
            .map_or(Value::Null, |c| json!({"kind": "PR", "state": c["state"], "url": c["targetUrl"]}));
        let sha = st(p, "merge_sha");
        if st(p, "state") != "MERGED" || sha.is_empty() {
            return pr;
        }
        let job = match st(&pr, "url").split_once("/job/PR-") {
            Some((job, _)) => job.to_string(),
            None => {
                let name = cx.config("job").as_str().unwrap_or("{repo}").replace("{repo}", st(p, "repo"));
                format!("{}/job/{name}", cx.config("url").as_str().unwrap_or("").trim_end_matches('/'))
            }
        };
        let branch = p["base"].as_str().unwrap_or("master");
        self.master_build(auth, &job, st(p, "full"), branch, sha)
            .unwrap_or_else(|e| json!({"kind": "master", "state": "UNKNOWN", "error": cut(&e, 160), "url": format!("{job}/job/{}/", enc(branch))}))
    }

    fn master_build(&self, auth: Auth, job: &str, repo: &str, branch: &str, sha: &str) -> Res<Value> {
        let key = (repo.to_string(), sha.to_string());
        if let Some(v) = self.done.lock().unwrap().get(&key) {
            return Ok(v.clone());
        }
        let tree = "builds[number,result,building,url,actions[remoteUrls,lastBuiltRevision[SHA1]]]{0,40}";
        let d = get(&WEB, &format!("{job}/job/{}/api/json?tree={}", enc(branch), enc(tree)), auth, 15)?;
        let builds = list(&d["builds"]);
        let mut hit = builds.iter().rev().find(|b| built_sha(b, repo) == sha); // oldest build of exactly this commit
        let exact = hit.is_some();
        if let (None, Some(newest)) = (hit, builds.first()) {
            // No build of the merge commit itself: use the newest build that contains it.
            let c = sh(&["gh", "api", &format!("repos/{repo}/compare/{sha}...{}", built_sha(newest, repo)), "--jq", ".status"], 60)?;
            hit = ["ahead", "identical"].contains(&c.trim()).then_some(newest);
        }
        let Some(b) = hit else {
            return Ok(json!({"kind": "master", "state": "NOT_BUILT", "url": format!("{job}/job/{}/", enc(branch))}));
        };
        let running = b["building"] == json!(true);
        let state = if running { "PENDING" } else { b["result"].as_str().unwrap_or("UNKNOWN") };
        let res = json!({"kind": "master", "state": state, "url": b["url"], "number": b["number"], "exact": exact});
        if exact && !running {
            self.done.lock().unwrap().insert(key, res.clone());
        }
        Ok(res)
    }
}

impl Plugin for Jenkins {
    fn id(&self) -> &'static str {
        "jenkins"
    }
    fn needs(&self) -> &'static [&'static str] {
        &["github"]
    }
    fn check(&self, config: &Value) -> Res<()> {
        config["url"].as_str().map(drop).ok_or("set url, the address of your Jenkins".into())
    }
    fn every(&self) -> Option<Every> {
        Some(Every { open: 60, closed: Some(120) })
    }
    /// PR url -> its build
    fn scan(&self, cx: &Cx) -> Res<Value> {
        let auth = match (cx.config("user").as_str(), cx.config("keychain").as_str()) {
            (Some(u), Some(k)) => Some(keychain_auth(k, u)?),
            _ => None,
        };
        let auth = auth.as_deref().map(|a| ("Authorization", a));
        let prs = cx.data("github");
        let builds = list(&prs["all"]).iter().map(|p| (st(p, "url").to_string(), self.build(cx, auth, p)));
        Ok(Value::Object(builds.filter(|(_, b)| !b.is_null()).collect::<Map<_, _>>()))
    }
    fn work(&self, cx: &Cx, items: &mut Vec<Item>) {
        let (prs, builds) = (cx.data("github"), cx.data(self.id()));
        for item in items {
            for p in github::prs_of(item, &prs) {
                let state = st(&builds[st(p, "url")], "state");
                if st(p, "state") == "MERGED" && ["FAILURE", "ERROR", "UNSTABLE"].contains(&state) {
                    let r = github::reason(p, "master", format!("{} CI failing after merge", p["base"].as_str().unwrap_or("master")), "bad");
                    github::add_reason(item, p, r);
                }
            }
        }
    }
    fn page(&self) -> &'static str {
        include_str!("page.js")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{core::tests::with_data, plugins::github::Github};

    #[test]
    fn a_failed_build_after_the_merge_needs_me() {
        struct T;
        impl Plugin for T {
            fn id(&self) -> &'static str { "t" }
            fn work(&self, _: &Cx, items: &mut Vec<Item>) {
                items.push(Item { name: "AB-1".into(), thread: Some("x".into()), ..Default::default() });
            }
        }
        let prs = json!({"me": "me", "all": [{"url": "u1", "repo": "r", "number": 1, "state": "MERGED", "base": "main", "keys": ["AB-1"]}]});
        let c = with_data(vec![Box::new(T), Box::new(Github::default()), Box::new(Jenkins::default())], json!({"jenkins": {"url": "x"}}),
            &[("github", prs), ("jenkins", json!({"u1": {"state": "FAILURE"}}))]);
        assert_eq!(c.items()[0].attn[0].text, "r#1: main CI failing after merge");
    }

    #[test]
    fn the_right_commit_of_a_build_with_many_repositories() {
        let a = |url: &str, sha: &str| json!({"remoteUrls": [url], "lastBuiltRevision": {"SHA1": sha}});
        let b = json!({"actions": [{}, a("git@github.com:org/library.git", "1"), a("https://github.com/Org/App.git", "2")]});
        assert_eq!((built_sha(&b, "org/app"), built_sha(&b, "org/other")), ("2", ""));
    }
}
