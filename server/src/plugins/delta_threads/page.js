// Double-click a card to open its thread. The two clicks also fold and unfold the card, so it ends as it was.
document.addEventListener("dblclick", async e => {
  const id = e.target.closest("details.topic > summary")?.parentNode.dataset.thread;
  if (!id) return;
  e.preventDefault(); window.getSelection()?.removeAllRanges();
  try { await dash.post("delta-threads", "open", { id }); } catch (e) { alert("Could not open the thread in Delta: " + e); }
});
dash.plugin("delta-threads", {
  badges: item => item.thread ? "" : dash.badge("dim", "no thread"),
});
