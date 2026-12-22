//! Each Delta thread is a work item. Double-click one to open it in Delta.
use crate::{delta, util::*, Cx, Every, Item, Plugin, Reason};
use serde_json::{json, Value};
use std::collections::HashSet;

pub struct DeltaThreads;

/// The threads of the user, without archived threads and subthreads.
pub fn threads() -> Res<Value> {
    let d = parse(&sh(&[delta::DELTA, "thread", "list", "--json"], 60)?)?;
    let mut ts: Vec<&Value> = list(&d).iter().filter(|t| t["archived"] != json!(true)).collect();
    ts.sort_by_key(|t| st(t, "created_at_utc"));
    // A subthread or fork shares its parent's first 26 ID characters; keep the oldest per family.
    // The CLI has no parent field. If Delta changes its ID format, subthreads show up again.
    let mut seen = HashSet::new();
    ts.retain(|t| seen.insert(cut(st(t, "id"), 26)));
    Ok(ts
        .iter()
        .map(|t| {
            let name = if st(t, "name").is_empty() { st(t, "generated_title") } else { st(t, "name") };
            json!({"id": t["id"], "name": name, "status": t["status"], "summary": t["summary"], "intents": list(&t["intents"]), "created": t["created_at_utc"]})
        })
        .collect())
}

impl Plugin for DeltaThreads {
    fn id(&self) -> &'static str {
        "delta-threads"
    }
    fn every(&self) -> Option<Every> {
        Some(Every { open: 5, closed: Some(5) })
    }
    fn scan(&self, _: &Cx) -> Res<Value> {
        threads()
    }
    fn work(&self, cx: &Cx, items: &mut Vec<Item>) {
        for t in list(&cx.data(self.id())) {
            let (id, status) = (st(t, "id"), st(t, "status"));
            let mut attn = vec![];
            if !["", "streaming"].contains(&status) {
                // "unread": the agent stopped and nobody looked yet. Delta itself notifies about that.
                let text = if status == "unread" { "agent finished, not read yet".into() } else { format!("agent: {status}") };
                attn.push(Reason { key: format!("{id} {status}"), text, tone: "wait", ..Default::default() });
            }
            let about = [&t["summary"], &t["intents"][0]].into_iter().find_map(|v| v.as_str().filter(|s| !s.is_empty()));
            items.push(Item {
                id: format!("t:{id}"),
                name: st(t, "name").into(),
                about: about.unwrap_or("").into(),
                at: st(t, "created").into(),
                busy: status == "streaming",
                thread: Some(id.into()),
                link: Some(format!("delta://thread/{id}")),
                keys: keys_in(st(t, "name")),
                attn,
                ..Default::default()
            });
        }
    }
    fn action(&self, cx: &Cx, name: &str, request: &Value) -> Res<Value> {
        let id = st(request, "id");
        // Only IDs from the thread list reach the command line.
        if name != "open" || !list(&cx.data(self.id())).iter().any(|t| st(t, "id") == id) {
            return Err(UNKNOWN.into());
        }
        delta::open_thread(id).map(|_| json!({"ok": true}))
    }
    fn page(&self) -> &'static str {
        include_str!("page.js")
    }
}
