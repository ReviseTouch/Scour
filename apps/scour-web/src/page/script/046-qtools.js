  /* ---------------- the field's end ----------------
   * As the window's: the × takes the whole query away, capsules and all, and
   * the clock opens what was searched before. Their room is kept whether they
   * show or not, so the text never moves when the first letter brings the ×. */
  const qClear = document.getElementById("q-clear");
  const qPast = document.getElementById("q-past");
  const pastOpen = () => !hintBox.hidden && hintBox.classList.contains("past");

  function drawQueryTools(text) {
    if (qClear) qClear.classList.toggle("off", !text);
    if (qPast) {
      qPast.classList.toggle("off", !HISTORY.length);
      qPast.setAttribute("aria-pressed", String(pastOpen()));
    }
  }

  /* The history emptied, here and for every face. */
  function clearHistory() {
    HISTORY = [];
    keep({ history: [] });
    hideHints();
    drawQueryTools(q.value);
  }

  if (qClear) {
    qClear.addEventListener("mousedown", (e) => {
      // Before the field loses the keyboard, as the hints are taken.
      e.preventDefault();
      hideHints();
      q.value = "";
      q.setSelectionRange(0, 0);
      q.focus();
      render();
    });
  }
  if (qPast) {
    qPast.addEventListener("mousedown", (e) => {
      e.preventDefault();
      q.focus();
      if (pastOpen()) hideHints(); else showHistory();
      drawQueryTools(q.value);
    });
  }
