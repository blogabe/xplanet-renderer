/* Parser for explicit offline Xplanet timeline exports. */
"use strict";

const TimelineIndex = (() => {
  const MAX_FRAMES = 10_000;
  const MAX_INDEX_BYTES = 1_048_576;
  const MAX_PNG_BYTES = 112 * 1_048_576;
  const MAX_PIXELS = 24_000_000;
  const PNG_NAME = /^frame-([0-9]{5})\.png$/;
  const UTC = /^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$/;
  const SIGNATURE = [137, 80, 78, 71, 13, 10, 26, 10];
  const IEND = [0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130];
  const frameName = n => "frame-" + String(n).padStart(5, "0") + ".png";

  function parseIndex(buffer) {
    if (buffer.byteLength > MAX_INDEX_BYTES) throw Error("The index exceeds 1 MiB.");
    let text;
    try {
      text = new TextDecoder("utf-8", {fatal: true}).decode(buffer);
    } catch {
      throw Error("The index must be UTF-8.");
    }
    const lines = text.replace(/\r\n/g, "\n").split("\n");
    if (lines.at(-1) === "") lines.pop();
    if (lines.shift() !== "frame\tutc\tfile") throw Error("Not an Xplanet export index.");
    if (lines.length < 1 || lines.length > MAX_FRAMES) {
      throw Error("An index needs 1 through 10,000 frames.");
    }
    const known = new Set();
    let previous = null;
    let step = null;
    return lines.map((line, i) => {
      const [number, utc, file, ...extra] = line.split("\t");
      if (!file || extra.length) throw Error("Index row " + (i + 2) + " must have three fields.");
      if (known.has(file)) throw Error("Duplicate filename in the index: " + file);
      known.add(file);
      if (number !== String(i + 1) || file !== frameName(i + 1)) {
        throw Error("Index row " + (i + 2) + " must name " + frameName(i + 1) + " in order.");
      }
      const instant = Date.parse(utc);
      if (!UTC.test(utc) || !Number.isFinite(instant) || Number(utc.slice(0, 4)) < 1900 ||
          new Date(instant).toISOString().replace(".000Z", "Z") !== utc) {
        throw Error("Invalid UTC timestamp at index row " + (i + 2) + ".");
      }
      if (previous !== null) {
        const interval = instant - previous;
        if (interval <= 0 || (step !== null && interval !== step)) {
          throw Error("The index must advance at a fixed UTC interval.");
        }
        step = interval;
      }
      previous = instant;
      return Object.freeze({file, utc});
    });
  }

  function mapFiles(files) {
    if (files.length > MAX_FRAMES) throw Error("Select at most 10,000 frames.");
    const selected = new Map();
    for (const file of files) {
      const match = PNG_NAME.exec(file.name);
      if (!match || Number(match[1]) < 1 || Number(match[1]) > MAX_FRAMES ||
          file.webkitRelativePath) {
        throw Error("Select numbered export PNGs only: " + file.name);
      }
      if (selected.has(file.name)) throw Error("Duplicate selected frame: " + file.name);
      if (file.size < 57 || file.size > MAX_PNG_BYTES) {
        throw Error(file.name + " is empty, truncated, or exceeds 112 MiB.");
      }
      selected.set(file.name, file);
    }
    return selected;
  }

  function compareFiles(rows, files) {
    const expected = new Set(rows.map(row => row.file));
    return {
      missing: rows.filter(row => !files.has(row.file)).map(row => row.file),
      extra: Array.from(files.keys()).filter(name => !expected.has(name))
    };
  }

  async function pngSize(file) {
    const [headBuffer, tailBuffer] = await Promise.all([
      file.slice(0, 33).arrayBuffer(), file.slice(-12).arrayBuffer()
    ]);
    const head = new Uint8Array(headBuffer);
    const end = new Uint8Array(tailBuffer);
    const header = new DataView(headBuffer);
    if (head.length !== 33 || !SIGNATURE.every((v, i) => head[i] === v) ||
        header.getUint32(8) !== 13 || header.getUint32(12) !== 0x49484452 ||
        !IEND.every((v, i) => end[i] === v) || head[24] !== 8 ||
        (head[25] !== 2 && head[25] !== 6) || head[26] || head[27] || head[28]) {
      throw Error("Expected a complete RGB/RGBA PNG from the renderer.");
    }
    const width = header.getUint32(16);
    const height = header.getUint32(20);
    if (!width || !height || width > 32_768 || height > 32_768 || width * height > MAX_PIXELS) {
      throw Error("Frame dimensions exceed 24 megapixels or the per-axis limit.");
    }
    return {width, height};
  }

  return Object.freeze({parseIndex, mapFiles, compareFiles, pngSize, MAX_INDEX_BYTES});
})();
