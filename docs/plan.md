# Plugin implementation plan

Goal: move each feature of Dev Dashboard into a compiled-in plugin. Spec: `docs/design.md`.

## Constraints

- macOS only. The server listens on 127.0.0.1 only. The core checks each action, not the plugins.
- No secret, internal address or personal ID in this repository.

## Review focus

1. A plugin fails or crashes: the other sections still work. Test: `one_bad_plugin_does_not_stop_the_others`.
2. The config has a typing error or an unknown plugin name: the server starts and the page says what is wrong. Test: `config_problems_become_notices`.
3. A needed plugin is off: the dependent plugin goes off with a notice. Same test.
4. The network is down at login, then comes back: no flood of notifications. Test: `a_source_that_just_loaded_is_not_news`.
5. Text from a PR title goes into the page: it must not run as code. The page uses `data-act` attributes, not inline handlers.

## Tasks

- [x] 1. Core: `Plugin`, `Cx`, `Item`, `Reason`, scans, HTTP, config, page frame. Tests: focus 1, 2, 3.
- [x] 2. Public plugins: `delta-threads`, `new-thread`, `github`, `pr-review`, `claude-tasks`, `jira`, `jenkins`. The old tests move with them.
- [x] 3. Button app: new feed format. Test: focus 4.
- [x] 4. Private repository with `clusters`, built on the library.
- [x] 5. Compare with the running version. Then `install.sh`, `uninstall.sh`, README, clean-clone test, search for private words.
