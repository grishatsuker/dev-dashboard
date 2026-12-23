# Write a plugin

A plugin reads one source and shows it. The core does the rest: timers, errors, rate limits, the page, the button and the notifications.

## A small example

This plugin shows how full the disk is. `server/src/plugins/disk/mod.rs`:

```rust
use crate::{util::*, Cx, Every, Plugin};
use serde_json::{json, Value};

pub struct Disk;

impl Plugin for Disk {
    fn id(&self) -> &'static str {
        "disk"
    }
    fn every(&self) -> Option<Every> {
        Some(Every { open: 60, closed: None }) // seconds; None: do not scan while the page is closed
    }
    fn scan(&self, _: &Cx) -> Res<Value> {
        let out = sh(&["df", "-h", "/"], 5)?;
        let used = out.lines().nth(1).and_then(|l| l.split_whitespace().nth(4)).ok_or("df gave no result")?;
        Ok(json!({"used": used}))
    }
    fn page(&self) -> &'static str {
        include_str!("page.js")
    }
}
```

`server/src/plugins/disk/page.js`:

```js
dash.plugin("disk", {
  section: () => dash.section("disk", "Disk", 0, 1, dash.badge("ok big", dash.data("disk")?.used ?? "…")),
});
```

Then add `pub mod disk;` and `Box::new(disk::Disk)` in `server/src/plugins/mod.rs`, and run `./install.sh server`.

## The Rust side

[server/src/lib.rs](../server/src/lib.rs) documents each method of `Plugin`. Only `id` is necessary.

| Method | Use it to |
|---|---|
| `check` | say which settings are missing |
| `needs`, `after` | wait for other plugins |
| `scan` | read the source; an error keeps the last good data |
| `work` | add cards to the Work section, or add data and reasons to the cards of other plugins |
| `action` | do what a button on the page asks |

`Cx` gives you `config(key)`, `data(plugin)`, `items()` and `repo_folders()`.
`util` has helpers to run a command (`sh`), call an API (`get`) and read a login from the Keychain (`keychain_auth`).
`term::open` starts a terminal for the page.

Rules:

- In `action`, use an ID only after you find it in your own data. Return `UNKNOWN` if it is not there. Thus the page cannot send its own text to the command line.
- Give a reason a key that changes only when something new happens. A new key with `notify: true` sends a notification.
- `first: true` in a reason puts its card at the top of "Needs you". `link` makes the reason a link, and `title` is its tooltip.

## The page side

`dash.plugin(id, hooks)` registers functions that return HTML. All are optional.

| Hook | Draws |
|---|---|
| `badges(item)` | badges on a Work card |
| `detail(item)` | rows inside an open Work card |
| `section()` | a section of its own, made with `dash.section` |
| `shows(item)` | nothing: return false to hide a Work card (a filter) |
| `prBadges(pr, big)`, `prButtons(pr)` | parts of a PR, from the `github` plugin |

A plugin can offer its own hooks to others with `dash.slot(name, ...)`.

Buttons: `dash.act(name, (arg, button) => ...)` says what a button does, and `dash.button(name, arg, label)` draws it.
`dash.post(plugin, action, {id})` calls `action` in Rust. `dash.terminal` shows a terminal.

**Warning:** titles and names come from other people. Put them in HTML only through `dash.esc`, `dash.badge`, `dash.link` or `dash.button`.

## Private plugins, with no fork

Make your own crate. The program must have the name `dev-dashboard-server`.

```toml
[[bin]]
name = "dev-dashboard-server"
path = "src/main.rs"

[dependencies]
dev-dashboard-server = { git = "https://github.com/grishatsuker/dev-dashboard" }
```

```rust
mod secret;

fn main() {
    let mut plugins = dev_dashboard::plugins::all();
    plugins.push(Box::new(secret::Secret));
    dev_dashboard::run(plugins)
}
```

In your crate, write `use dev_dashboard::{...}` where the example has `use crate::{...}`.
Install it from the public repository: `SERVER=../my-repo ./install.sh server`.
