//! The New thread button: pick a repository, and Delta opens an empty thread in it.
use crate::{delta, util::*, Cx, Plugin};
use serde_json::{json, Value};

pub struct NewThread;

impl Plugin for NewThread {
    fn id(&self) -> &'static str {
        "new-thread"
    }
    fn action(&self, cx: &Cx, name: &str, request: &Value) -> Res<Value> {
        let repos = delta::repos(cx);
        match name {
            "repos" => Ok(repos.into()),
            "open" => {
                // Only a listed folder reaches the command line.
                let path = st(request, "id");
                let r = repos.iter().find(|r| st(r, "path") == path).ok_or(UNKNOWN)?;
                delta::open(&r["repo"].as_str().map_or(path.to_string(), |id| format!("delta://new?repository={id}")))?;
                Ok(json!({"ok": true}))
            }
            _ => Err(UNKNOWN.into()),
        }
    }
    fn page(&self) -> &'static str {
        include_str!("page.js")
    }
}
