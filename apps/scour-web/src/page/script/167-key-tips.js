  /* ---------------- the keys over what they open ----------------
   * Ctrl or Alt held alone a moment puts each thing's key over its corner:
   * what is left to press, the held key not said (`shortcuts::tip`). Another
   * key pressed with it puts them away until it is let go, so a chord typed
   * at speed never shows them; leaving the page does too. */
  const TIP_HOLD_MS = 400;
  const TIP_AT = [
    ["q-grep", "grep"], ["qadd", "add-filter"], ["q-past", "past"],
    ["settings-btn", "settings"], ["peek-toggle", "details"], ["narrow-rail", "sidebar"],
  ];
  let tipHeld = "", tipPending = "", tipSpent = false, tipTimer = 0;

  /* `shortcuts::tip`: the first key of the line that holds this modifier and
     not the other, less the modifier, Shift written ⇧. */
  function keyTip(id, held) {
    const l = (KEYMAP.lines || []).find((x) => x.id === id);
    if (!l) return "";
    const [want, not] = held === "ctrl" ? ["Ctrl+", "Alt+"] : held === "alt" ? ["Alt+", "Ctrl+"] : [null, null];
    if (!want) return "";
    for (const k of l.keys.split("  ").map((x) => x.trim()).filter(Boolean)) {
      if (k.startsWith(want) && !k.slice(want.length).startsWith(not)) return k.slice(want.length).replace("Shift+", "⇧");
    }
    return "";
  }

  function tipsDraw() {
    for (const el of document.querySelectorAll("[data-tip]")) el.removeAttribute("data-tip");
    if (!tipHeld) return;
    const put = (el, tip) => { if (el && tip && el.offsetParent !== null) el.dataset.tip = tip; };
    for (const [id, line] of TIP_AT) put(document.getElementById(id), keyTip(line, tipHeld));
    put(document.querySelector("#stabs .tabplus"), keyTip("tab-new", tipHeld));
    /* Alt+1 … 9 sort by the headings that sort, counted as the key counts them. */
    if (tipHeld === "alt") {
      [...document.querySelectorAll("thead th[data-sort]")].slice(0, 9).forEach((th, i) => put(th, String(i + 1)));
    }
  }

  function tipsAway() {
    clearTimeout(tipTimer);
    tipPending = "";
    if (tipHeld) { tipHeld = ""; tipsDraw(); }
  }

  function tipsWatch(e) {
    const ctrl = e.ctrlKey || e.metaKey;
    const held = ctrl && !e.altKey ? "ctrl" : e.altKey && !ctrl ? "alt" : "";
    if (!KEY_ALONE.includes(e.key)) {
      if (e.type === "keydown") {
        if (tipPending) tipSpent = true;
        tipsAway();
      }
      return;
    }
    if (!held) { tipSpent = false; tipsAway(); return; }
    if (tipSpent || tipPending === held) return;
    tipsAway();
    tipPending = held;
    tipTimer = setTimeout(() => { tipHeld = held; tipsDraw(); }, TIP_HOLD_MS);
  }
  document.addEventListener("keydown", tipsWatch, true);
  document.addEventListener("keyup", tipsWatch, true);
  addEventListener("blur", () => { tipSpent = false; tipsAway(); });
