  /* ---------------- the keys ----------------
   * `scour_ui::shortcuts` for this page: the bridge writes the lines in, so
   * the window and this page show one table, and the menu's printed keys are
   * checked against it. Drawn in the Keyboard section; F1 opens it. */
  const KEY_LINES = /* @KEYS@ */ [];
  const keysBox = document.getElementById("set-shortcuts");

  function drawKeys() {
    let html = "";
    for (const l of KEY_LINES) {
      if (l.heading) html += `<div class="kh">${escape_(T(l.heading))}</div>`;
      html += `<div class="kl"><span class="kk">${escape_(l.keys)}</span><span class="kw">${escape_(T(l.msgid))}</span></div>`;
    }
    keysBox.innerHTML = html;
  }
  drawKeys();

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

  /* The keys that are the whole page's. Captured, so a field that has focus
     does not swallow them; each takes only what it is for. */
  document.addEventListener("keydown", (e) => {
    const ctrl = e.ctrlKey || e.metaKey;
    const k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    let done = true;
    if (k === "F1" || (ctrl && !e.altKey && k === "/")) {
      if (!settingsBox.hidden && SECTION === "keys") closeSettings(); else openSettings("keys");
    } else if (k === "F3" || (ctrl && !e.altKey && !e.shiftKey && k === "f")) {
      if (!settingsBox.hidden) closeSettings();
      q.focus();
      q.select();
    } else if (ctrl && !e.altKey && k === "h") {
      q.focus();
      if (hintBox.hidden) showHistory(); else hideHints();
    } else if (e.altKey && !ctrl && (k === "p" || (k === "Enter" && document.getElementById("lens").hidden))) {
      const t = document.getElementById("peek-toggle");
      if (t) t.click();
    } else if (ctrl && !e.altKey && k === "b") {
      const hide = document.getElementById("rail-x");
      const show = [document.getElementById("rail-edge"), document.getElementById("rail-back")]
        .find((b) => b && b.offsetParent !== null);
      if (hide && hide.offsetParent !== null) hide.click();
      else if (show) show.click();
    } else if (ctrl && !e.altKey && k === "s") {
      const b = document.getElementById("csv");
      if (b) b.click();
    } else if (e.altKey && !ctrl && k === "ArrowRight") {
      keyAct("search-here");
    } else if (e.altKey && !ctrl && k === "ArrowLeft") {
      const up = placeUp(q.value);
      if (up === null) flash(T("the query names no folder"));
      else { q.value = up; render(); }
    } else if (e.altKey && !ctrl && /^[1-9]$/.test(e.code.replace(/^Digit/, ""))) {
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
    const ctrl = e.ctrlKey || e.metaKey;
    const k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    let act = "";
    if ((k === "F10" && e.shiftKey) || k === "ContextMenu") {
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
    if (k === "F2") act = "rename";
    else if (ctrl && !e.altKey && k === "c" && !String(getSelection())) act = e.shiftKey ? "copy-name" : "copy-path";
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
      const p = f.path + "/" + f.name;
      SEL.set(p, f);
      SEL_AT.set(p, idx);
    }
    paintSelection();
    drawSelBar();
  });
