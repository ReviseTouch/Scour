  /* ---------------- the keys ----------------
   * The screen of keys, `KEYMAP` from `021-keymap.js`: drawn in the
   * Keyboard section, which F1 opens. A line that can move takes a click on
   * its keys and then the next press, which the bridge rules on with the
   * window's rules; Esc leaves it as it was. */
  /* What the query understands, under the keys and drawn the same way. */
  const TERMS = /* @TERMS@ */ {};
  /* The line waiting for a press, by id. */
  let KEY_WAITING = "";

  /* A card of terms; the example is a msgid where it holds a word. */
  function termLines(lines) {
    let html = "";
    for (const l of lines) {
      if (l.heading) html += `<div class="kh">${escape_(T(l.heading))}</div>`;
      html += `<div class="kl"><span class="kk">${escape_(T(l.keys))}</span><span class="kw">${escape_(T(l.msgid))}</span></div>`;
    }
    return html;
  }

  function drawKeys() {
    let html = "";
    for (const l of KEYMAP.lines || []) {
      if (l.heading) html += `<div class="kh">${escape_(T(l.heading))}</div>`;
      const waiting = KEY_WAITING === l.id;
      const shown = waiting ? T("press the key…") : l.keys || T("no key");
      const cls = "kk" + (waiting ? " wait" : "") + (!l.keys && !waiting ? " none" : "");
      const keys = l.fixed
        ? `<span class="${cls}">${escape_(shown)}</span>`
        : `<button type="button" class="${cls} move" data-key="${escape_(l.id)}">${escape_(shown)}</button>`;
      const back = l.changed
        ? `<button type="button" class="kback" data-back="${escape_(l.id)}">${escape_(T("Put it back"))}</button>`
        : "";
      html += `<div class="kl">${keys}<span class="kw">${escape_(T(l.msgid))}</span>${back}</div>`;
    }
    document.getElementById("set-shortcuts").innerHTML = html;
    const told = document.getElementById("set-keys-told");
    const t = KEYMAP.told;
    told.hidden = !t;
    if (t) {
      told.classList.toggle("bad", !!t.why);
      told.textContent = t.why
        ? `${t.chord}: ${T(t.why)}`
        : T("{key} was “{what}”; that line has it no more").replace("{key}", t.chord).replace("{what}", T(t.took));
    }
    document.getElementById("set-keys-back-all").hidden = !(KEYMAP.lines || []).some((l) => l.changed);
    document.getElementById("set-terms").innerHTML = termLines(TERMS.lines || []);
    document.getElementById("set-terms-lead").textContent = T(TERMS.lead || "");
    document.getElementById("set-terms-note").textContent = T(TERMS.note || "");
  }
  drawKeys();

  /* Ask the bridge to move a key, or put lines back; it answers with the
     screen and the map as they now stand. */
  async function moveKeys(params) {
    try {
      const r = await fetch(`/api/keys?${new URLSearchParams({ ...params, t: TOKEN })}`, { method: "POST" });
      if (r.ok) KEYMAP = await r.json();
    } catch (_) { /* the table stands as it was */ }
    drawKeys();
  }
  /* The ones moved before, once the page is up. */
  SERVICE.get("keys").then((s) => { KEYMAP = s; drawKeys(); }).catch(() => {});

  document.getElementById("set-shortcuts").addEventListener("click", (e) => {
    const b = e.target.closest("button[data-key]");
    if (b) {
      KEY_WAITING = KEY_WAITING === b.dataset.key ? "" : b.dataset.key;
      drawKeys();
      return;
    }
    const back = e.target.closest("button[data-back]");
    if (back) moveKeys({ reset: back.dataset.back });
  });
  document.querySelector("#set-keys-back-all button").addEventListener("click", () => moveKeys({ reset: "" }));
  /* A click anywhere else lets the waiting line go. */
  document.addEventListener("click", (e) => {
    if (KEY_WAITING && !e.target.closest("button[data-key]")) { KEY_WAITING = ""; drawKeys(); }
  });
  /* The press for the waiting line, before anything else on the page hears
     it: on `window`, captured, ahead of every handler on the document. */
  addEventListener("keydown", (e) => {
    if (!KEY_WAITING) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    if (e.key === "Escape" && !e.ctrlKey && !e.altKey && !e.shiftKey && !e.metaKey) {
      KEY_WAITING = "";
      drawKeys();
      return;
    }
    const chord = chordOf(e);
    if (!chord) return;
    const id = KEY_WAITING;
    KEY_WAITING = "";
    moveKeys({ bind: id, chord });
  }, true);

  /* The row the keys are about: the one with the keyboard, else the one the
     list keeps as current. */
  function keyRow() {
    const a = document.activeElement;
    const own = a && a.closest && a.closest("tr[data-path]");
    if (own && body.contains(own)) return own;
    return (focusPath && [...body.querySelectorAll("tr[data-path]")].find((tr) => pathOf(tr) === focusPath)) || null;
  }

  /* A menu item by its key, about that row, or the selection it is in. */
  function keyAct(act) {
    const tr = keyRow();
    const p = pathOf(tr);
    if (!p) return false;
    const picked = SEL.size > 1 && SEL.has(p) ? [...SEL.keys()] : [p];
    runAct(act, p, tr.__row || null, picked, null);
    return true;
  }

  /* Ctrl+← / Ctrl+→ in the query, the window's `qcaret::term_step`: the
     caret to the end of the term before or after, inside a closing quote;
     past the last term, the end. False where there is nowhere further. */
  function termStep(forward) {
    const v = q.value;
    const c = q.selectionStart ?? v.length;
    const all = terms(v);
    const here = all.find(([a, b]) => a <= c && c <= b);
    const rest = ([a, b]) => (b > a + 1 && v[b - 1] === '"' ? b - 1 : b);
    let at;
    if (forward) {
      const from = here ? here[1] : c;
      const next = all.find(([a]) => a > from);
      if (next) at = rest(next);
      else if (c < v.length) at = v.length;
      else return false;
    } else {
      const before = here ? here[0] : c;
      const prev = [...all].reverse().find(([, b]) => b < before);
      if (!prev) return false;
      at = rest(prev);
    }
    if (LENS) lensClose();
    q.setSelectionRange(at, at);
    paint(q.value);
    return true;
  }

  /* `scour_ui::query::place_up`: the place term one folder wider, and gone
     once there is nothing above it. Null when the query names no place. */
  function placeUp(text) {
    for (const t of placeTerms(text)) {
      if (t.not || (t.field !== "under" && t.field !== "parent")) continue;
      const v = t.value.replace(/\/+$/, "");
      const cut = v.lastIndexOf("/");
      const up = cut === 0 ? "/" : cut > 0 ? v.slice(0, cut) : "";
      const put = up ? t.field + ":" + quoteIf(up) : "";
      return (text.slice(0, t.start) + put + text.slice(t.end)).replace(/\s+/g, " ").trim();
    }
    return null;
  }

  /* The keys that are the whole page's, as they stand. Captured, so a field
     that has focus does not swallow them; each takes only what it is for. */
  document.addEventListener("keydown", (e) => {
    let done = true;
    if (keyIs(e, "keys")) {
      if (!settingsBox.hidden && SECTION === "keys") closeSettings(); else openSettings("keys");
    } else if (keyIs(e, "query")) {
      if (!settingsBox.hidden) closeSettings();
      q.focus();
      q.select();
    } else if (keyIs(e, "past") && e.target !== q) {
      q.focus();
      if (hintBox.hidden) showHistory(); else hideHints();
    } else if (keyIs(e, "details") && (e.key !== "Enter" || document.getElementById("lens").hidden)) {
      const t = document.getElementById("peek-toggle");
      if (t) t.click();
    } else if (keyIs(e, "sidebar")) {
      const hide = document.getElementById("rail-x");
      const show = [document.getElementById("rail-edge"), document.getElementById("rail-back")]
        .find((b) => b && b.offsetParent !== null);
      if (hide && hide.offsetParent !== null) hide.click();
      else if (show) show.click();
    } else if (keyIs(e, "csv")) {
      const b = document.getElementById("csv");
      if (b) b.click();
    } else if (keyIs(e, "reach")) {
      pickReach(ownOnly() ? "" : "mine");
    } else if (keyIs(e, "grep-swap")) {
      /* To the words inside files, opening their line if it is shut; and back. */
      if (grepBar.hidden) setGrepOpen(true);
      else if (document.activeElement === grepInput) q.focus();
      else { grepInput.focus(); grepInput.select(); }
    } else if (keyIs(e, "add-filter")) {
      if (!settingsBox.hidden) closeSettings();
      q.focus();
      tabToEnd();
      lensLaunch();
    } else if (keyIs(e, "add-ext")) {
      if (!settingsBox.hidden) closeSettings();
      openOrFocusLensField("ext");
    } else if ((keyIs(e, "term-prev") || keyIs(e, "term-next")) && e.target === q
               && termStep(keyIs(e, "term-next"))) {
      /* Capsule by capsule, rather than word by word. */
    } else if (keyIs(e, "search-here")) {
      keyAct("search-here");
    } else if (keyIs(e, "search-up")) {
      const up = placeUp(q.value);
      if (up === null) flash(T("the query names no folder"));
      else { q.value = up; render(); }
    } else if (e.altKey && !(e.ctrlKey || e.metaKey) && /^[1-9]$/.test(e.code.replace(/^Digit/, ""))) {
      /* By the key's place, not its character: Alt+1 on a Turkish keyboard is still 1. */
      const th = [...document.querySelectorAll("thead th[data-sort]")][Number(e.code.replace(/^Digit/, "")) - 1];
      if (th) applySortChoice(th.dataset.sort);
    } else {
      done = false;
    }
    if (done) {
      e.preventDefault();
      e.stopPropagation();
    }
  }, true);

  /* A row's own: what the menu prints beside its items. */
  body.addEventListener("keydown", (e) => {
    const tr = e.target.closest("tr[data-path]");
    if (!tr) return;
    let act = "";
    if (keyIs(e, "menu")) {
      /* Under the row, as a right-click on it would: the selection first. */
      e.preventDefault();
      e.stopImmediatePropagation();
      const p = pathOf(tr);
      if (!SEL.has(p)) {
        pickRow(tr, false);
        selAnchor = Number(tr.dataset.i);
        selAnchorPath = p;
        paintSelection();
        drawSelBar();
      }
      focusPath = p;
      MENU_BY_KEY = performance.now();
      const r = tr.getBoundingClientRect();
      openRowMenu({ clientX: r.left + 48, clientY: r.bottom, preventDefault() {} }, p, tr.__row || null, null);
      return;
    }
    if (keyIs(e, "rename")) act = "rename";
    else if (keyIs(e, "copy-name")) act = "copy-name";
    else if (keyIs(e, "copy-path") && !String(getSelection())) act = "copy-path";
    else if (keyIs(e, "copy-folder")) act = "copy-folder";
    if (!act) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    keyAct(act);
  });

  /* Ctrl+A in the query with all of it selected, or nothing in it: every
     row, as the window does. */
  q.addEventListener("keydown", (e) => {
    if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey || e.key.toLowerCase() !== "a") return;
    if (q.value && !(q.selectionStart === 0 && q.selectionEnd === q.value.length)) return;
    e.preventDefault();
    SEL.clear();
    SEL_AT.clear();
    for (const [idx, f] of LIST.rows) {
      const p = joinPath(f.path, f.name);
      SEL.set(p, f);
      SEL_AT.set(p, idx);
    }
    paintSelection();
    drawSelBar();
  });
