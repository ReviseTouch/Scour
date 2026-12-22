  /* A packed file opened as folders, over the preview: the button in its head
     asks the bridge for every entry (`?archive=1`), drawn with the rail's
     folder tree's lines. The window's is `archive_view.rs`. */

  /* ---- the crate's archive ---- */
  /* `scour_ui::archive`, line for line; a test runs both and compares. */
  /* Rust's order for strings: by code point, which UTF-16 is not. */
  function archCmp(a, b) {
    const x = [...a], y = [...b];
    for (let i = 0; i < Math.min(x.length, y.length); i++) {
      const d = x[i].codePointAt(0) - y[i].codePointAt(0);
      if (d) return d < 0 ? -1 : 1;
    }
    return x.length < y.length ? -1 : x.length > y.length ? 1 : 0;
  }

  class ArchiveTree {
    constructor(entries) {
      const node = (name, path) => ({ name, path, folder: false, size: "", when: "", kids: [], files: 0 });
      const nodes = [node("", "")];
      nodes[0].folder = true;
      const at = new Map();
      for (const e of entries) {
        const parts = e.path.split(/[/\\]/).filter((p) => p && p !== ".");
        let parent = 0, path = "";
        parts.forEach((part, i) => {
          if (path) path += "/";
          path += part;
          let n = at.get(path);
          if (n === undefined) {
            nodes.push(node(part, path));
            n = nodes.length - 1;
            nodes[parent].kids.push(n);
            at.set(path, n);
          }
          const it = nodes[n];
          if (i + 1 === parts.length) {
            it.folder = it.folder || e.folder;
            if (!e.folder) it.size = e.size;
            it.when = e.when;
          } else {
            it.folder = true;
          }
          parent = n;
        });
      }
      for (let n = nodes.length - 1; n >= 0; n--) {
        nodes[n].files = nodes[n].folder ? nodes[n].kids.reduce((s, k) => s + nodes[k].files, 0) : 1;
      }
      const order = (a, b) => (b.folder - a.folder) ||
        archCmp(a.name.toLowerCase(), b.name.toLowerCase()) || archCmp(a.name, b.name);
      for (const it of nodes) it.kids.sort((a, b) => order(nodes[a], nodes[b]));
      this.nodes = nodes;
      this.byPath = at;
      this.open = new Set();
      this.cursor = null;
      const top = nodes[0].kids;
      if (top.length === 1 && nodes[top[0]].folder) this.open.add(nodes[top[0]].path);
    }

    files() {
      return this.nodes[0].files;
    }

    rows() {
      const out = [];
      const push = (n, depth) => {
        for (const k of this.nodes[n].kids) {
          const it = this.nodes[k];
          const open = it.folder && this.open.has(it.path);
          out.push({
            key: it.path, label: it.name, depth, folder: it.folder, open,
            may_open: it.folder && it.kids.length > 0, size: it.size,
            files: it.folder ? it.files : 0, when: it.when, cursor: this.cursor === it.path,
          });
          if (open) push(k, depth + 1);
        }
      };
      push(0, 0);
      return out;
    }

    toggle(key) {
      const n = this.byPath.get(key);
      const folder = n !== undefined && this.nodes[n].folder && this.nodes[n].kids.length > 0;
      if (folder && !this.open.delete(key)) this.open.add(key);
      return folder;
    }

    press(key) {
      this.cursor = key;
      this.toggle(key);
    }

    /* `key`: up, down, right, left, first or last, as the rail's tree. */
    key(rows, key) {
      if (!rows.length) return false;
      const i = this.cursor === null ? -1 : rows.findIndex((r) => r.key === this.cursor);
      const go = (n) => { this.cursor = rows[n].key; };
      if (key === "first" || (i < 0 && key !== "last")) { go(0); return false; }
      if (key === "last") { go(rows.length - 1); return false; }
      if (key === "down") { go(Math.min(i + 1, rows.length - 1)); return false; }
      if (key === "up") { go(Math.max(i - 1, 0)); return false; }
      const r = rows[i];
      if (key === "right") {
        if (r.open) {
          if (i + 1 < rows.length && rows[i + 1].depth > r.depth) go(i + 1);
          return false;
        }
        if (r.may_open) { this.open.add(r.key); return true; }
        return false;
      }
      if (r.open) { this.open.delete(r.key); return true; }
      for (let up = i - 1; up >= 0; up--) {
        if (rows[up].depth < r.depth) { go(up); break; }
      }
      return false;
    }
  }
  /* ---- end of the crate's archive ---- */

  const peekOpen = document.getElementById("peek-open");
  /* `opens`: the last file the bridge said opens, so the button stays put
     while the preview is drawn again after the view is put away. */
  const ARCH = { path: null, tree: null, rows: [], ctrl: null, opens: null, savedRoot: null, savedTree: null, savedNote: "", outerRow: null };
  const ARCH_FILE = SVG('<path d="M4 2.2h4.6L12 5.6v8.2H4z"/><path d="M8.5 2.4v3.3h3.3"/>');
  const ARCH_EYE = SVG('<path d="M1.6 8s2.3-4.2 6.4-4.2S14.4 8 14.4 8s-2.3 4.2-6.4 4.2S1.6 8 1.6 8z"/><circle cx="8" cy="8" r="2.1"/>');
  const ZIP_CONTAINER_EXTS = new Set(["zip","apk","aab","aar","jar","war","ear","whl","vsix","nupkg","crx","xpi","ipa","cbz","kmz","odt","ods","odp","docx","xlsx","pptx","epub"]);
  const archContainer = (p) => {
    if (!p) return null;
    const i = p.indexOf("!/");
    return i > 0 ? p.slice(0, i) : p;
  };
  const canPreviewArchive = (p) => {
    if (!p) return false;
    const leaf = p.split(/[\\/]/).pop() || "";
    const dot = leaf.lastIndexOf(".");
    return dot > 0 && ZIP_CONTAINER_EXTS.has(leaf.slice(dot + 1).toLowerCase());
  };

  /* Through the markup's own words, so a language arriving later finds it. */
  function archiveSay(on) {
    peekOpen.setAttribute("aria-pressed", on ? "true" : "false");
    const msgid = on ? "Back to the preview" : "Open as a folder";
    peekOpen.dataset.tTitle = msgid;
    peekOpen.dataset.tAria = msgid;
    peekOpen.title = T(msgid);
    peekOpen.setAttribute("aria-label", T(msgid));
  }

  /* The preview moved to `path`, or said whether it opens: a view of another
     file is put away, and the button stands only where it leads somewhere. */
  function archiveFollow(path, opens) {
    const root = archContainer(path);
    if (ARCH.savedRoot !== null && ARCH.savedRoot !== root) {
      Object.assign(ARCH, { savedRoot: null, savedTree: null, savedNote: "", outerRow: null });
    }
    if (ARCH.path !== null && ARCH.path !== path) archiveClose(false);
    if (opens || (root && ARCH.savedRoot === root)) ARCH.opens = path;
    else if (ARCH.opens !== path) ARCH.opens = null;
    peekOpen.hidden = path === null || ARCH.opens !== path;
  }

  function archiveClose(redraw) {
    if (ARCH.ctrl) ARCH.ctrl.abort();
    Object.assign(ARCH, { path: null, tree: null, rows: [], ctrl: null });
    archiveSay(false);
    if (redraw && PEEK.row) {
      PEEK.path = null;
      drawPeek(PEEK.row);
    }
  }

  function archivePreviewMember(key) {
    const root = ARCH.savedRoot || archContainer(ARCH.path);
    if (!root || !key || !canPreviewArchive(root)) return;
    if (ARCH.tree) ARCH.tree.cursor = key;
    if (ARCH.ctrl) ARCH.ctrl.abort();
    ARCH.path = null;
    ARCH.ctrl = null;
    archiveSay(false);
    const slash = key.lastIndexOf("/");
    const dir = slash > 0 ? root + "!/" + key.slice(0, slash) : root + "!";
    const name = slash >= 0 ? key.slice(slash + 1) : key;
    drawPeek({ path: dir, name, is_dir: false });
  }

  function archiveLineHtml(r) {
    const mark = r.may_open
      ? '<span class="ft-mark" data-tmark="1">' + (r.open ? CHEV_DOWN : TREE_CHEV_RIGHT) + "</span>"
      : '<span class="ft-mark"></span>';
    const peekBtn = (!r.folder && canPreviewArchive(ARCH.savedRoot || ARCH.path))
      ? '<button type="button" class="ft-act" data-tpeek="1" title="' + escape_(T("Preview item")) + '" aria-label="' + escape_(T("Preview item")) + '">' + ARCH_EYE + "</button>"
      : "";
    return '<div class="ft' + (r.cursor ? " held" : "") + '" role="treeitem" data-k="' + escape_(r.key) + '"' +
      (r.may_open ? ' aria-expanded="' + r.open + '"' : "") + ' aria-level="' + (r.depth + 1) + '"' +
      ' style="--d:' + r.depth + '" title="' + escape_(r.key) + '">' + mark +
      '<span class="ft-ico">' + (r.folder ? TREE_FOLDER : ARCH_FILE) + '</span><span class="ft-nm">' +
      escape_(r.label) + '</span><span class="ft-n">' + escape_(r.folder ? treeCount(r.files) : r.size) +
      "</span>" + (r.when ? '<span class="ft-when">' + escape_(r.when) + "</span>" : "") + peekBtn + "</div>";
  }

  function archiveDraw(note) {
    const list = peekBody.querySelector(".ptree");
    if (!list || !ARCH.tree) return;
    ARCH.rows = ARCH.tree.rows();
    list.innerHTML = ARCH.rows.map(archiveLineHtml).join("");
    if (note !== undefined) peekBody.querySelector(".ptree-note").textContent = note;
    const cur = list.querySelector(".ft.held");
    if (cur) {
      const r = cur.getBoundingClientRect(), box = list.getBoundingClientRect();
      if (r.top < box.top) list.scrollTop -= box.top - r.top;
      else if (r.bottom > box.bottom) list.scrollTop += r.bottom - box.bottom;
    }
  }

  function archiveOpen(focus = true) {
    const rawPath = PEEK.path;
    const path = archContainer(rawPath);
    if (!path) return;
    if (ARCH.outerRow && rawPath !== path) {
      PEEK.row = ARCH.outerRow;
      PEEK.path = path;
      peekName.textContent = ARCH.outerRow.name;
      peekName.title = path;
      peekCrumbs.replaceChildren(...peekCrumbsOf(ARCH.outerRow.path));
      peekActsOf("file", 1);
      peekInfoOf(ARCH.outerRow);
    } else if (!ARCH.outerRow && PEEK.row) {
      ARCH.outerRow = PEEK.row;
    }
    clearTimeout(PEEK.timer);
    if (PEEK.ctrl) PEEK.ctrl.abort();
    const ctrl = new AbortController();
    Object.assign(ARCH, { path, tree: ARCH.savedRoot === path ? ARCH.savedTree : null, rows: [], ctrl });
    archiveSay(true);
    peekBody.className = "peek-body arch";
    peekBody.innerHTML = '<div class="ptree" role="tree" tabindex="0"></div><div class="ptree-note">…</div>';
    const list = peekBody.querySelector(".ptree");
    const note = peekBody.querySelector(".ptree-note");
    list.addEventListener("mousedown", (e) => {
      const row = e.target.closest(".ft[data-k]");
      if (!row || e.button !== 0 || !ARCH.tree) return;
      if (e.target.closest("[data-tpeek]")) {
        e.preventDefault();
        archivePreviewMember(row.dataset.k);
        return;
      }
      e.preventDefault();
      list.focus({ preventScroll: true });
      if (e.target.closest("[data-tmark]")) {
        ARCH.tree.cursor = row.dataset.k;
        ARCH.tree.toggle(row.dataset.k);
      } else {
        ARCH.tree.press(row.dataset.k);
      }
      archiveDraw();
    });
    list.addEventListener("dblclick", (e) => {
      const row = e.target.closest(".ft[data-k]");
      if (!row || !ARCH.tree) return;
      const hit = ARCH.rows.find((r) => r.key === row.dataset.k);
      if (hit && !hit.folder && canPreviewArchive(path)) archivePreviewMember(hit.key);
      else if (hit && hit.may_open) { ARCH.tree.toggle(hit.key); archiveDraw(); }
    });
    list.addEventListener("keydown", (e) => {
      const walk = { ArrowUp: "up", ArrowDown: "down", ArrowRight: "right", ArrowLeft: "left", Home: "first", End: "last" }[e.key];
      if (walk && ARCH.tree) {
        e.preventDefault();
        ARCH.tree.key(ARCH.rows, walk);
        archiveDraw();
      } else if (e.key === "Enter" && ARCH.tree && ARCH.tree.cursor !== null) {
        e.preventDefault();
        e.stopPropagation();
        const hit = ARCH.rows.find((r) => r.key === ARCH.tree.cursor);
        if (hit && !hit.folder && canPreviewArchive(path)) archivePreviewMember(hit.key);
        else { ARCH.tree.toggle(ARCH.tree.cursor); archiveDraw(); }
      } else if (e.key === " " && ARCH.tree) {
        e.preventDefault();
        e.stopPropagation();
        if (ARCH.tree.cursor !== null) ARCH.tree.toggle(ARCH.tree.cursor);
        archiveDraw();
      } else if (e.key === "Escape" && !peekOpen.hidden) {
        e.preventDefault();
        e.stopPropagation();
        archiveClose(true);
      }
    });
    if (ARCH.tree) {
      archiveDraw(ARCH.savedNote);
      if (focus) list.focus({ preventScroll: true });
      return;
    }
    SERVICE.archive(path, ctrl.signal)
      .then((j) => {
        if (ctrl.signal.aborted || ARCH.path !== path) return;
        ARCH.tree = new ArchiveTree(j.entries || []);
        let said = T("{n} files", { n: treeCount(ARCH.tree.files()) });
        if (j.cut) said += " · " + T("only the first {n} entries", { n: treeCount((j.entries || []).length) });
        ARCH.savedRoot = path;
        ARCH.savedTree = ARCH.tree;
        ARCH.savedNote = said;
        archiveDraw(said);
        if (focus) list.focus({ preventScroll: true });
      })
      .catch(() => {
        if (!ctrl.signal.aborted && ARCH.path === path) note.textContent = T("Nothing could be read of it.");
      });
  }

  peekOpen.addEventListener("click", () => {
    if (ARCH.path !== null) archiveClose(true);
    else archiveOpen();
  });
  archiveSay(false);
