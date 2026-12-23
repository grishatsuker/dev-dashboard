const { esc, badge, button } = dash;
let open = null, note = "";  // the PR whose menu is open: it stays open when the page draws again
const agreed = new Set();    // the panel has no confirm() dialog, so a second click means yes
dash.act("commits", url => { open = open === url ? null : url; note = ""; render(); });
dash.act("squash", (arg, btn) => dash.busy(btn, "preparing…", async () => {
  const [id, thread] = JSON.parse(arg), j = await dash.post("pr-commits", "squash", { id, thread, confirmed: agreed.has(id) });
  if (j.confirm) agreed.add(id);
  note = j.confirm ? j.confirm + " To agree, click again." : j.paste ? "The request is on your clipboard. In the thread, press ⌘V, then Enter." : "The request is typed in the new thread. Press Enter there.";
  setTimeout(render);  // after busy() is done with the button
}));

const count = p => `${p.commits} commit${p.commits === 1 ? "" : "s"}`;
function menu(p) {
  const threads = dash.items().filter(w => w.thread && w.data.github?.includes(p.url));
  const item = (thread, name) => button("squash", JSON.stringify([p.url, thread]), `Squash commits and push · ${name}`, "acc", "Asks the agent to make one commit and to replace the branch on GitHub (force push with a lease). Nothing starts before you press Enter.");
  return `<span class="chips" style="flex-basis:100%; justify-content:flex-end"><span class="muted">${esc(p.repo)} #${p.number}:</span>${p.commits > 1
    ? threads.map(t => item(t.thread, `in Δ ${t.name.length > 40 ? t.name.slice(0, 39) + "…" : t.name}`)).join("") + item("", "in a new thread")
    : '<span class="none">one commit, nothing to squash</span>'}${note ? `<span class="b wait" style="white-space:normal">${esc(note)}</span>` : ""}</span>`;
}
dash.plugin("pr-commits", {
  badges(item) {
    const me = dash.data("github")?.me, prs = dash.prs(item).filter(p => p.state === "OPEN" && p.commits), many = dash.prs(item).length > 1;
    const label = p => (many ? `#${p.number}: ` : "") + count(p);
    return prs.map(p => p.author === me ? button("commits", p.url, `${label(p)} ${open === p.url ? "▴" : "▾"}`, p.commits > 1 ? "wait" : "dim", "Commits in this PR") : badge("big dim", label(p))).join("")
      + prs.filter(p => p.url === open && p.author === me).map(menu).join("");
  },
  prBadges: (p, big) => big && p.commits ? badge("big dim", count(p)) : "",
});
