//! The status of each Jira issue whose key is in a thread name or a PR.
//! Config: site, email, and keychain, the name of the Keychain entry that holds the API token.
use crate::{util::*, Cx, Every, Item, Plugin};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

pub struct Jira;

impl Plugin for Jira {
    fn id(&self) -> &'static str {
        "jira"
    }
    fn after(&self) -> &'static [&'static str] {
        &["delta-threads", "github"] // the keys come from these
    }
    fn check(&self, config: &Value) -> Res<()> {
        let missing = ["site", "email", "keychain"].into_iter().find(|k| !config[k].is_string());
        missing.map_or(Ok(()), |k| Err(format!("set {k}")))
    }
    fn every(&self) -> Option<Every> {
        Some(Every { open: 30, closed: None })
    }
    fn scan(&self, cx: &Cx) -> Res<Value> {
        let c = |k: &str| cx.config(k).as_str().unwrap_or("").trim_end_matches('/').to_string();
        let mut keys: BTreeSet<String> = cx.items().into_iter().flat_map(|i| i.keys).collect();
        keys.extend(list(&cx.data("github")["all"]).iter().flat_map(|p| strings(&p["keys"])));
        let mut issues = Map::new();
        if !keys.is_empty() {
            let auth = keychain_auth(&c("keychain"), &c("email"))?;
            let jql = format!("key in ({})", Vec::from_iter(keys).join(","));
            let url = format!("{}/rest/api/3/search/jql?jql={}&fields=summary,status,assignee,issuetype&maxResults=100", c("site"), enc(&jql));
            for i in list(&get(&WEB, &url, Some(("Authorization", &auth)), 30)?["issues"]) {
                let f = &i["fields"];
                issues.insert(st(i, "key").into(), json!({"summary": f["summary"], "status": f["status"]["name"], "cat": f["status"]["statusCategory"]["key"],
                                                          "assignee": f["assignee"]["displayName"], "type": f["issuetype"]["name"]}));
            }
        }
        Ok(json!({"site": c("site"), "issues": issues}))
    }
    /// The issue's summary describes an item that has no description.
    fn work(&self, cx: &Cx, items: &mut Vec<Item>) {
        let d = cx.data(self.id());
        for i in items.iter_mut().filter(|i| i.about.is_empty()) {
            i.about = i.keys.iter().find_map(|k| d["issues"][k]["summary"].as_str()).unwrap_or("").into();
        }
    }
    fn page(&self) -> &'static str {
        include_str!("page.js")
    }
}
