"use strict";

(async () => {
  const assertion = (condition, message) => { if (!condition) throw Error(message); };
  const element = id => document.getElementById(id);
  const index = new File([VIEWER_FIXTURE.index], "index.tsv");
  const data = VIEWER_FIXTURE.frames.map((text, i) => new File(
    [Uint8Array.from(atob(text), c => c.charCodeAt(0))],
    "frame-" + String(i + 1).padStart(5, "0") + ".png", {type: "image/png"}
  ));
  const raises = (action, token) => {
    try {
      action();
    } catch (error) {
      assertion(error.message.includes(token), "expected " + token + ": " + error.message);
      return;
    }
    throw Error("expected rejection: " + token);
  };
  const waitFor = async (condition, reason) => {
    for (let tries = 0; tries < 150; ++tries) {
      if (condition()) return;
      await new Promise(resolve => setTimeout(resolve, 20));
    }
    throw Error("timed out: " + reason);
  };
  const textBuffer = text => new TextEncoder().encode(text).buffer;
  const select = (id, files) => {
    const transfer = new DataTransfer();
    for (const file of files) transfer.items.add(file);
    element(id).files = transfer.files;
  };
  const showImage = () => element("preview").firstElementChild;
  const summary = () => element("summary").textContent;
  const date = () => element("utc").dateTime;
  const state = () => element("frame-state").textContent;
  const scrub = (to) => {
    element("scrub").value = String(to);
    element("scrub").dispatchEvent(new Event("input"));
  };
  const open = () => element("open").click();

  try {
    const rows = TimelineIndex.parseIndex(await index.arrayBuffer());
    assertion(rows.length === 3, "expected authentic three-frame index");
    const input = VIEWER_FIXTURE.index;
    raises(() => TimelineIndex.parseIndex(textBuffer(input.replace("frame-00003.png", "frame-00001.png"))), "Duplicate filename");
    raises(() => TimelineIndex.parseIndex(textBuffer(input.replace("frame-00002.png", "../frame-00002.png"))), "in order");
    raises(() => TimelineIndex.parseIndex(textBuffer(input.replace(rows[0].utc, "2026-02-29T00:00:00Z"))), "Invalid UTC");
    raises(() => TimelineIndex.parseIndex(textBuffer(input.replace(rows[1].utc, rows[0].utc))), "fixed UTC interval");
    raises(() => TimelineIndex.parseIndex(textBuffer(input.replace(rows[2].utc,
      new Date(Date.parse(rows[2].utc) + 1000).toISOString().replace(".000Z", "Z")))), "fixed UTC interval");
    raises(() => TimelineIndex.parseIndex(new Uint8Array(1_048_577)), "1 MiB");
    raises(() => TimelineIndex.parseIndex(new Uint8Array([255])), "UTF-8");
    raises(() => TimelineIndex.mapFiles([data[0], data[0]]), "Duplicate selected");
    raises(() => TimelineIndex.mapFiles([{name: "frame-00001.png", size: 200 * 1_048_576}]), "112 MiB");
    raises(() => TimelineIndex.mapFiles([{name: "frame-00000.png", size: 80}]), "numbered export PNGs");
    raises(() => TimelineIndex.mapFiles(Array(10_001).fill(data[0])), "10,000");

    const size = await TimelineIndex.pngSize(data[0]);
    assertion(size.width > 0 && size.height > 0, "authentic PNG dimensions");
    const bad = new Uint8Array(await data[0].arrayBuffer());
    new DataView(bad.buffer).setUint32(16, 40000);
    await TimelineIndex.pngSize(new File([bad], "frame-00001.png")).then(
      () => { throw Error("oversized PNG dimensions accepted"); },
      error => assertion(error.message.includes("megapixels"), "expected size rejection")
    );
    await TimelineIndex.pngSize(new File([bad.slice(0, 33)], "frame-00001.png")).then(
      () => { throw Error("PNG without IEND accepted"); },
      error => assertion(error.message.includes("complete"), "expected truncation rejection")
    );

    select("index-input", [index]);
    const extra = new File([data[0]], "frame-00004.png", {type: "image/png"});
    select("frames-input", [data[0], data[2], extra]);
    const revoke = URL.revokeObjectURL;
    let reclaimed = 0;
    URL.revokeObjectURL = function(url) {
      reclaimed += 1;
      return revoke.call(URL, url);
    };
    open();
    await waitFor(() => showImage() && date() === rows[0].utc, "authentic first image");
    assertion(showImage().naturalWidth === size.width, "preview shape");
    assertion(summary().includes("Missing (1): " + rows[1].file), "missing index report");
    assertion(summary().includes("Not in the index (1), ignored: frame-00004.png"), "extra file report");
    element("next").click();
    assertion(date() === rows[1].utc && state().includes("Missing frame") && !showImage(), "step to missing frame");
    assertion(reclaimed > 0, "old image URL released");
    scrub(1);
    scrub(3);
    await waitFor(() => showImage() && date() === rows[2].utc, "last scrub wins over pending decode");
    assertion(element("next").disabled, "next disabled at last frame");

    element("speed").value = "8";
    element("play").click();
    assertion(date() === rows[0].utc, "play starts again at first frame");
    await waitFor(() => showImage() && date() === rows[2].utc && element("play").textContent === "Play", "automatic play ending at last frame");
    const count = reclaimed;
    element("reset").click();
    assertion(!showImage() && element("index-input").files.length === 0 &&
      element("frames-input").files.length === 0 && element("play").disabled &&
      reclaimed > count, "reset clears selections and object URL");

    select("index-input", [index]);
    select("frames-input", [data[0], new File([data[0]], data[0].name)]);
    open();
    await waitFor(() => summary().includes("Duplicate selected"), "duplicate files surface in the UI");
    assertion(!showImage(), "duplicate rejection leaves no stale frame");

    document.body.dataset.testState = "passed";
  } catch (error) {
    document.body.dataset.testState = "failed";
    document.body.dataset.testError = error.message;
  }
})();
