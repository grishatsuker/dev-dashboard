const { esc, badge, ago } = dash;
function badges(p) {
  const b = [p.state === "MERGED" ? badge("ok", "merged") : p.state === "CLOSED" ? badge("dim", "closed") : p.draft ? badge("dim", "draft") : badge("acc", "open"),
    dash.slot("prBadges", p, false)];
  if (p.state === "OPEN") {
    if (p.ci === "FAILURE" || p.ci === "ERROR") b.push(badge("bad", "CI failing"));
    else if (p.ci === "PENDING" || p.ci === "EXPECTED") b.push(badge("work", "CI running"));
    else if (p.ci === "SUCCESS") b.push(badge("ok", "CI ✓"));
    if (p.conflicts) b.push(badge("bad", "conflicts"));
    if (p.decision === "APPROVED") b.push(badge("ok", "approved"));
    else if (p.decision === "CHANGES_REQUESTED") b.push(badge("bad", "changes requested"));
    else if (p.waiting.length) b.push(badge("dim", "waiting on " + p.waiting.join(", ")));
    else if (p.decision === "REVIEW_REQUIRED") b.push(badge("wait", "needs a reviewer"));
  }
  b.push(p.threads === 0 ? badge("dim", "no review comments")
    : p.open ? badge("wait", `${p.open} of ${p.threads} comment threads unresolved`)
    : badge("ok", `all ${p.threads - p.open_bot} comment threads resolved`));
  if (p.open_bot) b.push(badge("dim", `${p.open_bot} open bot thread${p.open_bot > 1 ? "s" : ""}`));
  return b.join("") + p.news.map(n => badge("wait new", `new: ${n.who} ${n.what} ${ago(n.at)} ago`)).join("");
}
const row = p => dash.row("PR", `${dash.link(p.url, `<b>${esc(p.repo)} #${p.number}</b> ${esc(p.title)}`)}
  <span class="muted"> · ${p.author === dash.data("github")?.me ? "mine" : "by " + esc(p.author)} · updated ${ago(p.updated)} ago</span>
  <div class="chips">${badges(p)}</div>`);
/** The PRs of a work item, for the other plugins too. */
dash.prs = item => (dash.data("github")?.all ?? []).filter(p => item.data.github?.includes(p.url));

function section() {
  const list = (dash.data("github")?.all ?? [])
    .filter(p => p.review && p.state === "OPEN" && dash.match(`${p.repo} #${p.number} ${p.title} ${p.author} ${p.keys.join(" ")}`))
    .sort((a, b) => (b.news[0]?.at ?? b.updated).localeCompare(a.news[0]?.at ?? a.updated));
  const cards = list.map(p => {
    const threads = dash.items().filter(w => w.thread && w.data.github?.includes(p.url));
    return dash.card("r:" + p.url, "attn", `<span class="tname">${esc(p.repo)} #${p.number}</span>
      <span class="muted">${esc(p.title)} · by ${esc(p.author)}</span>
      <span class="sigs">${dash.slot("prBadges", p, true)}${badge("bad big", "⚠ review requested")}${dash.slot("prButtons", p)}</span>`,
      `${row(p)}<div class="chips">${threads.map(w => `<a class="th" href="delta://thread/${esc(w.thread)}">${esc(w.name)}</a>`).join("") || '<span class="none">no Delta thread</span>'}</div>`);
  });
  return dash.section("review", "PRs that need my review", cards.length, cards.length, cards.join("") || '<div class="empty">No review requests.</div>');
}
dash.plugin("github", {
  badges: item => dash.prs(item).length ? "" : badge("dim", "no PR"),
  detail: item => dash.prs(item).map(row).join(""),
  section,
});
