"""Exercise the real terminal on Linux/macOS using only simulated probes."""

import os
import select
import subprocess
import sys
import termios
import time
from contextlib import contextmanager
from pathlib import Path


@contextmanager
def terminal(exe: Path, *args: str):
    master, slave = os.openpty()
    try:
        termios.tcsetwinsize(slave, (24, 90))
        original = termios.tcgetattr(slave)
        app = subprocess.Popen(
            [exe, "--color", "never", *args], stdin=slave, stdout=slave, stderr=slave
        )
        try:

            def expect(text: str, keys: bytes = b"") -> None:
                if keys:
                    os.write(master, keys)
                deadline = time.monotonic() + 10
                output = bytearray()
                while text.encode() not in output:
                    wait = max(0, deadline - time.monotonic())
                    if not select.select([master], [], [], wait)[0]:
                        raise AssertionError(f"Missing {text!r} in {output!r}")
                    output.extend(os.read(master, 65536))

            yield expect
            os.write(master, b"q")
            assert app.wait(timeout=5) == 0
            assert termios.tcgetattr(slave) == original, "Terminal mode not restored"
        finally:
            if app.poll() is None:
                app.kill()
                app.wait()
    finally:
        os.close(master)
        os.close(slave)


def main(exe: Path) -> None:
    with terminal(exe, "--demo", "tui", "--busid", "1-9") as expect:
        expect("筛选条件匹配 0 台")
        expect("[central]", b"j")
        expect("请先连接设备", b"\r")
        expect("筛选条件匹配 0 台", b"r")

    # No subcommand should enter the TUI when both streams are terminals.
    with terminal(exe, "--demo-multi") as expect:
        expect("共 2 台")
        expect("Bus 1-1", b"\t")
        expect("1af12ab4 2M → 375f0497 2M", b"\x1b[B")
        expect("Bus 1-2", b"\t")
        expect("请先用 ↑↓", b"\r")
        expect("1af12ab4 500K → 1af12ab4 2M", b"j")
        expect("已写入并校验 1af12ab4 2M", b"\r")
        expect("已写入并校验 1af12ab4 500K", b"u")
        expect("1af12ab4 2M → 375f0497 2M", b"\t")
        expect("已写入并校验 375f0497 2M", b"\r")
        expect("已写入并校验 1af12ab4 2M", b"u")


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
