const WORD = { SUCCESS: ["ok", "✓"], FAILURE: ["bad", "✗"], ERROR: ["bad", "✗"], UNSTABLE: ["wait", "unstable"],
               ABORTED: ["dim", "aborted"], PENDING: ["work", "running"], NOT_BUILT: ["dim", "not built yet"], UNKNOWN: ["dim", "?"] };
function build(p, big, repo) {
  const j = dash.data("jenkins")?.[p.url]; if (!j) return "";
  const [tone, word] = WORD[j.state] ?? ["dim", String(j.state).toLowerCase()];
  const what = j.kind === "master" ? `${p.base ?? "master"}${j.number ? " #" + j.number : ""}${j.exact === false ? " (later build)" : ""}` : "PR";
  return dash.badge(tone + (big ? " big" : ""), `${repo ? `${p.repo}#${p.number} ` : ""}Jenkins ${what} ${word}`, { href: j.url, title: j.error });
}
dash.plugin("jenkins", {
  badges: item => dash.prs(item).map(p => build(p, true, true)).join(""),
  prBadges: (p, big) => build(p, big, false),
});
