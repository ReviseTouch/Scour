  /* ---------------- the folder tree ----------------
   * What the rail shows instead of its filters: home and every disk something
   * is indexed on at the top, each folder opened in place. A press writes the
   * folder into the query's place group, as the place lens does. The block
   * below is `scour_ui::tree` line for line, and a test runs both. */

  /* ---- the crate's tree ---- */
  const TREE_SEP = "\u001f";
  const treeKey = (top, path) => top + TREE_SEP + path;

  /* `tree::tops`: home when anything indexed holds it, then each disk
     something is indexed on. */
  function treeTops(tiles, home) {
    const out = [];
    const h = untrailed(home || "");
    const holds = h !== "" && tiles.some((t) => t.count !== null &&
      ((t.whole && liesUnder(h, t.root)) || t.roots.some((r) => liesUnder(h, r))));
    if (holds) out.push({ path: h, label: h.split("/").pop() || h, icon: "home", roots: [] });
    for (const t of tiles) {
      if (t.count === null) continue;
      out.push({ path: t.root, label: t.name, icon: t.kind, roots: t.whole ? [] : t.roots.slice() });
    }
    return out;
  }

  /* `tree::parent_of`: `/` and a drive's root are their own. */
  function treeParentOf(path) {
    const t = untrailed(path);
    const i = t.lastIndexOf("/");
    if (i < 0) return path;
    if (i === 0) return "/";
    if (t.slice(0, i).endsWith(":")) return t.slice(0, i + 1);
    return t.slice(0, i);
  }

  const treeListing = (path) => "parent:" + quotedPath(path) + " folder:";

  /* `wording::compact`: a count short enough for the rail; a tie rounds to
     even, as Rust's `{:.1}` does. */
  function treeCount(n) {
    if (n <= 9999) return String(n);
    if (n <= 999999) return Math.floor(n / 1000) + "k";
    return fixedEven(n / 1000000, 1) + "M";
  }

  const treeCmp = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
  /* Hidden folders after the rest, then by name as a person reads it. */
  function treeOrder(a, b) {
    const da = a.name.startsWith("."), db = b.name.startsWith(".");
    if (da !== db) return da ? 1 : -1;
    return treeCmp(a.name.toLowerCase(), b.name.toLowerCase()) || treeCmp(a.name, b.name);
  }

  class FolderTree {
    constructor() {
      this.open = new Set();
      this.listed = new Map();
      this.asked = new Set();
      this.files = new Map();
      this.found = new Map();
      this.foundFor = "";
      this.weighed = new Set();
      this.weighAsked = new Set();
      this.revealed = [];
      this.cursor = null;
    }

    isOpen(key) { return this.open.has(key); }

    toggle(key) {
      if (this.open.delete(key)) return false;
      this.open.add(key);
      return true;
    }

    heard(parent, kids) {
      this.asked.delete(parent);
      const mine = [];
      for (const k of kids) {
        this.files.set(k.path, k.files);
        if (untrailed(k.path) !== untrailed(parent)) mine.push(k);
      }
      mine.sort(treeOrder);
      this.listed.set(parent, mine);
    }

    weighedAt(counted, path, own, children) {
      if (counted !== this.foundFor) return;
      this.weighAsked.delete(path);
      this.weighed.add(path);
      this.found.set(path, own);
      for (const [child, n] of children) this.found.set(child, n);
    }

    wanted(tops) {
      const want = [];
      for (const top of tops) {
        want.push(treeParentOf(top.path));
        for (const r of top.roots) want.push(treeParentOf(r));
      }
      for (const row of this.rows(tops, { within: [], outside: [] }, "")) {
        const listsRoots = row.depth === 0 && tops.some((t) => t.path === row.path && t.roots.length);
        if (row.open && !listsRoots) want.push(row.path);
      }
      const out = [];
      for (const p of want) {
        if (!this.listed.has(p) && !this.asked.has(p) && !out.includes(p)) out.push(p);
      }
      for (const p of out) this.asked.add(p);
      return out;
    }

    toWeigh(tops, counted) {
      if (counted !== this.foundFor) {
        this.foundFor = counted;
        this.found.clear();
        this.weighed.clear();
        this.weighAsked.clear();
      }
      if (!counted) return [];
      const want = tops.map((t) => t.path);
      for (const row of this.rows(tops, { within: [], outside: [] }, counted)) {
        if (row.open || (row.depth === 1 && tops.some((t) => t.roots.includes(row.path)))) want.push(row.path);
      }
      const out = [];
      for (const p of want) {
        if (!this.weighed.has(p) && !this.weighAsked.has(p) && !out.includes(p)) out.push(p);
      }
      for (const p of out) this.weighAsked.add(p);
      return out;
    }

    forget() {
      this.asked.clear();
      this.weighAsked.clear();
    }

    reveal(tops, scope) {
      const places = scope.within.concat(scope.outside).map((h) => h.path).sort();
      if (places.join(TREE_SEP) === this.revealed.join(TREE_SEP) || !tops.length) return;
      this.revealed = places.slice();
      for (const place of places) {
        // The deepest top or disk root it lies under; of two as deep, the first.
        let best = null;
        tops.forEach((t, ti) => {
          for (const [base, isRoot] of [[t.path, false]].concat(t.roots.map((r) => [r, true]))) {
            if (!liesUnder(place, base)) continue;
            if (!best || untrailed(base).length > untrailed(best.base).length) best = { ti, base, isRoot };
          }
        });
        if (!best) continue;
        const key = (p) => treeKey(best.ti, p);
        this.open.add(key(tops[best.ti].path));
        if (best.isRoot && untrailed(place) !== untrailed(best.base)) this.open.add(key(best.base));
        let at = treeParentOf(place);
        while (liesUnder(at, best.base) && untrailed(at) !== untrailed(best.base)) {
          this.open.add(key(at));
          const up = treeParentOf(at);
          if (up === at) break;
          at = up;
        }
        this.cursor = key(place);
      }
    }

    rows(tops, scope, counted) {
      const out = [];
      tops.forEach((top, ti) => {
        const lists = top.roots.length === 0;
        this.push(out, scope, counted, ti, top.path, top.label, top.icon, 0, lists);
        if (!this.isOpen(treeKey(ti, top.path))) return;
        if (lists) {
          this.pushKids(out, scope, counted, ti, top.path, 1);
          return;
        }
        for (const r of top.roots) {
          const t = untrailed(top.path);
          let label = r.startsWith(t) ? r.slice(t.length) : r;
          label = label.replace(/^\/+/, "");
          if (!label) label = r;
          this.push(out, scope, counted, ti, r, label, "folder", 1, true);
          if (this.isOpen(treeKey(ti, r))) this.pushKids(out, scope, counted, ti, r, 2);
        }
      });
      return out;
    }

    key(rows, key) {
      if (!rows.length) return false;
      const i = this.cursor === null ? -1 : rows.findIndex((r) => r.key === this.cursor);
      const go = (n) => { this.cursor = rows[n].key; return false; };
      if (key === "last") return go(rows.length - 1);
      if (key === "first" || i < 0) return go(0);
      if (key === "down") return go(Math.min(i + 1, rows.length - 1));
      if (key === "up") return go(Math.max(i - 1, 0));
      const r = rows[i];
      if (key === "right") {
        if (r.open) {
          if (rows[i + 1] && rows[i + 1].depth > r.depth) go(i + 1);
          return false;
        }
        if (r.may_open) { this.open.add(r.key); return true; }
        return false;
      }
      if (key === "left") {
        if (r.open) { this.open.delete(r.key); return true; }
        for (let up = i - 1; up >= 0; up--) if (rows[up].depth < r.depth) return go(up);
        return false;
      }
      return false;
    }

    pushKids(out, scope, counted, ti, path, depth) {
      const kids = this.listed.get(path);
      if (!kids) return;
      for (const k of kids) {
        this.push(out, scope, counted, ti, k.path, k.name, "folder", depth, true);
        if (this.isOpen(treeKey(ti, k.path))) this.pushKids(out, scope, counted, ti, k.path, depth + 1);
      }
    }

    push(out, scope, counted, ti, path, label, icon, depth, lists) {
      let count;
      if (!counted) count = this.files.has(path) ? this.files.get(path) : null;
      else if (counted !== this.foundFor) count = null;
      else if (this.found.has(path)) count = this.found.get(path);
      else count = this.weighed.has(treeParentOf(path)) ? 0 : null;
      const key = treeKey(ti, path);
      const kids = this.listed.get(path);
      const mayOpen = !lists || kids === undefined || kids.length > 0;
      const p = untrailed(path);
      out.push({
        key, path, label, depth, icon,
        open: mayOpen && this.isOpen(key),
        may_open: mayOpen,
        count,
        held: scope.within.some((h) => h.path === p),
        out: scope.outside.some((h) => h.path === p),
        cursor: this.cursor === key,
      });
    }
  }
  /* ---- end of the crate's tree ---- */

  const FTREE = new FolderTree();
  let FTREE_TOPS = [], FTREE_ROWS = [];
  const ftreeEl = document.getElementById("ftree");
  const TREE_CHEV_RIGHT = '<svg viewBox="0 0 16 16" width="12" height="12" fill="none" stroke="currentColor" ' +
    'stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6.5 4.5L10 8l-3.5 3.5"/></svg>';
  const TREE_HOME = SVG('<path d="M2.5 7.5L8 3l5.5 4.5"/><path d="M4 6.5V13h3v-3.5h2V13h3V6.5"/>');
  const TREE_FOLDER = SVG('<path d="M2 4.5A1 1 0 0 1 3 3.5h3.2l1.3 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z"/>');

  const treeShown = () => !!(KEPT && KEPT.rail_shown) && KEPT.rail_view === "folders";

  /* `tree::counted_by`: the query less its places, unless that reads files. */
  function treeCountedBy(text) {
    const rest = withoutPlaces(text);
    return READS.test(rest) ? "" : rest.trim();
  }

  function treeLineHtml(r) {
    const cls = "ft" + (r.held ? " held" : "") + (r.out ? " out" : "") + (r.cursor ? " cur" : "") + (r.count === 0 ? " dim" : "");
    const mark = r.may_open
      ? '<span class="ft-mark" data-tmark="1">' + (r.open ? CHEV_DOWN : TREE_CHEV_RIGHT) + "</span>"
      : '<span class="ft-mark"></span>';
    const icon = r.icon === "home" ? TREE_HOME : r.icon === "folder" ? TREE_FOLDER : (DISK_ART[r.icon] || DISK_ART.fixed);
    const disk = r.icon !== "home" && r.icon !== "folder"
      ? ' disk" style="--c:var(--disk-' + (DISK_ART[r.icon] ? r.icon : "fixed") + ')"' : '"';
    return '<div class="' + cls + '" role="treeitem" data-k="' + escape_(r.key) + '"' +
      (r.may_open ? ' aria-expanded="' + r.open + '"' : "") + ' aria-level="' + (r.depth + 1) + '"' +
      ' style="--d:' + r.depth + '" title="' + escape_(homeIn(HOME, r.path)) + '">' + mark +
      '<span class="ft-ico' + disk + ">" + icon + '</span><span class="ft-nm">' + escape_(r.label) +
      '</span><span class="ft-n">' + (r.count === null ? "" : treeCount(r.count)) + "</span></div>";
  }

  /* Ask for what the tree still lacks, and draw it. Nothing while it is not
     shown: a hidden tree costs nothing. */
  function drawTree() {
    if (!ftreeEl || !treeShown()) return;
    const text = q.value;
    const tiles = diskTiles(PLACE_DISKS.map(diskIn), PLACE_SOURCES, () => null);
    FTREE_TOPS = treeTops(tiles, HOME);
    const scope = placeScope(text, HOME);
    const counted = treeCountedBy(text);
    FTREE.reveal(FTREE_TOPS, scope);
    for (const path of FTREE.wanted(FTREE_TOPS)) treeList(path);
    for (const path of FTREE.toWeigh(FTREE_TOPS, counted)) treeWeigh(path, counted);
    FTREE_ROWS = FTREE.rows(FTREE_TOPS, scope, counted);
    ftreeEl.innerHTML = FTREE_ROWS.length
      ? FTREE_ROWS.map(treeLineHtml).join("")
      : '<div class="ft-none">' + escape_(T("Nothing is indexed yet.")) + "</div>";
    ftreeEl.title = T("Click: only this folder. Ctrl: this one too. Alt: leave it out.");
  }

  function treeList(path) {
    // The page's rows carry their folder and name, not the whole path.
    SERVICE.search(treeListing(path), "name", false, 5000, 0)
      .then((r) => FTREE.heard(path, (r.rows || []).filter((h) => h.is_dir).map((h) => ({
        path: untrailed((h.dir === "/" ? "" : h.dir.replace(/\/+$/, "")) + "/" + h.name),
        name: h.name,
        files: h.under ? h.under.files : 0,
      }))))
      // Refused: drawn as holding no folders rather than asked forever.
      .catch(() => FTREE.heard(path, []))
      .then(drawTree);
  }

  function treeWeigh(path, counted) {
    SERVICE.usage(path, 5000, counted)
      .then((u) => FTREE.weighedAt(counted, path, u.root.files, (u.children || []).map((c) => [c.path, c.files])))
      .catch(() => {})
      .then(drawTree);
  }

  /* The cursor's line in sight, below the switch that stays over it. */
  function treeShowCursor() {
    const el = ftreeEl && ftreeEl.querySelector(".ft.cur");
    const rail = ftreeEl && ftreeEl.closest(".rail");
    if (!el || !rail) return;
    const top = document.querySelector(".rail-top");
    const over = top ? top.offsetHeight : 0;
    const r = el.getBoundingClientRect(), box = rail.getBoundingClientRect();
    if (r.top < box.top + over) rail.scrollTop -= box.top + over - r.top;
    else if (r.bottom > box.bottom) rail.scrollTop += r.bottom - box.bottom;
  }

  /* A line: written into the query's place group, and a closed folder opened,
     so its folders are there to go on to. */
  function treePress(key, how) {
    const r = FTREE_ROWS.find((x) => x.key === key);
    if (!r) return;
    FTREE.cursor = key;
    if (how === "only" && r.may_open && !r.open) FTREE.toggle(key);
    const [text, caret] = how === "out" ? placeExclude(q.value, HOME, r.path)
      : placeToggle(q.value, HOME, r.path, how === "also" ? Pick.Also : Pick.Only);
    q.value = text;
    q.setSelectionRange(caret, caret);
    render();
  }

  if (ftreeEl) {
    ftreeEl.addEventListener("mousedown", (e) => {
      const row = e.target.closest(".ft[data-k]");
      if (!row || e.button !== 0) return;
      e.preventDefault();
      ftreeEl.focus({ preventScroll: true });
      const key = row.dataset.k;
      if (e.target.closest("[data-tmark]")) {
        FTREE.toggle(key);
        FTREE.cursor = key;
        drawTree();
        return;
      }
      treePress(key, e.altKey ? "out" : e.ctrlKey || e.metaKey ? "also" : "only");
    });
    ftreeEl.addEventListener("keydown", (e) => {
      const walk = { ArrowUp: "up", ArrowDown: "down", ArrowRight: "right", ArrowLeft: "left", Home: "first", End: "last" }[e.key];
      if (walk) {
        e.preventDefault();
        FTREE.key(FTREE_ROWS, walk);
        drawTree();
        treeShowCursor();
        return;
      }
      if (e.key === "Enter") {
        e.preventDefault();
        if (FTREE.cursor !== null) treePress(FTREE.cursor, "only");
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        q.focus();
        return;
      }
      // A letter goes back to the query, after what is there. Written as typing
      // is — `insertText` at the end — so the field's own rules for a letter
      // beside a place capsule run as for any other.
      if (e.key.length === 1 && !e.ctrlKey && !e.altKey && !e.metaKey) {
        e.preventDefault();
        const gap = q.value && !/\s$/.test(q.value);
        q.focus();
        q.setSelectionRange(q.value.length, q.value.length);
        // Two presses, as a hand makes them: the space has rules of its own.
        if (gap) document.execCommand("insertText", false, " ");
        document.execCommand("insertText", false, e.key);
      }
    });
  }

  /* `tree::switch_counts`: what each side of the switch wrote into the query,
     on its corner — kinds and sizes for the filters, places for the tree. */
  function drawSwitchBadges(text) {
    const filters = terms(text).filter(([a, b]) => {
      const sp = fieldSplit(text.slice(a, b).replace(/^!/, ""));
      const f = sp && LENS_FIELDS[fold(sp[0])];
      return f === "kind" || f === "size" || f === "empty";
    }).length;
    const s = placeScope(text, HOME);
    const put = (id, n) => {
      const el = document.getElementById(id);
      if (!el) return;
      el.hidden = !n;
      el.textContent = n ? String(n) : "";
    };
    put("rail-n-filters", filters);
    put("rail-n-folders", s.within.length + s.outside.length);
  }

  /* The rail's switch: filters or folders, kept for every face. */
  const railSeg = document.getElementById("rail-seg");
  if (railSeg) {
    railSeg.addEventListener("click", (e) => {
      const b = e.target.closest("button[data-v]");
      if (b) setPanes({ rail_view: b.dataset.v });
    });
  }
