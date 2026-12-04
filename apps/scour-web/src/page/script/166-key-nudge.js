  /* ---------------- the first-run line ----------------
   * The window's: with no key bound where the desktop lets one be, offered
   * once until answered. The answer is the service's `key_hint_seen`, so a
   * yes or a no in either face settles it for both. Windows is left out: its
   * window asks about the service there instead. */
  const keyNudge = document.getElementById("key-nudge");
  const KEY_OFFERED = "super+f";
  let KEY_STATE = null;
  function drawKeyNudge() {
    const st = KEY_STATE;
    keyNudge.hidden = !(st && st.can_bind && !st.key && !st.error && st.desktop !== "windows"
      && !(st.others || []).length
      && KEPT && !KEPT.key_hint_seen);
  }
  SERVICE.hotkey()
    .then((st) => {
      KEY_STATE = st;
      drawKeyNudge();
    })
    .catch(() => {});
  keyNudge.addEventListener("click", (e) => {
    const b = e.target.closest("button[data-nudge]");
    if (!b) return;
    /* Settled before anything is bound: a line nobody wants must not come
       back because a bind failed. */
    KEPT = { ...(KEPT || {}), key_hint_seen: true };
    keep({ key_hint_seen: true });
    drawKeyNudge();
    if (b.dataset.nudge !== "yes") return;
    SERVICE.setHotkey({ set: KEY_OFFERED })
      .then((st) => { KEY_STATE = st; })
      .catch((err) => flash(String(err.message || err)));
  });
