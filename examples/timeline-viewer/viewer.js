"use strict";

(() => {
  const element = id => document.getElementById(id);
  const indexInput = element("index-input");
  const framesInput = element("frames-input");
  const summary = element("summary");
  const utc = element("utc");
  const position = element("position");
  const previous = element("previous");
  const next = element("next");
  const play = element("play");
  const speed = element("speed");
  const scrub = element("scrub");
  const preview = element("preview");
  const frameState = element("frame-state");

  let rows = [];
  let files = new Map();
  let current = 0;
  let loadId = 0;
  let renderId = 0;
  let rendering = false;
  let visibleUrl = null;
  let timer = null;
  let playing = false;

  function pause() {
    playing = false;
    clearTimeout(timer);
    timer = null;
    play.textContent = "Play";
    play.setAttribute("aria-pressed", "false");
  }

  function schedule() {
    clearTimeout(timer);
    timer = null;
    if (!playing) return;
    if (current + 1 >= rows.length) {
      pause();
      return;
    }
    timer = setTimeout(() => move(current + 1), 1000 / Number(speed.value));
  }

  function emptyPreview() {
    preview.replaceChildren();
    if (visibleUrl !== null) URL.revokeObjectURL(visibleUrl);
    visibleUrl = null;
  }

  async function showLatest() {
    if (rendering) return;
    rendering = true;
    let completed = -1;
    while (completed !== renderId) {
      const id = renderId;
      completed = id;
      const row = rows[current];
      if (!row) continue;
      const file = files.get(row.file);
      if (!file) {
        frameState.textContent = "Missing frame: " + row.file;
        continue;
      }
      let url = null;
      try {
        const dimensions = await TimelineIndex.pngSize(file);
        if (id !== renderId) continue;
        url = URL.createObjectURL(file);
        const image = new Image();
        image.alt = "Xplanet frame for " + row.utc;
        image.src = url;
        await image.decode();
        if (id !== renderId) continue;
        if (image.naturalWidth !== dimensions.width || image.naturalHeight !== dimensions.height) {
          throw Error("Decoded size does not match the PNG header.");
        }
        emptyPreview();
        preview.replaceChildren(image);
        visibleUrl = url;
        url = null; // Ownership passes to the displayed frame.
        frameState.textContent = row.file + " · " + dimensions.width + " × " + dimensions.height + " px";
      } catch (error) {
        if (id === renderId) frameState.textContent = row.file + ": " + error.message;
      } finally {
        if (url !== null) URL.revokeObjectURL(url);
      }
    }
    rendering = false;
    schedule();
  }

  function move(index) {
    current = Math.max(0, Math.min(rows.length - 1, index));
    if (!rows[current]) return;
    clearTimeout(timer);
    timer = null;
    const label = rows[current].utc;
    utc.dateTime = label;
    utc.textContent = label;
    position.textContent = (current + 1) + " of " + rows.length;
    scrub.value = String(current + 1);
    previous.disabled = current === 0;
    next.disabled = current + 1 >= rows.length;
    emptyPreview();
    frameState.textContent = "Loading frame…";
    renderId += 1;
    void showLatest();
  }

  function clearSession() {
    pause();
    renderId += 1;
    emptyPreview();
    rows = [];
    files = new Map();
    current = 0;
    utc.removeAttribute("datetime");
    utc.textContent = "No time loaded";
    position.textContent = "";
    scrub.disabled = true;
    scrub.value = "1";
    previous.disabled = next.disabled = play.disabled = true;
    frameState.textContent = "";
  }

  function listNames(names) {
    const first = names.slice(0, 8).join(", ");
    return first + (names.length > 8 ? ", and " + (names.length - 8) + " more" : "");
  }

  async function open() {
    const id = ++loadId;
    clearSession();
    summary.textContent = "Opening local export…";
    const index = indexInput.files[0];
    const selected = Array.from(framesInput.files);
    try {
      if (!index || index.name !== "index.tsv") throw Error("Choose the export's index.tsv.");
      if (index.size > TimelineIndex.MAX_INDEX_BYTES) throw Error("The index exceeds 1 MiB.");
      const mapped = TimelineIndex.mapFiles(selected);
      const indexed = TimelineIndex.parseIndex(await index.arrayBuffer());
      if (id !== loadId) return;
      const {missing, extra} = TimelineIndex.compareFiles(indexed, mapped);
      rows = indexed;
      files = mapped;
      summary.textContent = rows.length + " indexed frame(s); " +
        (rows.length - missing.length) + " selected." +
        (missing.length ? " Missing (" + missing.length + "): " + listNames(missing) + "." : "") +
        (extra.length ? " Not in the index (" + extra.length + "), ignored: " + listNames(extra) + "." : "");
      play.disabled = rows.length < 2;
      scrub.max = String(rows.length);
      scrub.disabled = rows.length < 2;
      move(0);
    } catch (error) {
      if (id === loadId) summary.textContent = error.message;
    }
  }

  element("open").addEventListener("click", () => void open());
  element("reset").addEventListener("click", () => {
    loadId += 1;
    clearSession();
    indexInput.value = "";
    framesInput.value = "";
    summary.textContent = "No export loaded.";
  });
  previous.addEventListener("click", () => { pause(); move(current - 1); });
  next.addEventListener("click", () => { pause(); move(current + 1); });
  scrub.addEventListener("input", () => { pause(); move(Number(scrub.value) - 1); });
  play.addEventListener("click", () => {
    if (playing) {
      pause();
      return;
    }
    playing = true;
    play.textContent = "Pause";
    play.setAttribute("aria-pressed", "true");
    if (current + 1 === rows.length) move(0);
    else if (!rendering) schedule();
  });
  speed.addEventListener("change", () => { if (!rendering) schedule(); });
  window.addEventListener("pagehide", () => {
    loadId += 1;
    clearSession();
  });
})();
