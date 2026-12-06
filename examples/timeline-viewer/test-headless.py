#!/usr/bin/env python3
"""Test the unmodified viewer scripts against a real local renderer export."""

import argparse
import base64
import fcntl
import json
import os
import select
import shutil
import signal
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent


class IsolatedChrome:
    """Drive only the started headless profile over inherited pipes, not TCP."""

    def __init__(self, chrome, folder, uri):
        self.log = folder / "chrome.log"
        source, self.wire_in = os.pipe()
        self.wire_out, target = os.pipe()
        handles = [source, target]
        # Make collisions with the fixed child protocol descriptors (3 and 4)
        # impossible even when the test runner hasn't opened any extra files.
        try:
            read_child = fcntl.fcntl(source, fcntl.F_DUPFD, 10)
            handles.append(read_child)
            write_child = fcntl.fcntl(target, fcntl.F_DUPFD, 10)
            handles.append(write_child)
            spawn = [
                (os.POSIX_SPAWN_OPEN, 1, os.devnull, os.O_WRONLY, 0o600),
                (os.POSIX_SPAWN_OPEN, 2, str(self.log), os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600),
                (os.POSIX_SPAWN_DUP2, read_child, 3),
                (os.POSIX_SPAWN_DUP2, write_child, 4),
                (os.POSIX_SPAWN_CLOSE, read_child),
                (os.POSIX_SPAWN_CLOSE, write_child),
            ]
            args = [
                str(chrome), "--headless=new", "--disable-gpu", "--no-first-run",
                "--no-default-browser-check", "--disable-background-networking",
                "--disable-component-update", "--disable-default-apps",
                "--disable-sync", "--disable-extensions", "--disable-breakpad",
                "--disable-background-timer-throttling", "--remote-debugging-pipe",
                "--host-resolver-rules=MAP * ~NOTFOUND",
                "--user-data-dir=" + str(folder / "isolated-profile"), uri,
            ]
            self.pid = os.posix_spawn(str(chrome), args, os.environ.copy(), file_actions=spawn)
        except OSError:
            os.close(self.wire_in)
            os.close(self.wire_out)
            raise
        finally:
            for fd in handles:
                os.close(fd)
        self.buffer = b""
        self.next_id = 0

    def _send(self, method, params=None, session=None):
        self.next_id += 1
        request = {"id": self.next_id, "method": method, "params": params or {}}
        if session:
            request["sessionId"] = session
        pending = memoryview(json.dumps(request).encode("utf-8") + b"\x00")
        while pending:
            pending = pending[os.write(self.wire_in, pending):]
        return self.next_id

    def call(self, method, params=None, session=None):
        expected = self._send(method, params, session)
        stop = time.monotonic() + 10
        while time.monotonic() < stop:
            while b"\x00" in self.buffer:
                row, self.buffer = self.buffer.split(b"\x00", 1)
                response = json.loads(row)
                if response.get("id") == expected:
                    if "error" in response:
                        raise RuntimeError(response["error"])
                    return response["result"]
            if select.select([self.wire_out], [], [], max(0, stop - time.monotonic()))[0]:
                packet = os.read(self.wire_out, 65_536)
                if not packet:
                    raise RuntimeError("headless Chrome closed the test pipe")
                self.buffer += packet
        raise RuntimeError("headless Chrome did not answer " + method)

    def close(self):
        try:
            self._send("Browser.close")
        except OSError:
            pass
        os.close(self.wire_in)
        os.close(self.wire_out)
        for sig in (None, signal.SIGTERM, signal.SIGKILL):
            if sig is not None:
                try:
                    os.kill(self.pid, sig)
                except ProcessLookupError:
                    pass
            stop = time.monotonic() + 3
            while time.monotonic() < stop:
                if os.waitpid(self.pid, os.WNOHANG)[0]:
                    return
                time.sleep(.05)
        raise RuntimeError("failed to reap the test browser")

    def report(self, uri):
        stop = time.monotonic() + 12
        session = None
        while time.monotonic() < stop:
            pages = self.call("Target.getTargets")["targetInfos"]
            page = next((p for p in pages if p["type"] == "page" and p["url"] == uri), None)
            if page:
                session = self.call(
                    "Target.attachToTarget", {"targetId": page["targetId"], "flatten": True}
                )["sessionId"]
                break
            time.sleep(.05)
        if not session:
            raise RuntimeError("headless Chrome did not open the local fixture")
        expression = """({
          state: document.body?.dataset.testState,
          error: document.body?.dataset.testError,
          status: document.getElementById('frame-state')?.textContent,
          summary: document.getElementById('summary')?.textContent,
          userAgent: navigator.userAgent
        })"""
        stop = time.monotonic() + 18
        while time.monotonic() < stop:
            result = self.call("Runtime.evaluate", {
                "expression": expression, "returnByValue": True,
            }, session)["result"].get("value", {})
            if result.get("state"):
                return result
            time.sleep(.05)
        raise RuntimeError("viewer tests did not finish")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--chrome", required=True, type=Path,
                        help="Chromium or Google Chrome executable; an isolated headless profile is used")
    parser.add_argument("--export", required=True, type=Path,
                        help="a complete three-frame renderer timeline export to test")
    args = parser.parse_args()
    fixture = {"index": (args.export / "index.tsv").read_text(), "frames": []}
    for i in range(1, 4):
        path = args.export / f"frame-{i:05d}.png"
        if not 57 <= path.stat().st_size <= 2_097_152:
            parser.error("use three small PNGs, at most 2 MiB each, for the browser test")
        fixture["frames"].append(base64.b64encode(path.read_bytes()).decode("ascii"))
    with tempfile.TemporaryDirectory(prefix="xplanet-viewer-browser-") as d:
        folder = Path(d)
        for file in ("timeline.js", "viewer.js", "viewer.css", "browser-tests.js"):
            shutil.copyfile(HERE / file, folder / file)
        entry = (HERE / "index.html").read_text().replace(
            "</body>",
            '<script defer src="test-fixture.js"></script>\n'
            '<script defer src="browser-tests.js"></script>\n</body>',
        )
        (folder / "index.html").write_text(entry)
        (folder / "test-fixture.js").write_text(
            "const VIEWER_FIXTURE = " + json.dumps(fixture) + ";\n",
        )
        uri = (folder / "index.html").as_uri()
        chrome = IsolatedChrome(args.chrome, folder, uri)
        try:
            report = chrome.report(uri)
        except (OSError, RuntimeError) as error:
            print(error)
            print(chrome.log.read_text(errors="replace")[-3000:])
            return 1
        finally:
            chrome.close()
        if report.get("state") != "passed":
            print(report)
            print(chrome.log.read_text(errors="replace")[-3000:])
            return 1
    print(report["userAgent"])
    print("Offline viewer: parser, actual PNG decode, missing and extra files, scrub/step/play, duplicate rejection, URL cleanup and reset passed.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
