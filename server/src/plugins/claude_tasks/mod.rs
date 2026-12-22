//! Which stage each /task (and other gated workflow) record is in. The records come from Claude Code skills.
use crate::{re, util::*, Cx, Every, Item, Plugin};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const RECORDS: &str = ".claude/task-records";
pub struct ClaudeTasks;

/// Phase names from the workflow skill's "### N. Name" headings, e.g. task -> {4: "Teach-back"}.
fn phase_names(workflow: &str) -> BTreeMap<u64, String> {
    let text = std::fs::read_to_string(home(&format!(".claude/skills/{workflow}/SKILL.md"))).unwrap_or_default();
    re!(r"(?m)^### (\d+)\. (.+)$").captures_iter(&text).filter_map(|c| Some((c[1].parse().ok()?, c[2].trim().to_string()))).collect()
}

/// One gated-workflow record (/task and others). None when the file is not a record.
fn task(text: &str, key: &str, repo: &str, names: impl Fn(&str) -> BTreeMap<u64, String>) -> Option<Value> {
    let head = |k: &str| {
        re!(r"(?m)^(workflow|phase|owner):\s*(.+?)\s*(?:#.*)?$").captures_iter(text).find(|c| &c[1] == k).map(|c| c[2].to_string())
    };
    let workflow = head("workflow")?;
    let log = text.split_once("\n## Log").map_or("", |x| x.1);
    let lines: Vec<&str> = log.lines().skip(1).filter(|l| re!(r"^-?\s*\d{4}-\d{2}-\d{2}").is_match(l.trim())).map(|l| l.trim_matches(['-', ' ']).trim()).collect();
    // Some records log newest-first, others oldest-first; the dates at both ends tell which.
    let last = match (lines.first(), lines.last()) {
        (Some(a), Some(b)) => Some(if cut(a, 10) > cut(b, 10) { a } else { b }),
        _ => None,
    };
    let names = names(&workflow);
    let phase: Option<u64> = head("phase").and_then(|p| re!(r"^\d+").find(&p).and_then(|m| m.as_str().parse().ok()));
    let title = re!(r"(?m)^# (.+)$").captures(text).map_or(key.to_string(), |c| c[1].to_string());
    Some(json!({"key": key, "repo": repo, "title": title, "workflow": workflow, "phase": phase, "phase_name": phase.and_then(|p| names.get(&p)),
                "phases": (!names.is_empty()).then_some(names.len()), "names": names.values().collect::<Vec<_>>(), "owner": head("owner"), "last": last}))
}

impl Plugin for ClaudeTasks {
    fn id(&self) -> &'static str {
        "claude-tasks"
    }
    fn check(&self, _: &Value) -> Res<()> {
        home(RECORDS).is_dir().then_some(()).ok_or(format!("there is no folder ~/{RECORDS}"))
    }
    fn every(&self) -> Option<Every> {
        Some(Every { open: 5, closed: None })
    }
    /// Records sit at <root>/<repo>/<key>.md; deeper .md files are evidence or handovers.
    fn scan(&self, _: &Cx) -> Res<Value> {
        let mut out = vec![];
        for dir in std::fs::read_dir(home(RECORDS)).into_iter().flatten().flatten() {
            for f in std::fs::read_dir(dir.path()).into_iter().flatten().flatten() {
                let path = f.path();
                if path.extension().is_none_or(|e| e != "md") {
                    continue;
                }
                let (key, repo) = (path.file_stem().unwrap_or_default().to_string_lossy(), dir.file_name());
                let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap_or_default()).into_owned();
                let Some(mut t) = task(&text, &key, &repo.to_string_lossy(), phase_names) else { continue };
                t["updated"] = mtime(&path).into();
                t["evidence"] = path.with_extension("").join("evidence/index.html").is_file().into();
                out.push(t);
            }
        }
        Ok(out.into())
    }

    /// A record belongs to a thread that owns it, or to an item with its key. The newest wins.
    fn work(&self, cx: &Cx, items: &mut Vec<Item>) {
        let all = cx.data(self.id());
        for i in items {
            let mine = |t: &&Value| !t["phase"].is_null() && (i.thread.as_deref().is_some_and(|x| x == st(t, "owner")) || i.keys.contains(st(t, "key")));
            if let Some(t) = list(&all).iter().filter(mine).max_by(|a, b| a["updated"].as_f64().unwrap_or(0.0).total_cmp(&b["updated"].as_f64().unwrap_or(0.0))) {
                i.data.insert("claude-tasks".into(), t.clone());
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

    #[test]
    fn task_record_gives_phase_and_newest_log_line() {
        let names = |_: &str| BTreeMap::from([(1, "Explain".to_string()), (2, "Grill".to_string())]);
        let text = "# AB-1 title\nworkflow: task\nphase: 2 # note\nowner: abc\n\n## Log\n- 2026-01-01: old\n- 2026-01-02: new\n";
        let t = task(text, "AB-1", "r", names).unwrap();
        assert_eq!((&t["phase"], &t["phase_name"], &t["phases"], &t["last"], &t["owner"]), (&json!(2), &json!("Grill"), &json!(2), &json!("2026-01-02: new"), &json!("abc")));
        let flipped = "workflow: task\n## Log\n- 2026-01-02: new\n- 2026-01-01: old\n";
        assert_eq!(task(flipped, "k", "r", names).unwrap()["last"], json!("2026-01-02: new"));
        assert!(task("# notes only", "k", "r", names).is_none());
    }
}
