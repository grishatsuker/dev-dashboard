const { esc, badge } = dash;
const TONE = { new: "dim", indeterminate: "work", done: "ok" };
const issue = k => dash.data("jira")?.issues?.[k];
const url = k => { const d = dash.data("jira"); return d && `${d.site}/browse/${k}`; };
const status = k => { const i = issue(k); return badge((i ? TONE[i.cat] ?? "dim" : "dim") + " big", `Jira ${k} · ${i ? i.status : "?"}`, { href: url(k), title: i ? i.summary : "Not found in Jira" }); };
function detail(k) {
  const i = issue(k);
  return dash.row("JIRA", `${url(k) ? dash.link(url(k), `<b>${esc(k)}</b>`) : `<b>${esc(k)}</b>`}${i
    ? ` ${esc(i.summary)}<div class="chips">${badge(TONE[i.cat] ?? "dim", i.status)}${badge("dim", i.assignee ?? "unassigned")}${i.type ? badge("dim", i.type) : ""}</div>`
    : ' <span class="none">not found in Jira</span>'}`);
}
dash.plugin("jira", {
  badges: item => item.keys.map(status).join(""),
  detail: item => item.keys.map(detail).join(""),
  prBadges: (p, big) => big ? p.keys.map(status).join("") : "",
});
