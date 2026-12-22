const agreed = new Set();  // the panel has no confirm() dialog, so a second click means yes
dash.act("review", (id, btn) => dash.busy(btn, "preparing…", async () => {
  const j = await dash.post("pr-review", "start", { id, confirmed: agreed.has(id) });
  if (j.confirm) { agreed.add(id); alert(j.confirm + " To agree, click the button again."); return "Click again to import and review"; }
  if (j.checkout === false) alert("This repository is not in your repository folders, so the thread has no checkout. The agent will clone it.");
}));
dash.plugin("pr-review", {
  prButtons: p => dash.button("review", p.url, "▶ Review in Delta", "acc", "Opens a Delta thread on the PR's code with the request typed in. Press Enter there to start. A second click opens the same thread."),
});
