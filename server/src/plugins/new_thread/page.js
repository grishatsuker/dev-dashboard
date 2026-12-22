const { $, esc } = dash;
$("tools").insertAdjacentHTML("beforeend", '<button class="b big acc" id="new" title="Start a new Delta thread in one of your repositories">＋ New thread</button>');
$("top").insertAdjacentHTML("beforeend", `<div id="picker" hidden><input id="pq" type="search" placeholder="Repository… (Enter opens the marked one, Esc closes)" autocomplete="off"><div id="plist"></div></div>`);
let repos = [], pick = 0;
const shown = () => { const f = $("pq").value.trim().toLowerCase(); return repos.filter(r => r.where.toLowerCase().includes(f)); };
function draw() {
  const l = shown(); pick = Math.max(0, Math.min(pick, l.length - 1));
  $("plist").innerHTML = l.map((r, i) => `<button data-i="${i}" class="${i === pick ? "on" : ""}"><b>${esc(r.name)}</b><span class="muted">${esc(r.where)}</span>${r.repo ? "<span></span>" : '<span class="b dim" title="Delta imports the repository and may sync it to its cloud">new to Delta</span>'}</button>`).join("")
    || '<div class="empty">No repository matches.</div>';
  $("plist").querySelector(".on")?.scrollIntoView({ block: "nearest" });
}
async function start(r) {
  if (!r) return;
  $("picker").hidden = true;
  try { await dash.post("new-thread", "open", { id: r.path }); } catch (e) { alert("Could not start a thread: " + e); }
}
$("new").onclick = async () => {
  $("picker").hidden = !$("picker").hidden; if ($("picker").hidden) return;
  $("pq").value = ""; pick = 0; $("pq").focus(); draw();
  try { repos = await dash.post("new-thread", "repos"); draw(); } catch (e) { alert("Could not list the repositories: " + e); }
};
$("pq").oninput = () => { pick = 0; draw(); };
$("pq").onkeydown = e => {
  if (e.key === "ArrowDown" || e.key === "ArrowUp") { pick += e.key === "ArrowDown" ? 1 : -1; draw(); e.preventDefault(); }
  else if (e.key === "Enter") start(shown()[pick]);
  else if (e.key === "Escape") $("picker").hidden = true;
};
$("plist").onclick = e => { const b = e.target.closest("button"); if (b) start(shown()[+b.dataset.i]); };
