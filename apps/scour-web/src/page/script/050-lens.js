  /* ---------------- the lens ----------------
   * What the term under the caret can become, in a short list under it, each
   * choice with the number of results it would leave. It never takes the
   * keyboard: the arrows choose, Tab writes and stays, Enter writes and
   * closes, Escape closes. A choice is a replacement of one term, so the
   * query stays the one thing the window holds. `scour_ui::lens` is the same
   * list for the window; the two are kept alike by hand. */
  const lensBox = document.getElementById("lens");
  let LENS = null;
  let lensGen = 0, lensStop = null;
  /* Answers already had this time the lens was open: a folder walked once is
     not walked again on the way back up. */
  const lensSeen = new Map();

  const LENS_FIELDS = {
    under: "under", in: "under", altinda: "under",
    parent: "parent", child: "parent", children: "parent",
    dm: "dm", modified: "dm", size: "size", empty: "empty", bos: "empty",
    kind: "kind", type: "kind", tur: "kind", "t\u00fcr": "kind",
    ext: "ext", content: "content", text: "content", icerik: "content", "i\u00e7erik": "content",
    fuzzy: "fuzzy", typo: "fuzzy", benzer: "fuzzy", letters: "letters", harfler: "letters",
    zip: "zip", arsivde: "zip", "ar\u015fivde": "zip", inzip: "zip", zipte: "zip", ziponly: "zip",
    withzip: "zip", allzip: "zip", arsivdahil: "zip", "ar\u015fivdahil": "zip",
  };
  /* `scour_ui::lens::LAUNCH`: field, label, about, group, the capsule's picture. */
  const LENS_LAUNCH = [
    ["under", "Location", "which disk, which folder", "narrow", "folder"],
    ["dm", "Modified", "when it last changed", "narrow", "clock"],
    ["kind", "Type", "document, code, image…", "narrow", "shapes"],
    ["ext", "Extension", "pdf, rs, docx…", "narrow", "ext"],
    ["size", "Size", "how big", "narrow", "size"],
    ["fuzzy", "Similar spelling", "one letter off still matches", "how", "approx"],
    ["content", "Inside", "looks inside the file, not at its name", "how", "read"],
    ["zip", "ZIP contents", "only entries inside real .zip archives", "how", "archive"],
  ];
  const LENS_TIMES = [
    ["today", "today"], ["yesterday", "yesterday"], ["7d", "last 7 days"],
    ["30d", "last 30 days"], ["1y", "last year"],
  ];
  const LENS_SIZES = [
    ["<100kb", "under 100 KB"], ["100kb..10mb", "100 KB to 10 MB"],
    ["10mb..1gb", "10 MB to 1 GB"], [">1gb", "over 1 GB"],
  ];
  /* Counting a query with `content:` in it would start reading files — with
     something in it: an empty `content:""` is left out of the search. */
  const READS = /(^|[\s|(])!?(content|text|icerik|i\u00e7erik):(?!\s|$|[|)]|"\s*("|$))/i;
  const COUNT_CAP = 100000;

  /* The term the caret is in or just after, read as `scour_ui::lens::term`. */
  function lensTerm(text, caret) {
    const hit = terms(text).find(([a, b]) => caret > a && caret <= b);
    if (!hit) return null;
    const [a, b] = hit;
    const raw = text.slice(a, b);
    const not = raw.startsWith("!");
    const body = not ? raw.slice(1) : raw;
    const sp = body.startsWith('"') ? null : fieldSplit(body);
    const f = sp ? LENS_FIELDS[fold(sp[0])] || null : null;
    const value = (sp ? sp[1] : body).replace(/^"|"$/g, "");
    return { a, b, raw, not, field: f, named: !!sp, value };
  }

  function lensKindOf(t) {
    if (/^!?:\./.test(t.raw)) return null; /* `:.pdf`, an extension being typed: `lens::lens_of` */
    if (/^:[^:]*$/.test(t.raw)) return "launch";
    switch (t.field) {
      case "under": case "parent": return "place";
      case "dm": return "time";
      case "size": case "empty": return "size";
      case "kind": return "kind";
      case "ext": return "ext";
      case "content": return "content";
      case "fuzzy": case "letters": return "word";
    }
    if (t.named) return null;
    return [...t.value].length >= 2 ? "word" : null;
  }

  /* `lens::quoted`: quoted when a space, `|` or `;` would cut it. */
  const quoteIf = (v) => (/[\s|;]/.test(v) ? '"' + v + '"' : v);
  const neg = (t) => (t.not ? "!" : "");
  /* A path as a person writes it: under the home folder, with `~`. */
  const homeForm = (p) => (HOME && (p === HOME || p.startsWith(HOME + "/")) ? "~" + p.slice(HOME.length) : p);
  const fullForm = (p) => (HOME && (p === "~" || p.startsWith("~/")) ? HOME + p.slice(1) : p);
  function placeParts(v) {
    const i = v.lastIndexOf("/");
    if (i < 0) return ["", v];
    if (i === 0) return ["/", v.slice(1)];
    return [v.slice(0, i), v.slice(i + 1)];
  }

  function lensClose() {
    LENS = null;
    lensGen++;
    if (lensStop) lensStop.abort();
    PANEL = null;
    lensBox.hidden = true;
    lensBox.innerHTML = "";
    q.setAttribute("aria-expanded", String(!hintBox.hidden));
  }

  /* The caret only rests on a capsule's part: its lens waits for a press. */
  function restsOnCapsule(caret) {
    const t = placeTermAt(q.value, caret);
    return !!t && capsuleRests(q.value, t, queryCaret());
  }

  /* Open, follow or close the lens for where the caret now is. `asked` is a
     click on the term or Ctrl+Space; otherwise a lens opens by itself only
     at the end of a filter being typed, never for a plain word. */
  function lensSync(asked) {
    if (document.activeElement !== q || q.selectionStart !== q.selectionEnd) { lensClose(); return; }
    const caret = q.selectionStart;
    const t = lensTerm(q.value, caret);
    const kind = t && lensKindOf(t);
    const keep = LENS && t && LENS.a === t.a;
    // By itself only at the end of a filter, and never over a capsule's part at rest.
    const by = !!t && kind !== "word" && caret === t.b && !restsOnCapsule(caret);
    if (!kind || !(asked || keep || by)) { lensClose(); return; }
    const sel = keep && LENS.kind === kind ? LENS.sel : 0;
    const opening = kind === "place" && LENS?.kind !== "place";
    // A panel stays the same opening while its own presses rewrite the text.
    const panel = PANEL_OF[kind];
    const fresh = panel && !(PANEL && PANEL.name === panel && (keep || panelHolding));
    if (!panel) PANEL = null;
    LENS = { kind, a: t.a, b: t.b, term: t, sel, items: LENS?.items || [], title: "", foot: "" };
    if (opening) placeOpen();
    if (fresh) panelOpen(panel, t);
    hideHints();
    lensFill();
  }

  /* `:` on its own, or the + in the box: the launcher at the caret. */
  function lensLaunch() {
    q.focus();
    // A `:` already waiting is opened, not joined by another.
    const open = terms(q.value).find(([a, b]) => /^:[^:]*$/.test(q.value.slice(a, b)));
    if (open) {
      q.setSelectionRange(open[1], open[1]);
      lensSync(true);
      return;
    }
    const c = q.selectionStart ?? q.value.length;
    const v = q.value;
    const lead = c > 0 && !/\s/.test(v[c - 1]) ? " " : "";
    const tail = c < v.length && !/\s/.test(v[c]) ? " " : "";
    q.value = v.slice(0, c) + lead + ":" + tail + v.slice(c);
    q.setSelectionRange(c + lead.length + 1, c + lead.length + 1);
    render();
    lensSync(true);
  }

  function lensItems() {
    const t = LENS.term;
    const L = (label, hint, term, more) => Object.assign({ label: T(label), hint, term, n: null }, more || {});
    switch (LENS.kind) {
      case "launch": {
        LENS.title = T("Add a filter");
        LENS.foot = T("Type a few letters to narrow it. Enter starts the filter.");
        return launchRows(q.value, t.raw).map((r) =>
          L(r.label, T(r.about), r.field + ":", { launch: true, field: r.field, icon: r.icon, key: r.key, held: r.held, group: r.heading ? T(r.heading) : "" }));
      }
      case "word": {
        const v = t.value;
        LENS.title = T("How “{w}” is read", { w: v });
        LENS.foot = T("Only this word changes. Every word at once: Settings → Searching.");
        const out = [L("as typed", "", neg(t) + quoteIf(v), { count: true })];
        if (quoteIf(v) === v) {
          out.push(L("a letter off still matches", "fuzzy:", neg(t) + "fuzzy:" + v, { count: true }));
          out.push(L("these letters in this order", "letters:", neg(t) + "letters:" + v, { count: true }));
        }
        out.push(L("inside the files", "content:", neg(t) + 'content:"' + v + '"', { reads: true }));
        out.push(L(t.not ? "stop excluding it" : "exclude it", "!", (t.not ? "" : "!") + quoteIf(v), { count: true }));
        return out;
      }
      case "content": {
        const v = t.value;
        LENS.title = T("Inside the files");
        LENS.foot = T("Only the files the rest of the query names are read: narrow the place and the type first.");
        return [
          L("inside the files", "content:", neg(t) + 'content:"' + v + '"', { reads: true }),
          L("in names instead", "", neg(t) + quoteIf(v), { count: true }),
        ];
      }
      case "place": return lensPlaceItems();
    }
    return [];
  }

  /* Fill the list now, then ask the service for what it lacks: the counts,
     the folder's own folders, the disks. One answer at a time per lens. */
  function lensFill() {
    if (!LENS) return;
    const mine = ++lensGen;
    if (lensStop) lensStop.abort();
    lensStop = new AbortController();
    const signal = lensStop.signal;
    if (PANEL) {
      LENS.items = [];
      lensDraw();
      panelFill();
      return;
    }
    const t = LENS.term;
    const rest = (q.value.slice(0, t.a) + q.value.slice(t.b)).replace(/\s+/g, " ").trim();
    const live = () => LENS && mine === lensGen;
    LENS.items = lensItems();
    lensDraw();
    const cache = (key, ask) => {
      if (lensSeen.has(key)) return Promise.resolve(lensSeen.get(key));
      return ask().then((r) => { lensSeen.set(key, r); return r; });
    };
    const again = () => { if (live()) { LENS.items = lensItems(); lensDraw(); lensCounts(rest, mine, signal); } };
    if (LENS.kind === "place") {
      const [activeBase] = placeViewAt(t);
      LENS.placeDir = activeBase;
      const scoped = READS.test(rest) ? "" : withoutPlaces(q.value);
      LENS.disks = lensSeen.get("volumes") || null;
      LENS.sources = lensSeen.get("sources") || null;
      LENS.usage = lensSeen.get("usage " + activeBase + " " + scoped) || null;
      LENS.tree = lensSeen.get("tree " + activeBase) || null;
      again();
      placeCount();
      if (!LENS.disks) {
        cache("volumes", () => SERVICE.volumes().then((r) => r.disks || []))
          .then((d) => { placeHeard(d, null); if (live()) { LENS.disks = d; again(); placeCount(); } })
          .catch(() => {});
      }
      if (!LENS.sources) {
        cache("sources", () => SERVICE.sources().then((r) => r.sources || []))
          .then((s) => { placeHeard(null, s); if (live()) { LENS.sources = s; again(); placeCount(); } })
          .catch(() => { if (live()) { LENS.sources = []; again(); } });
      }
      if (!LENS.usage) {
        cache("usage " + activeBase + " " + scoped, () => SERVICE.get("usage", { path: activeBase, top: 60, q: scoped }, signal))
          .then((r) => { if (live()) { LENS.usage = r; again(); } })
          .catch(() => { if (live()) { LENS.usage = { root: { bytes: 0, files: null }, children: [] }; again(); } });
      }
      if (!LENS.tree) {
        cache("tree " + activeBase, () => SERVICE.tree(activeBase, signal).then((r) => r.dirs || []))
          .then((d) => { if (live()) { LENS.tree = d; again(); } })
          .catch(() => { if (live()) { LENS.tree = []; again(); } });
      }
      return;
    }
    lensCounts(rest, mine, signal);
  }

  /* Each choice's number: the query with that term in place of this one. */
  function lensCounts(rest, mine, signal) {
    if (READS.test(rest)) return;
    for (const it of LENS.items) {
      if (!it.count) continue;
      const whole = (rest ? rest + " " : "") + it.term;
      const key = "count " + whole;
      const done = (n) => {
        if (!LENS || mine !== lensGen) return;
        it.n = n;
        lensDraw();
      };
      if (lensSeen.has(key)) { done(lensSeen.get(key)); continue; }
      SERVICE.get("count", { q: whole, cap: COUNT_CAP }, signal)
        .then((r) => { const n = r.capped ? -r.total : r.total; lensSeen.set(key, n); done(n); })
        .catch(() => {});
    }
  }

  function lensWriteRaw(text, keepOpen, caretIn) {
    if (!LENS) return;
    const { a, b } = LENS;
    const v = q.value;
    const tail = !keepOpen && !/\s/.test(v[b] || "") ? " " : "";
    q.value = v.slice(0, a) + text + tail + v.slice(b);
    const caret = caretIn ?? (a + text.length + tail.length);
    q.setSelectionRange(caret, caret);
    render();
    if (keepOpen) lensSync(true); else lensClose();
  }

  function lensWordGlobalHtml() {
    if (LENS.kind !== "word") return "";
    const typos = (KEPT && KEPT.typos) || "";
    const exactAcc = !!(KEPT && KEPT.accents_exact);
    return '<div class="lw-global">' +
      '<span>' + escape_(T("Typing mistakes")) + ': <span class="lw-pills">' +
      '<button type="button" class="' + (typos === "" ? "on" : "") + '" data-wtypos="">' + escape_(T("Offer")) + "</button>" +
      '<button type="button" class="' + (typos === "always" ? "on" : "") + '" data-wtypos="always">' + escape_(T("Always")) + "</button>" +
      '<button type="button" class="' + (typos === "off" ? "on" : "") + '" data-wtypos="off">' + escape_(T("Off")) + "</button>" +
      "</span></span>" +
      '<span>' + escape_(T("Ignore accents")) + ': <span class="lw-pills">' +
      '<button type="button" class="' + (!exactAcc ? "on" : "") + '" data-wacc="0">' + escape_(T("Always")) + "</button>" +
      '<button type="button" class="' + (exactAcc ? "on" : "") + '" data-wacc="1">' + escape_(T("Exact")) + "</button>" +
      "</span></span></div>";
  }

  function lensDraw() {
    if (!LENS || (!PANEL && LENS.kind !== "place" && !LENS.items.length)) { lensBox.hidden = true; return; }
    lensBox.classList.toggle("lens-place", LENS.kind === "place");
    lensBox.classList.toggle("lens-band", !!PANEL && PANEL.name !== "type");
    lensBox.classList.toggle("lens-type", !!PANEL && PANEL.name === "type");
    if (PANEL) {
      lensBox.innerHTML = panelHtml();
    } else if (LENS.kind === "place") {
      placeDraw();
    } else if (LENS.kind === "launch") {
      LENS.sel = Math.max(0, Math.min(LENS.sel, LENS.items.length - 1));
      /* The key that opens this list, where the numbers would stand. */
      lensBox.innerHTML = '<div class="lhead"><b>' + escape_(LENS.title) + "</b><span>" +
        escape_(menuKey("add-filter", "")) + "</span></div>" +
        launchHtml(LENS.items, LENS.sel) + '<div class="lfoot">' + escape_(LENS.foot) + "</div>";
    } else {
      const its = LENS.items;
      LENS.sel = Math.max(0, Math.min(LENS.sel, its.length - 1));
      const peak = Math.max(1, ...its.map((i) => Math.abs(i.n || 0)));
      const num = (n) => (n === null || n === undefined ? "" : n < 0 ? fmt(-n) + "+" : fmt(n));
      lensBox.innerHTML =
        '<div class="lhead"><b>' + escape_(LENS.title) + "</b>" +
        (its.some((i) => i.count || i.n !== null && i.n !== undefined) ? "<span>" + escape_(T("results it would leave")) + "</span>" : "") + "</div>" +
        its.map((it, i) =>
          (it.group ? '<div class="lgroup">' + escape_(it.group.trim()) + "</div>" : "") +
          '<div class="lopt' + (i === LENS.sel ? " on" : "") + (it.n === 0 ? " zero" : "") + (it.wait ? " wait" : "") +
          '" role="option" data-i="' + i + '" aria-selected="' + (i === LENS.sel) + '">' +
          '<span class="l">' + escape_(it.label) + (it.hint ? "<small>" + escape_(it.hint) + "</small>" : "") + "</span>" +
          (it.reads ? '<span class="r">' + escape_(T("reads files")) + "</span>"
            : it.n === null || it.n === undefined ? (it.count ? '<span class="b"></span><span class="c">…</span>' : "")
            : '<span class="b"><i style="width:' + Math.round(100 * Math.abs(it.n) / peak) + '%"></i></span><span class="c">' + num(it.n) + "</span>") +
          "</div>").join("") +
        lensWordGlobalHtml() +
        '<div class="lfoot">' + escape_(LENS.foot) + "</div>";
    }
    lensBox.hidden = false;
    q.setAttribute("aria-expanded", "true");
    /* At the term's first letter; under the line it ends on, or under the
       whole bar once the query wraps, so no line of it is hidden. */
    const el = termEl(LENS.a);
    const box = qfield.getBoundingClientRect();
    const rects = el ? [...el.getClientRects()] : [];
    const r = rects[rects.length - 1];
    const left = r ? Math.min(rects[0].left, r.left) - box.left : 0;
    const bar = q.closest(".qline").getBoundingClientRect();
    const wraps = q.offsetHeight > 1.5 * (parseFloat(getComputedStyle(qfield).getPropertyValue("--q-lh")) || 36);
    const top = r && !wraps ? r.bottom - box.top + 8 : bar.bottom - box.top + 6;
    lensBox.style.left = Math.max(-box.left + 12, Math.min(left, innerWidth - box.left - lensBox.offsetWidth - 14)) + "px";
    lensBox.style.top = top + "px";
    lensBox.style.setProperty("--lens-room", Math.max(160, innerHeight - box.top - top - 12) + "px");
    const on = lensBox.querySelector(".lopt.on, .pp .kb");
    if (on) on.scrollIntoView({ block: "nearest" });
    if (PANEL) panelMeasure();
  }

  /* Write a choice. `stay` (Tab) keeps the lens open: a list takes another
     value, a folder is gone into. */
  function lensChoose(i, stay) {
    if (!LENS) return;
    const it = LENS.items[i];
    if (!it || it.wait) return;
    if (it.tile !== undefined) { placeTile(it.tile, Pick.Only, !stay); return; }
    const { a, b } = LENS;
    const v = q.value;
    // A filter the query already holds is gone into, not written twice.
    const held = it.launch && it.held && intoHeld(v, a, b, it.field);
    if (held) {
      lensClose();
      q.value = held.text;
      q.setSelectionRange(held.caret, held.caret);
      render();
      lensSync(true);
      return;
    }
    let text = it.term;
    let caretIn = null;
    // What the files hold is not a filter in the query but the line under
    // the field: the `:` that asked goes, and that line opens.
    if (it.launch && text === "content:") {
      lensClose();
      q.value = v.slice(0, a) + v.slice(b);
      q.setSelectionRange(a, a);
      render();
      setGrepOpen(true);
      return;
    }
    const deeper = stay && it.dir;
    if (deeper) text = text.replace(/"$/, "") + (text.endsWith('"') ? '/"' : "/");
    const keep = (it.launch && it.field !== "zip") || (stay && (it.stays || deeper));
    const tail = !keep && !/\s/.test(v[b] || "") ? " " : "";
    q.value = v.slice(0, a) + text + tail + v.slice(b);
    const caret = caretIn ?? (a + text.length - (deeper && text.endsWith('"') ? 1 : 0) + tail.length);
    q.setSelectionRange(caret, caret);
    render();
    if (keep) {
      if (LENS && (it.launch || deeper)) LENS.sel = 0;
      lensSync(true);
    } else {
      lensClose();
    }
  }

  /* The launcher shut without a choice: a lone `:` it left goes with it. */
  function dropLauncher() {
    const v = q.value;
    const t = terms(v).find(([a, b]) => v.slice(a, b) === ":");
    lensClose();
    if (!t) return;
    let [a, b] = t;
    if (v[b] === " ") b++; else if (v[a - 1] === " ") a--;
    q.value = v.slice(0, a) + v.slice(b);
    q.setSelectionRange(a, a);
    render();
  }

  let lastQueryCaret = 0, queryPressing = false, clampingSel = false;

  function clampQuerySelection() {
    if (clampingSel) return false;
    const v = q.value;
    const a = q.selectionStart ?? 0, c = q.selectionEnd ?? 0;
    const back = q.selectionDirection === "backward";
    if (a === c) {
      for (const [ta, tb] of terms(v)) {
        const head = capHeadOf(v, ta, tb);
        if (head < 0) continue;
        const entry = head < tb && v[head] === '"' ? head + 1 : head;
        if ((queryPressing ? c >= ta : c > ta) && c < entry) {
          const to = !queryPressing && lastQueryCaret >= entry && c < lastQueryCaret ? ta : entry;
          clampingSel = true;
          q.setSelectionRange(to, to);
          clampingSel = false;
          lastQueryCaret = to;
          return true;
        }
      }
      lastQueryCaret = c;
      return false;
    }
    let lo = a, hi = c;
    for (const [ta, tb] of terms(v)) {
      const head = capHeadOf(v, ta, tb);
      if (head < 0) continue;
      if (lo < head && hi > ta) {
        lo = Math.min(lo, ta);
        hi = Math.max(hi, tb);
      }
    }
    if (lo !== a || hi !== c) {
      clampingSel = true;
      q.setSelectionRange(lo, hi, back ? "backward" : "forward");
      clampingSel = false;
      lastQueryCaret = back ? lo : hi;
      return true;
    }
    lastQueryCaret = back ? a : c;
    return false;
  }

  /* A part of a Location capsule, or a value of a list one, taken out by Backspace or Delete. */
  function placeKeyed(back) {
    const done = placeCapKey(back) || listCapKey(back);
    if (!done) return false;
    q.value = done[0];
    q.setSelectionRange(done[1], done[1]);
    lastQueryCaret = done[1];
    lensClose();
    render();
    return true;
  }

  /* A capsule taken out whole, as `lens::remove_term`: one space, or the `|`
     of its run, goes with it. */
  function takeCap(v, ta, tb) {
    const pt = placeTerms(v).find((x) => x.start === ta);
    let a = ta, b = tb;
    if (v[b] === " ") b++; else if (v[a - 1] === " ") a--;
    if (pt) [q.value, a] = placeRemove(v, pt);
    else q.value = v.slice(0, a) + v.slice(b);
    q.setSelectionRange(a, a);
    lastQueryCaret = a;
    lensClose();
    render();
    return true;
  }

  /* Ctrl+Backspace in a capsule, by stages, as `frame::backspace_word`: the
     word of its value before the caret, the frame kept; the capsule once it
     is empty. The browser's word ran over `ext:` and took the capsule. */
  function frameBackspaceWord() {
    if (placeKeyed(true)) return true;
    const c = q.selectionStart, v = q.value;
    for (const [ta, tb] of terms(v)) {
      if (c <= ta || c > tb) continue;
      const head = capHeadOf(v, ta, tb);
      if (head < 0) continue;
      const entry = head < tb && v[head] === '"' ? head + 1 : head;
      const close = entry > head && tb > entry && v[tb - 1] === '"' ? tb - 1 : tb;
      const at = Math.min(c, close);
      if (at <= entry) {
        if (close <= entry) return takeCap(v, ta, tb);
        q.setSelectionRange(entry, entry);
        lastQueryCaret = entry;
        return true;
      }
      const kept = v.slice(entry, at).replace(/[^\p{L}\p{N}_]+$/u, "").replace(/[\p{L}\p{N}_]+$/u, "");
      let j = entry + kept.length;
      // The last of a list goes with the `;` before it: `ext:pdf;docx`, then `ext:pdf`.
      if (at === close) {
        const rest = v.slice(entry, j).replace(/[; ]+$/, "");
        if (v.slice(entry + rest.length, j).includes(";")) j = entry + rest.length;
      }
      q.value = v.slice(0, j) + v.slice(at);
      q.setSelectionRange(j, j);
      lastQueryCaret = j;
      render();
      return true;
    }
    return false;
  }

  function frameBackspace() {
    if (placeKeyed(true)) return true;
    const c = q.selectionStart, v = q.value;
    for (const [ta, tb] of terms(v)) {
      const head = capHeadOf(v, ta, tb);
      if (head < 0) continue;
      const quoted = v[head] === '"';
      if (quoted && c === tb && v[c - 1] === '"' && c - 1 > head) {
        q.setSelectionRange(c - 1, c - 1);
        lastQueryCaret = c - 1;
        paint(v);
        lensSync(true);
        return true;
      }
      if (quoted && c === head + 1 && v[c] === '"') {
        q.value = v.slice(0, head) + v.slice(head + 2);
        q.setSelectionRange(head, head);
        lastQueryCaret = head;
        render();
        return true;
      }
      if (c === head && c === tb) return takeCap(v, ta, tb);
      const entry = head < tb && quoted ? head + 1 : head;
      if (c > ta && c <= entry) {
        q.setSelectionRange(entry, entry);
        lastQueryCaret = entry;
        return true;
      }
      if (c === ta && c >= 2 && v[c - 1] === " " && !/\s/.test(v[c - 2])) {
        q.setSelectionRange(c - 1, c - 1);
        lastQueryCaret = c - 1;
        paint(v);
        return true;
      }
    }
    return false;
  }

  function frameDelete() {
    if (placeKeyed(false)) return true;
    const c = q.selectionStart, v = q.value;
    for (const [ta, tb] of terms(v)) {
      const head = capHeadOf(v, ta, tb);
      if (head < 0) continue;
      if (c === ta) {
        let a = ta, b = tb;
        if (v[b] === " ") b++; else if (v[a - 1] === " ") a--;
        q.value = v.slice(0, a) + v.slice(b);
        q.setSelectionRange(a, a);
        lastQueryCaret = a;
        lensClose();
        render();
        return true;
      }
      if (c > ta && c < head) {
        const entry = head < tb && v[head] === '"' ? head + 1 : head;
        q.setSelectionRange(entry, entry);
        lastQueryCaret = entry;
        return true;
      }
      if (c + 1 === ta && v[c] === " " && c > 0 && !/\s/.test(v[c - 1])) {
        q.setSelectionRange(ta, ta);
        lastQueryCaret = ta;
        paint(v);
        return true;
      }
    }
    return false;
  }

  /* Leave the term the caret is at the end of: the lens closes and a space
     follows the term, so the caret stands outside it and what is typed next
     is a new term. True when there was a term to leave. */
  function lensExit() {
    const had = !!LENS;
    lensClose();
    const c = q.selectionStart;
    if (c !== q.selectionEnd) return had;
    const t = lensTerm(q.value, c);
    if (!t || c !== t.b || !/cap/.test(termClass(t.raw))) return had;
    // Left with nothing in it, a filter goes rather than stays empty.
    if (/\bidle\b/.test(termClass(t.raw))) return dropEmpty(null);
    const v = q.value;
    if (!/\s/.test(v[c] || "")) q.value = v.slice(0, c) + " " + v.slice(c);
    q.setSelectionRange(c + 1, c + 1);
    render();
    lensClose();
    return true;
  }

  /* Tab in the query, lens or not, wherever the caret is: the empty place
     at the end, for a new term — a space after the last one so the caret is
     outside its capsule. The window's `frame::empty_end`. */
  function tabToEnd() {
    lensClose();
    dropEmpty(null);
    const v = spellOut(q.value);
    if (v && !/\s$/.test(v)) q.value = v + " ";
    q.setSelectionRange(q.value.length, q.value.length);
    render();
  }

  lensBox.addEventListener("mousedown", (e) => {
    e.preventDefault();
    if (!LENS) return;
    if (PANEL && panelMouse(e)) return;
    const wt = e.target.closest("[data-wtypos]");
    if (wt) {
      const next = wt.dataset.wtypos;
      KEPT = { ...(KEPT || {}), typos: next };
      keep({ typos: next });
      drawTypos();
      lensDraw();
      setTimeout(render, 120);
      return;
    }
    const wa = e.target.closest("[data-wacc]");
    if (wa) {
      const exactAcc = wa.dataset.wacc === "1";
      KEPT = { ...(KEPT || {}), accents_exact: exactAcc };
      keep({ accents_exact: exactAcc });
      lensDraw();
      setTimeout(render, 120);
      return;
    }
    if (LENS.kind === "place" && placeMouse(e)) return;
    const ppick = e.target.closest("[data-ppick]");
    if (ppick) {
      const savedA = LENS.a, savedB = LENS.b, savedFld = LENS.term.field || "under", savedNeg = neg(LENS.term);
      SERVICE.pickFolder(ppick.dataset.ppick)
        .then((r) => {
          if (!r || !r.path) return;
          const v = q.value;
          const txt = savedNeg + savedFld + ":" + quoteIf(homeForm(r.path)) + " ";
          q.value = v.slice(0, savedA) + txt + v.slice(savedB);
          q.focus();
          q.setSelectionRange(savedA + txt.length, savedA + txt.length);
          render();
          lensClose();
        })
        .catch((err) => flash(String(err.message || err)));
      return;
    }
    const pchoose = e.target.closest("[data-pchoose]");
    if (pchoose) {
      const fld = LENS.term.field || "under";
      lensWriteRaw(neg(LENS.term) + fld + ":" + quoteIf(homeForm(pchoose.dataset.pchoose)), false);
      return;
    }
    const pflip = e.target.closest("[data-pflip]");
    if (pflip) {
      const other = (LENS.term.field || "under") === "under" ? "parent" : "under";
      const cur = LENS.placeDir || HOME || "/";
      const raw = neg(LENS.term) + other + ":" + quoteIf(homeForm(cur === "/" ? "/" : cur + "/"));
      const caret = LENS.a + raw.length - (raw.endsWith('"') ? 1 : 0);
      lensWriteRaw(raw, true, caret);
      return;
    }
    const pdir = e.target.closest("[data-pdir]") || e.target.closest("[data-pdrill]");
    if (pdir) {
      const target = pdir.dataset.pdir || pdir.dataset.pdrill;
      const fld = LENS.term.field || "under";
      const shown = homeForm(target);
      const slash = shown.endsWith("/") ? shown : shown + "/";
      const raw = neg(LENS.term) + fld + ":" + quoteIf(slash);
      const caret = LENS.a + raw.length - (raw.endsWith('"') ? 1 : 0);
      lensWriteRaw(raw, true, caret);
      return;
    }
    const o = e.target.closest(".lopt");
    if (!o) return;
    const it = LENS.items[+o.dataset.i];
    lensChoose(+o.dataset.i, !!(it && (it.stays || it.dir)));
  });

  /* Before every other key handler of the box: while the lens is open the
     arrows, Tab, Enter and Escape are its own. */
  q.addEventListener("keydown", (e) => {
    if (keyIs(e, "lens")) {
      e.preventDefault();
      e.stopImmediatePropagation();
      if (LENS) lensClose();
      else if (lensTerm(q.value, q.selectionStart) && lensKindOf(lensTerm(q.value, q.selectionStart))) lensSync(true);
      else lensLaunch();
      return;
    }
    // Backspace and Delete do not take a capsule's frame apart.
    if (e.key === "Backspace" && !e.ctrlKey && !e.altKey && !e.metaKey &&
        q.selectionStart === q.selectionEnd && (frameBackspace() || pairBackspace())) {
      e.preventDefault();
      e.stopImmediatePropagation();
      return;
    }
    // Ctrl+Backspace (Option on a Mac) in a capsule: a word, then the capsule.
    if (e.key === "Backspace" && (e.ctrlKey || e.altKey) && !e.metaKey && !e.shiftKey &&
        q.selectionStart === q.selectionEnd && frameBackspaceWord()) {
      e.preventDefault();
      e.stopImmediatePropagation();
      return;
    }
    if (e.key === "Delete" && !e.ctrlKey && !e.altKey && !e.metaKey &&
        q.selectionStart === q.selectionEnd && frameDelete()) {
      e.preventDefault();
      e.stopImmediatePropagation();
      return;
    }
    // Over a capsule the arrows go part by part — unless a lens on a folder
    // being edited takes → to go into it.
    const arrow = e.key === "ArrowRight" || e.key === "ArrowLeft";
    const into = LENS && !lensBox.hidden && e.key === "ArrowRight" && q.selectionStart === LENS.b &&
      opensByItself(q.value, queryCaret());
    const plain = arrow && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey && !into && !(PANEL && PANEL.keys);
    if (plain && (placeArrow(e.key === "ArrowRight") || listArrow(e.key === "ArrowRight"))) {
      e.preventDefault();
      e.stopImmediatePropagation();
      return;
    }
    // Tab never takes the keyboard out of the query: see `tabToEnd`.
    if (e.key === "Tab" && !e.shiftKey && !e.ctrlKey && !e.altKey) {
      e.preventDefault();
      e.stopImmediatePropagation();
      tabToEnd();
      return;
    }
    if (!LENS || lensBox.hidden) return;
    if (PANEL) {
      if (panelKey(e)) { e.preventDefault(); e.stopImmediatePropagation(); return; }
      if (e.key !== "Escape") return;
    }
    const n = LENS.items.length;
    const step = (d) => {
      placeSelAuto = false;
      let s = LENS.sel;
      for (let k = 0; k < n; k++) { s = (s + d + n) % n; if (!LENS.items[s].wait) break; }
      LENS.sel = s;
      lensDraw();
    };
    if (e.key === "ArrowDown" && !e.altKey) { e.preventDefault(); e.stopImmediatePropagation(); step(1); return; }
    if (e.key === "ArrowUp" && !e.altKey) { e.preventDefault(); e.stopImmediatePropagation(); step(-1); return; }
    // → goes into a folder, or adds one more value to a list, and stays open.
    if (e.key === "ArrowRight" && q.selectionStart === LENS.b) {
      const it = LENS.items[LENS.sel];
      if (it && (it.stays || it.dir)) { e.preventDefault(); e.stopImmediatePropagation(); lensChoose(LENS.sel, true); }
      return;
    }
    if (e.key === "Enter") { e.preventDefault(); e.stopImmediatePropagation(); lensChoose(LENS.sel, false); return; }
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopImmediatePropagation();
      if (LENS.kind === "launch") dropLauncher(); else if (!dropEmpty(null)) lensClose();
    }
  }, true);

  document.getElementById("qadd").addEventListener("mousedown", (e) => {
    e.preventDefault();
    if (LENS && LENS.kind === "launch") { dropLauncher(); return; }
    q.setSelectionRange(q.value.length, q.value.length);
    lensLaunch();
  });
  q.addEventListener("blur", () => setTimeout(() => { if (document.activeElement !== q) lensClose(); }, 0));
  /* A press anywhere but the query, the lens, the pills over them and the
     buttons that open a lens puts it away, and does what it does besides. The
     blur above missed every press that keeps the query's focus — a chip, a
     bar — and left the lens open over what was pressed. */
  document.addEventListener("mousedown", (e) => {
    if (!LENS || !(e.target instanceof Element)) return;
    if (e.target.closest("#lens, .qline, .qacts, #qtriggers, .rowmenu")) return;
    lensClose();
  }, true);

