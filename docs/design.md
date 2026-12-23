# Dev Dashboard: plugin design

Status: approved and built.

## Intent

Dev Dashboard shows a developer's work beside the Delta window. Today all features sit in one server and one page.
We want each feature to be a plugin, so that we can publish the project on GitHub and other people can use it and add to it.

## Goals

- Each feature is one Rust module that you can read, turn off, or remove alone.
- A person with a Mac, Delta, Rust and `gh` can clone the repository, run one script, and see their own work.
- Company code stays in a private repository, with no fork of the public one.
- The owner's dashboard keeps every feature that it has today.

## Non-goals

- Plugins that load at run time, a plugin store, or plugins in other languages.
- Linux and Windows. The button app uses macOS only.
- Signed or notarized downloads. People build from source.

## What would make this a failure

- A password, token, internal address or personal ID in the public repository or in its git history.
- A plugin interface so general that a small plugin needs much code.

## Approaches

| Approach | Good | Cost |
|---|---|---|
| A folder with a program in any language | No rebuild, no Rust | The core must run programs, and it limits what a plugin can draw |
| **Rust module, compiled in (chosen by the owner)** | Simple, fast, the compiler checks it | A new plugin needs a rebuild |

The core is a library as well as a program. A private repository can use the library, add its own plugins, and build its own server.
Thus the chosen approach does not need a private fork.

## Structure

    dev-dashboard/                  public repository
      server/src/lib.rs             the core: Plugin trait, scans, HTTP, config, helpers
      server/src/main.rs            starts the core with the public plugins
      server/src/plugins/<name>/    mod.rs and page.js for each plugin
      server/page/                  the page frame: header, filter, sections, terminals
      app/                          the button app
      install.sh, uninstall.sh, config.example.toml, README.md, LICENSE

    dev-dashboard-private/          private repository
      src/main.rs                   run(public_plugins() + Clusters)
      src/clusters/                 mod.rs and page.js

The public plugins are modules in one crate. Separate crates add files and give no benefit now.

## The plugin interface

`server/src/lib.rs` has the `Plugin` trait, and `docs/plugins.md` explains it. A plugin can: say which settings are missing,
wait for other plugins, scan a source, add to the Work items, do an action, and add JavaScript to the page.
Only the ID is necessary.

The core keeps the last good data when a scan fails, shows the error, waits after a rate limit, and catches a crash.
A plugin does not repeat that code.

### The Work section

The core owns the list of work items. It calls `work` on each plugin in order.

1. `delta-threads` adds one item for each thread.
2. `github` links PRs to the items, adds items for PRs with no thread, and adds reasons.
3. `jenkins`, `jira` and `claude-tasks` add their data to the items.
4. The core sorts the items. Items that need the user come first.

A reason has a key, a text, a tone and a `notify` flag. The core sends the count and the reasons to the button app.

### The page

Each `page.js` registers functions that return HTML: badges, details, a section, and parts of a PR. Buttons use `data-act` attributes,
so text from outside never becomes code.

## Plugins

| Plugin | Does | On by default | Repository |
|---|---|---|---|
| `delta-threads` | Threads, open a thread in Delta | yes | public |
| `new-thread` | The New thread button. Repository folders come from config | yes | public |
| `github` | PRs, review requests, comments, checks | yes | public |
| `pr-commits` | The number of commits, and the menu to squash them | yes | public |
| `pr-review` | The Review in Delta button | yes | public |
| `claude-tasks` | Stages from the `/task` records | yes, when records exist | public |
| `jira` | Issue status | when configured | public |
| `jenkins` | PR and master builds | when configured | public |
| `clusters` | Lab clusters, terminals | when configured | private |

If Jenkins is off, the `github` plugin shows the check result that GitHub gives.

## Configuration

One file: `~/.config/dev-dashboard/config.toml`. Each plugin has a section with its ID. `enabled = false` turns a plugin off.
If a needed plugin is off, the server starts, turns the dependent plugin off, and says so on the page.

Secrets never go in this file. GitHub uses the login of `gh`. Jira uses the macOS Keychain, and the config holds only the name of the entry.
The dashboard does not read the settings of other tools.

The text of the review request is a setting. The public default is a plain request that needs no skill.
The owner's config keeps `/pr-review-walkthrough`, because that skill uses a company skill.

## Installation

`install.sh` checks the tools, builds, creates the app bundle, writes the two LaunchAgents and starts them.
It uses neutral names (`dev-dashboard.server`, `dev-dashboard.app`, and the bundle name `io.github.dev-dashboard`). `uninstall.sh` removes the same things and keeps the config.
The private repository uses the same script and gives it another server program.
Because the app name changes inside macOS, the owner must grant Accessibility and notifications one more time.

## Security

- The server listens on 127.0.0.1 only. The current checks on each action (custom header, Host) stay in the core, so a plugin cannot forget them.
- A plugin is compiled code with the full access of the user. The README says so.
- The repository starts with a new, clean history. It does not come from the home folder repository.
- Before the first push, we search all files and all commits for private words. The list of words stays outside the repository.

## Checks

- The current unit tests move with their plugins.
- A new test starts the core with two small test plugins: one fails and one crashes. The other sections must still work.
- We run the new server beside the current one and compare the output, as we did for the Rust rewrite.
- We install from a clean clone with only the default config, to see what a new user sees.
- The current version stays installed until the new one passes.

## Order of work

1. Core and interface, with `delta-threads` as the first plugin.
2. The other public plugins, then the page split.
3. Config file and migration.
4. The private repository with `clusters`.
5. Install scripts, README, and the search for private words.
6. The owner looks at the repository. Then we publish it.

## Calls made by the builder

- Project name `dev-dashboard`, MIT license, source in `~/work/dev-dashboard` and `~/work/dev-dashboard-private`.
- TOML for the config, because people can put comments in it.
- Each plugin draws with its own JavaScript, because a fixed set of card types would lose parts of the current page.
