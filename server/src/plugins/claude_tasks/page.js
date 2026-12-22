const { esc, badge } = dash;
const of = item => item.data["claude-tasks"];
dash.plugin("claude-tasks", {
  badges(item) {
    const r = of(item);
    return r ? badge(`${r.phase >= r.phases ? "ok" : "acc"} big`, `${r.workflow} ${r.phase}/${r.phases ?? "?"} ${r.phase_name ?? ""}`, { title: `${r.repo}/${r.key}` }) : "";
  },
  detail(item) {
    const r = of(item); if (!r) return "";
    const stages = Array.from({ length: r.phases ?? 0 }, (_, i) => i + 1).map(n =>
      badge(n < r.phase ? "ok" : n === r.phase ? "acc" : "dim", `${n === r.phase ? "▶ " : n < r.phase ? "✓ " : ""}${n}. ${r.names[n - 1] ?? ""}`)).join("");
    return dash.row("TASK", `${esc(r.key)} ${esc(r.title.replace(r.key, "").replace(/^\s*[—:-]\s*/, ""))}
      <span class="muted">· ${esc(r.workflow)} · ${esc(r.repo)} · updated ${dash.ago(r.updated)} ago${r.evidence ? " · evidence" : ""}</span>
      <div class="chips">${stages}</div>${r.last ? `<div class="muted">last: ${esc(r.last)}</div>` : ""}`);
  },
});
