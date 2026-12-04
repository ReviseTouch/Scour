  /* ---------------- the keys, as they stand ----------------
   * `scour_ui::shortcuts` through the bridge: the lines of the screen of keys
   * and a map from a key's name to the line it is. The table's until the
   * moved ones arrive from `/api/keys`. A handler asks `keyIs(e, id)`; what a
   * key may be is decided by the bridge, with the window's rules. */
  let KEYMAP = /* @KEYS@ */ {};

  const KEY_NAMES = {
    ArrowUp: "↑", ArrowDown: "↓", ArrowLeft: "←", ArrowRight: "→",
    PageUp: "PgUp", PageDown: "PgDn", Escape: "Esc", " ": "Space", ContextMenu: "Menu",
    Enter: "Enter", Tab: "Tab", Delete: "Delete", Insert: "Insert", Backspace: "Backspace",
    Home: "Home", End: "End",
  };
  const KEY_ALONE = ["Control", "Alt", "Shift", "Meta", "AltGraph", "CapsLock", "OS", "Dead", "Unidentified"];

  /* The key of a press as the table names it, modifiers aside: a letter
     upper case, a sign as itself. Null for a modifier alone. With Ctrl, Alt
     or Cmd held a letter or digit is read from its place on the board, where
     Alt on a Mac would have made another sign. */
  function keyName(e) {
    let key = e.key;
    if (!key || KEY_ALONE.includes(key)) return null;
    const held = e.ctrlKey || e.metaKey || e.altKey;
    if (KEY_NAMES[key]) key = KEY_NAMES[key];
    else if (/^F\d{1,2}$/.test(key)) { /* as it is */ }
    else if (held && /^Key[A-Z]$/.test(e.code || "")) key = e.code.slice(3);
    else if (held && /^Digit\d$/.test(e.code || "")) key = e.code.slice(5);
    else if ([...key].length !== 1) return null;
    return [...key].length === 1 ? key.toUpperCase() : key;
  }
  /* A single character that is not a letter: its Shift is unsaid. */
  const keySign = (key) => [...key].length === 1 && !/\p{L}/u.test(key);

  /* A press named as the table names it, `shortcuts::chord`: Ctrl, Alt,
     Shift, then the key. Cmd is Ctrl, as a Mac's user means it. */
  function chordOf(e) {
    const key = keyName(e);
    if (!key) return null;
    return (e.ctrlKey || e.metaKey ? "Ctrl+" : "") + (e.altKey ? "Alt+" : "") +
      (e.shiftKey && !keySign(key) ? "Shift+" : "") + key;
  }

  /* Is this press the line `id`, as the keys stand now? */
  function keyIs(e, id) {
    const map = KEYMAP.map;
    return !!map && map[chordOf(e)] === id;
  }

  /* What a menu item prints beside itself: the key in force where it is a
     line of the table, `shortcuts::menu_key`, else what the menu says. */
  function menuKey(id, printed) {
    const l = (KEYMAP.lines || []).find((x) => x.id === id && !x.fixed);
    return l ? (l.keys.split("  ")[0] || "") : printed;
  }
