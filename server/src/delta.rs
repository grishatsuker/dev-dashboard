//! Delta: its command line, and the user's repositories.
use crate::{re, util::*, Cx};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const DELTA: &str = "/Applications/Delta.app/Contents/MacOS/delta";

/// Open a delta:// link or a folder. Give it only a value that you made or that is in a known list.
pub fn open(target: &str) -> Res<()> {
    sh(&[DELTA, "open", target], 20).map(drop)
}
pub fn open_thread(id: &str) -> Res<()> {
    open(&format!("delta://thread/{id}"))
}

/// Make a thread on a PR's code with a request typed in. pr: from the github plugin. This does not open it.
/// The request is not sent: Delta lets only a running agent start or message another one, so the user presses Enter.
/// The answer has "confirm" when the user must agree first, else "thread" and "checkout".
pub fn thread_on_pr(cx: &Cx, pr: &Value, title: &str, prompt: &str, confirmed: bool) -> Res<Value> {
    let number = &pr["number"];
    let key = remote_key(&format!("https://github.com/{}", st(pr, "full")));
    let all = repos(cx);
    let repo = all.iter().find(|r| key.is_some() && r["key"].as_str() == key.as_deref());
    if let Some(r) = repo.filter(|r| r["repo"].is_null() && !confirmed) {
        return Ok(json!({"confirm": format!("{} is new to Delta. Delta will import {}, and it can upload the repository's files to its servers.", st(r, "name"), st(r, "where"))}));
    }
    let field = |out: String, k: &str| parse(&out)?[k].as_str().map(String::from).ok_or_else(|| format!("Delta gave no {k}"));
    let mut tree = None;
    if let Some(r) = repo {
        let head = format!("refs/dev-dashboard/pr-{number}"); // a named ref, so git does not delete the commit
        sh(&["git", "-C", st(r, "path"), "fetch", "--quiet", "origin", &format!("+refs/pull/{number}/head:{head}")], 120)?;
        tree = Some(field(sh(&[DELTA, "--json", "worktree", "create", st(r, "path"), &head], 120)?, "reference")?);
    }
    let made = sh(&[DELTA, "--json", "thread", "create", &format!("--title={}", cut(title, 120)), &format!("--prompt={prompt}")], 30)?;
    let id = field(made, "thread_id")?;
    if let Some(t) = &tree {
        sh(&[DELTA, "worktree", "attach", t, "--thread", &id], 60)?;
    }
    Ok(json!({"thread": id, "checkout": tree.is_some()}))
}

/// github.com/owner/repo as owner/repo in lower case, the same for https, ssh and a .git ending.
pub fn remote_key(url: &str) -> Option<String> {
    let k = re!(r"github\.com[:/]+([\w.-]+/[\w.-]+)").captures(url)?[1].to_lowercase();
    Some(k.strip_suffix(".git").unwrap_or(&k).to_string())
}

/// {remote key: repository id} for the current organization, from Delta's own database (read only).
/// ponytail: the CLI does not print repository ids. If Delta changes this table, the New thread button uses `delta open <folder>`.
fn delta_repos() -> Res<HashMap<String, String>> {
    let o = parse(&sh(&[DELTA, "org", "current", "--json"], 10)?)?;
    let org = [&o["id"], &o["organization_id"], &o["organization"]["id"]].into_iter().find_map(|v| v.as_str()).ok_or("no organization")?;
    let err = |e: rusqlite::Error| e.to_string();
    let db = rusqlite::Connection::open_with_flags(home("Library/Application Support/delta/data.sqlite"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(err)?;
    db.busy_timeout(Duration::from_secs(2)).map_err(err)?;
    // A repository can have several records: the last row wins, so put the most used one last.
    let mut q = db.prepare("select id, state from app_repositories r order by \
                            (select count(*) from app_worktrees w where w.repository_id = r.id), repository_index").map_err(err)?;
    let mut rows = q.query([]).map_err(err)?;
    let mut out = HashMap::new();
    while let Some(row) = rows.next().map_err(err)? {
        let bytes = |i: usize| match row.get_ref(i) {
            Ok(rusqlite::types::ValueRef::Text(b) | rusqlite::types::ValueRef::Blob(b)) => b.to_vec(),
            _ => vec![],
        };
        let (id, state) = (bytes(0), bytes(1));
        let state = String::from_utf8_lossy(&state);
        let url = re!(r"https://github\.com/[\w.-]+/[\w.-]+").find(&state); // delta://new needs an https remote
        if let (16, Some(key), true) = (id.len(), url.and_then(|u| remote_key(u.as_str())), state.contains(org)) {
            let h: String = id.iter().map(|b| format!("{b:02x}")).collect();
            out.insert(key, format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]));
        }
    }
    Ok(out)
}

/// Folders in a folder, without the hidden ones.
fn folders(p: &Path) -> Vec<PathBuf> {
    let visible = |e: &std::fs::DirEntry| !e.file_name().to_string_lossy().starts_with('.');
    std::fs::read_dir(p).into_iter().flatten().flatten().filter(visible).map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

/// Git repositories in the user's repository folders, one per GitHub remote. Linked worktrees and hidden folders are left out.
pub fn repos(cx: &Cx) -> Vec<Value> {
    let known = delta_repos().unwrap_or_default();
    let mut order: Vec<String> = vec![];
    let mut found: HashMap<String, Value> = HashMap::new();
    for root in cx.repo_folders().iter().map(|f| expand(f)) {
        let mut one = folders(&root);
        let mut two: Vec<PathBuf> = one.iter().flat_map(|p| folders(p)).collect();
        for l in [&mut one, &mut two] {
            l.retain(|p| p.join(".git/config").is_file());
            l.sort_by_key(|p| p.join(".git/config").into_os_string()); // compare as text, as a shell glob does
        }
        for p in one.into_iter().chain(two) {
            let cfg = String::from_utf8_lossy(&std::fs::read(p.join(".git/config")).unwrap_or_default()).into_owned();
            let key = re!(r#"\[remote "origin"\][^\[]*?url\s*=\s*(\S+)"#).captures(&cfg).and_then(|m| remote_key(&m[1]));
            let (path, name) = (p.to_string_lossy().into_owned(), p.file_name().unwrap_or_default().to_string_lossy().into_owned());
            let id = key.clone().unwrap_or(path.clone());
            let own = |n: &str| key.as_ref().is_some_and(|k| k.split('/').nth(1) == Some(&n.to_lowercase()));
            // Several clones of one repository: keep the folder that has the repository's own name.
            let old = found.get(&id);
            if old.is_some_and(|o| !own(&name) || own(st(o, "name"))) {
                continue;
            }
            if old.is_none() {
                order.push(id.clone());
            }
            let r = json!({"path": path, "name": name, "key": key, "where": path.replacen(&*HOME, "~", 1), "repo": key.as_ref().and_then(|k| known.get(k))});
            found.insert(id, r);
        }
    }
    let mut out: Vec<Value> = order.iter().filter_map(|k| found.remove(k)).collect();
    out.sort_by_key(|r| (r["repo"].is_null(), st(r, "name").to_lowercase()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_key_is_the_same_for_every_url_form() {
        for u in ["https://github.com/Org/Repo.git", "git@github.com:org/repo.git", "ssh://git@github.com/org/repo", "https://github.com/org/repo"] {
            assert_eq!(remote_key(u).as_deref(), Some("org/repo"), "{u}");
        }
        assert_eq!(remote_key("https://gitlab.com/a/b"), None);
    }
}
