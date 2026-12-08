  /* ---- the crate's pairs ----
   * `scour_ui::pairs`, in UTF-16 offsets: a quote or `(` written with its
   * closer, round a selection, stepped over, and taken out together. */
  const PAIR_CLOSE = { '"': '"', "(": ")" };
  const inPhrase = (v, at) => (v.slice(0, at).split('"').length - 1) % 2 === 1;
  function openGroups(v, at) {
    let depth = 0, quoted = false;
    for (const ch of v.slice(0, at)) {
      if (ch === '"') quoted = !quoted;
      else if (ch === "(" && !quoted) depth++;
      else if (ch === ")" && !quoted) depth = Math.max(0, depth - 1);
    }
    return depth;
  }
  const termStarts = (prev) => prev === undefined || /\s/.test(prev) || "!|;(".includes(prev);
  const pairBegins = (prev, open) => termStarts(prev) || (open === '"' && prev === ":");
  const pairEnds = (next) => next === undefined || /\s/.test(next) || ")|;".includes(next);

  /* `pairs::typed`: [query, caret], or null when the key is typed as it is. */
  function pairTyped(v, c, key) {
    if (key.length !== 1) return null;
    const prev = v[c - 1], next = v[c], phrase = inPhrase(v, c);
    const closes = key === '"' ? phrase : key === ")" && !phrase && openGroups(v, c) > 0;
    if (closes && next === key) return [v, c + 1];
    if (key === '"' && !phrase && next === '"') return [v, c + 1];
    const close = PAIR_CLOSE[key];
    if (!close || phrase || !pairBegins(prev, key) || !pairEnds(next)) return null;
    return [v.slice(0, c) + key + close + v.slice(c), c + 1];
  }

  /* `pairs::wrap`: [query, anchor, caret], or null. */
  function pairWrap(v, a, c, key) {
    const close = key.length === 1 ? PAIR_CLOSE[key] : undefined;
    const lo = Math.min(a, c), hi = Math.max(a, c), inner = v.slice(lo, hi);
    if (!close || lo === hi || (key === '"' && (inner.includes('"') || inPhrase(v, lo)))) return null;
    const out = v.slice(0, lo) + key + inner + close + v.slice(hi);
    return a <= c ? [out, lo + 1, hi + 1] : [out, hi + 1, lo + 1];
  }

  /* `pairs::backspace`: [query, caret], or null. */
  function pairBack(v, c) {
    const open = v[c - 1], close = c > 0 ? PAIR_CLOSE[open] : undefined;
    const at = c - 1;
    if (!close) return null;
    if (inPhrase(v, at)) {
      if (open !== '"') return null;
      const from = v.lastIndexOf('"', at - 1);
      if (from < 0 || !termStarts(v[from - 1])) return null;
      return [v.slice(0, from) + v.slice(from + 1, at) + v.slice(c), at - 1];
    }
    if (v[c] === close) return [v.slice(0, at) + v.slice(c + 1), at];
    if (open !== '"' || !termStarts(v[at - 1])) return null;
    const end = v.indexOf('"', c);
    return end < 0 ? null : [v.slice(0, at) + v.slice(c, end) + v.slice(end + 1), at];
  }
  /* ---- end of the crate's pairs ---- */

  /* A pair's edit put in the query: [query, caret] or [query, anchor, caret]. */
  function pairPut(done) {
    const [v, a, c = a] = done;
    q.value = v;
    q.setSelectionRange(Math.min(a, c), Math.max(a, c), a > c ? "backward" : "forward");
    lastQueryCaret = c;
    render();
  }

  /* Backspace with no selection: an empty pair, or a phrase's quotes. */
  function pairBackspace() {
    const done = pairBack(q.value, q.selectionStart);
    if (!done) return false;
    lensClose();
    pairPut(done);
    return true;
  }
