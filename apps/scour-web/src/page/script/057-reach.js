  /* ---------------- whose files ----------------
   * The switch at the start of the line under the query: a person's own files,
   * or everything indexed. The service keeps the choice and reads every query
   * by it; this draws it, and how many more the whole system holds. */
  const reachBox = document.getElementById("reach");
  const elsewhereBox = document.getElementById("elsewhere");
  const REACH_WORDS = [["mine", "My files",
    "Your own files: without the system's, programs' and caches' files, or what builds leave"],
  ["", "Whole system", "Everything in the index, the system's files too"]];
  let ELSEWHERE = null;
  /* The choice moved: the same words are a new question to the next `render`. */
  let REACH_MOVED = false;

  const ownOnly = () => !!KEPT && KEPT.reach === "mine";

  function drawReach() {
    const now = ownOnly() ? "mine" : "";
    const n = ELSEWHERE && ELSEWHERE.total
      ? (ELSEWHERE.capped ? fmt(ELSEWHERE.total) + "+" : "+" + fmt(ELSEWHERE.total)) : "";
    reachBox.innerHTML = REACH_WORDS.map(([v, word, note]) =>
      '<button type="button" role="radio" tabindex="-1" data-v="' + v + '" aria-checked="' + (v === now) +
      '" class="' + (v === now ? "on" : "") + '" title="' + escape_(T(note)) + '">' + escape_(T(word)) +
      (v === "" && n ? "<b>" + n + "</b>" : "") + "</button>").join("");
  }

  /* What a search left out, on the switch and in an empty list's place. */
  function offerElsewhere(found, total) {
    ELSEWHERE = found || null;
    drawReach();
    elsewhereBox.hidden = !(ELSEWHERE && ELSEWHERE.total) || total !== 0;
    if (elsewhereBox.hidden) return;
    document.getElementById("elsewhere-said").textContent =
      T("None of your files; {n} in the whole system.", { n: fmt(ELSEWHERE.total) + (ELSEWHERE.capped ? "+" : "") });
  }

  function pickReach(v) {
    KEPT = { ...(KEPT || {}), reach: v };
    drawReach();
    SERVICE.saveSettings({ reach: v }).then(() => {
      REACH_MOVED = true;
      render();
    });
  }

  reachBox.addEventListener("mousedown", (e) => e.preventDefault());
  reachBox.addEventListener("click", (e) => {
    const b = e.target.closest("button[data-v]");
    if (b && b.dataset.v !== (ownOnly() ? "mine" : "")) pickReach(b.dataset.v);
  });
  document.getElementById("elsewhere-show").addEventListener("click", () => {
    pickReach("");
    q.focus();
  });
