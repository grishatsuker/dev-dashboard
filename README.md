# Dev Dashboard

A panel beside the Delta (by Zed) window that shows all your work in one place: threads, pull requests, CI and tickets.
A button on Delta's edge shows how many things need you.

- **Work:** each Delta thread with its PRs, CI and tickets. The ones that need you come first.
- **CI on my PRs:** how many fail, run and pass. Click a count to see only that work.
- **Update branch:** a badge on an approved PR that only waits for a branch update.
- **Links:** each card has buttons that open its PR on GitHub, its Jira ticket and its Jenkins build.
- **PRs that need my review:** one click opens a Delta thread on the PR's code.
- **New thread:** pick one of your repositories.
- **Notifications:** a macOS notification when something new happens on a PR.

Everything runs on your Mac. The server listens on 127.0.0.1 only.

## Install

You need macOS, Delta, [Rust](https://rustup.rs), and [`gh`](https://cli.github.com) with a login.

    git clone https://github.com/grishatsuker/dev-dashboard
    cd dev-dashboard
    ./install.sh

macOS asks for two permissions:

- **Accessibility** lets the app make the Delta window narrower, so that the panel fits beside it. Without it, the panel covers part of Delta.
- **Notifications** are for news on your PRs. macOS asks in a banner that goes away soon. If you miss it, allow Dev Dashboard in System Settings > Notifications.

An update of the button app can make macOS ask for Accessibility again, because the app has no developer signature.
`./install.sh server` updates only the server and does not cause this. `./uninstall.sh` removes everything except your config.

## Use

- Click the button, or press Ctrl+Option+D, to show or hide the panel. Drag the button to change the width.
- Right-click the button for sizes, reload and quit.
- Double-click a thread to open it in Delta.

## Plugins

| Plugin | Shows | On |
|---|---|---|
| `delta-threads` | Your Delta threads | always |
| `new-thread` | The New thread button | always |
| `github` | PRs, review requests, comments, checks | always |
| `pr-commits` | The number of commits in each PR. On your own PR it is a menu: ask an agent to squash the commits and push | always |
| `pr-review` | The Review in Delta button | always |
| `claude-tasks` | The stage of each gated workflow record in `~/.claude/task-records` | when that folder exists |
| `jira` | Issue status | when you configure it |
| `jenkins` | PR builds, and the build after a merge | when you configure it |

Settings are in `~/.config/dev-dashboard/config.toml`. [config.example.toml](config.example.toml) explains each one.

**Write your own:** a plugin is one Rust file and an optional JavaScript file. See [docs/plugins.md](docs/plugins.md).
You can keep private plugins in your own repository, with no fork.

**Warning:** a plugin is code that runs with your full access. Read a plugin before you install it.

## License

MIT
