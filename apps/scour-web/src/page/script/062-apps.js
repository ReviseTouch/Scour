  /* ---------------- applications above the files ----------------
   * The few a query of plain words names, or every one under `app:`: laid
   * out by `scour_ui::apps` in the bridge, as the window lays them out. The
   * query keeps the keys: ↓ and ↑ walk the applications and then the rows,
   * Enter starts the one marked, Ctrl+Enter shows where it lives. Under
   * `app:` they are all the page shows: the program files the index holds
   * stand among them, and the list of files is not drawn (`apps-alone`). */
  const appsBox = document.getElementById("apps");
  let APPS = [];
  /* `app:`: the applications alone. */
  let APPS_ONLY = false;
  /* The application Enter starts; -1 when the walk is in the rows. */
  let APP_SEL = -1;
  let appsAsk = null;
  let appsFor = null;

  function appsFollow(text) {
    if (!appsBox) return;
    if (text === appsFor) {
      /* The same words, a stream of files opened or closed over them. */
      if (appsBox.hidden === (APPS.length > 0 && grepBar.hidden)) drawApps();
      return;
    }
    appsFor = text;
    if (appsAsk) appsAsk.abort();
    appsAsk = new AbortController();
    const mine = appsAsk;
    /* The setting rides along: the bridge keeps none of its own. */
    const above = KEPT && KEPT.apps_above_off ? "0" : "1";
    SERVICE.get("apps", { q: text, lang: LANG, above }, mine.signal)
      .then((j) => {
        if (mine !== appsAsk) return;
        APPS = Array.isArray(j.apps) ? j.apps : [];
        APPS_ONLY = !!j.only;
        APP_SEL = APPS.length ? 0 : -1;
        drawApps();
      })
      .catch((e) => {
        if (e.name === "AbortError") return;
        APPS = [];
        APPS_ONLY = false;
        APP_SEL = -1;
        drawApps();
      });
  }

  /* The setting changed: the query in sight is laid out again. */
  function appsAgain() {
    appsFor = null;
    appsFollow(q.value);
  }

  /* The window's four squares, for an application that names no picture. */
  const APP_GLYPH =
    '<svg viewBox="0 0 16 16" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.4">' +
    '<rect x="2" y="2" width="5" height="5" rx="1.2"/><rect x="9" y="2" width="5" height="5" rx="1.2"/>' +
    '<rect x="2" y="9" width="5" height="5" rx="1.2"/><rect x="9" y="9" width="5" height="5" rx="1.2"/></svg>';

  function appGlyph() {
    const g = document.createElement("span");
    g.className = "app-glyph";
    g.innerHTML = APP_GLYPH;
    return g;
  }

  /* Under `app:`, and not over a stream of files from a content search. */
  function appsAlone() {
    return APPS_ONLY && grepBar.hidden;
  }

  function drawApps() {
    if (!appsBox) return;
    appsBox.textContent = "";
    const alone = appsAlone();
    document.body.classList.toggle("apps-alone", alone);
    const shown = (APPS.length > 0 || alone) && grepBar.hidden;
    appsBox.hidden = !shown;
    if (!shown) return;
    if (!APPS.length) {
      const none = document.createElement("p");
      none.className = "apps-none";
      none.textContent = T("No application or program file by this name");
      appsBox.append(none);
      return;
    }
    APPS.forEach((a, i) => {
      const row = document.createElement("div");
      row.className = "app" + (i === APP_SEL ? " sel" : "");
      row.dataset.i = i;
      row.title = a.about ? `${a.name} — ${a.about}` : a.name;
      let pic;
      if (a.icon) {
        pic = document.createElement("img");
        pic.className = "app-icon";
        pic.alt = "";
        /* `app:` alone draws every application: the pictures out of sight
           wait until they are scrolled to. */
        pic.loading = "lazy";
        pic.src = `/api/apps?${new URLSearchParams({ icon: a.id, s: 40, t: TOKEN })}`;
        pic.addEventListener("error", () => pic.replaceWith(appGlyph()), { once: true });
      } else {
        pic = appGlyph();
      }
      const name = document.createElement("span");
      name.className = "app-name";
      name.textContent = a.name;
      const about = document.createElement("span");
      about.className = "app-about";
      about.textContent = a.about || "";
      /* The name's side and where it lives, each a column. */
      const lead = document.createElement("span");
      lead.className = "app-lead";
      lead.append(pic, name, about);
      const place = document.createElement("span");
      place.className = "app-place";
      place.textContent = a.place || "";
      row.title = [a.name, a.about, a.place].filter(Boolean).join(" — ");
      row.append(lead, place);
      appsBox.append(row);
    });
    appsEdges();
  }

  /* More above or below than the eight rows show: that edge fades, as the
     window's does. A scroll bar alone did not say it. */
  function appsEdges() {
    if (!appsBox || appsBox.hidden) return;
    const top = appsBox.scrollTop;
    appsBox.classList.toggle("more-above", top > 0);
    appsBox.classList.toggle("more-below", top + appsBox.clientHeight < appsBox.scrollHeight - 1);
  }
  if (appsBox) appsBox.addEventListener("scroll", appsEdges, { passive: true });

  /* Only the marks move: the rows and their pictures stay as they were. */
  function markApp(i) {
    APP_SEL = i;
    if (!appsBox) return;
    for (const row of appsBox.children) row.classList.toggle("sel", Number(row.dataset.i) === i);
    const at = appsBox.children[i];
    if (at) at.scrollIntoView({ block: "nearest" });
  }

  async function startApp(i, folder, yes) {
    const a = APPS[i];
    if (!a) return;
    remember(q.value);
    try {
      const p = new URLSearchParams({ start: a.id, t: TOKEN });
      if (folder) p.set("folder", "1");
      if (yes) p.set("run", "yes");
      const r = await fetch(`/api/apps?${p}`, { method: "POST" });
      const j = await r.json();
      if (j.error) { flash(T("could not start {name}: {why}", { name: a.name, why: j.error })); return; }
      /* A program file that has not run, or changed since it did. */
      if (j.ask_run) {
        if (confirm(T("Run {name}?", { name: j.ask_run }) + "\n\n" +
                    T("This file is a program. Opening it starts it."))) {
          startApp(i, false, true);
        }
        return;
      }
      if (j.ran) flash(T("Started {name}", { name: j.ran }));
      else if (j.folder_instead) flash(T("It runs when opened — its folder was opened instead"));
    } catch (e) {
      flash(T("could not start {name}: {why}", { name: a.name, why: e.message || e }));
    }
  }

  if (appsBox) {
    appsBox.addEventListener("mousedown", (e) => {
      const row = e.target.closest(".app");
      if (!row) return;
      /* The query keeps the keys, as it does while the walk is up here. */
      e.preventDefault();
      q.focus();
      markApp(Number(row.dataset.i));
    });
    appsBox.addEventListener("dblclick", (e) => {
      const row = e.target.closest(".app");
      if (row) startApp(Number(row.dataset.i), e.ctrlKey, false);
    });
  }

  /* The query's keys while applications stand above the files. True when
     the key was theirs. */
  function appsKey(e) {
    if (!appsBox || appsBox.hidden) return false;
    if (e.shiftKey || e.altKey || e.metaKey) return false;
    /* Under `app:` the list is there, only not shown: no key walks into
       it, and Enter opens nothing of it. */
    const alone = appsAlone();
    if (alone && ["ArrowDown", "ArrowUp", "PageDown", "PageUp"].includes(e.key) && !e.ctrlKey &&
        (!APPS.length || e.key.startsWith("Page") || (e.key === "ArrowDown" && APP_SEL >= APPS.length - 1))) {
      e.preventDefault();
      return true;
    }
    if (alone && e.key === "Enter" && APP_SEL < 0) {
      e.preventDefault();
      return true;
    }
    if (!APPS.length) return false;
    if (e.key === "Enter" && APP_SEL >= 0) {
      e.preventDefault();
      startApp(APP_SEL, e.ctrlKey, false);
      return true;
    }
    if (e.ctrlKey) return false;
    if (e.key === "ArrowDown" && APP_SEL >= 0) {
      if (APP_SEL < APPS.length - 1) {
        e.preventDefault();
        markApp(APP_SEL + 1);
        return true;
      }
      /* Off the last one: the rows take the walk, and the mark goes. */
      const first = body.querySelector("tr[data-path]");
      if (!first) { e.preventDefault(); return true; }
      markApp(-1);
      return false;
    }
    if (e.key === "ArrowUp") {
      e.preventDefault();
      if (APP_SEL > 0) markApp(APP_SEL - 1);
      else if (APP_SEL < 0) markApp(APPS.length - 1);
      return true;
    }
    return false;
  }

  /* Up off the rows' top lands on the last application. */
  function appsFromRows() {
    if (APPS.length && appsBox && !appsBox.hidden) markApp(APPS.length - 1);
  }
