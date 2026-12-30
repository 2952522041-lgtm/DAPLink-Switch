"""Execute generated firmware in RAM, never open a USB device."""
import hashlib
import json
from pathlib import Path
import struct
import sys

import unicorn as uc
from unicorn import riscv_const as rv

folder = Path(sys.argv[1])
manifest = json.loads((folder / "manifest.json").read_text())
version = manifest["version"]
assert __debug__, "run without -O"
if not __debug__:
    raise SystemExit("run without -O")
for name, digest in manifest["sha256"].items():
    assert hashlib.sha256((folder / name).read_bytes()).hexdigest() == digest
assert (folder / "V208_IAP_APP.bin").read_bytes()[8192:] == (folder / "V208_APP.bin").read_bytes()

END = 0x1ff00
MAGIC = b"\x9dDS1"
REPLY = b"\x9dDS2"
OLD = 0x11223344
NEW = 0x12345678
TOKEN = 0x1234


def frame(op=1, addr=NEW, token=TOKEN, rate=0x30):
    return MAGIC + bytes([version, op, 2, rate]) + struct.pack("<II", addr, token)


class Core:
    def __init__(self, chip, hs=False):
        self.fs = chip == 208
        self.syms = manifest[str(chip)]
        self.rom = (folder / ("V208_IAP_APP.bin" if self.fs else "V305_APP.bin")).read_bytes()
        self.u = uc.Uc(uc.UC_ARCH_RISCV, uc.UC_MODE_RISCV32)
        self.u.mem_map(0, 0x20000, uc.UC_PROT_READ | uc.UC_PROT_EXEC)
        self.u.mem_write(0, self.rom)
        for a, size in ((0x20000000, 0x10000), (0x40000000, 0x30000),
                        (0x50000000, 0x1000), (0xe000e000, 0x2000)):
            self.u.mem_map(a, size, uc.UC_PROT_READ | uc.UC_PROT_WRITE)
        self.u.mem_write(0x20000000, self.rom[0x15d44:0x15e1c] if self.fs
                         else self.rom[0x8f58:0x9020])
        self.conf = 0x2000604c if self.fs else 0x2000010c
        self.state = 0x2000ff80 if self.fs else 0x20007f80
        self.clock = 0x40000c24 if self.fs else 0xe000f008
        self.set('gp', 0x20000880 if self.fs else 0x20000870)
        start = 0xeae2 if self.fs else 0x5c8c
        self.run(start, start + 8)
        assert self.get("sp") == self.state
        self.set("sp", self.state - 0x200)
        # Execute the installed startup call including the state initializer.
        self.run(0xb3fa if self.fs else 0x5620, 0x56f2 if self.fs else 0x25be)
        self.set("sp", self.state - 0x200)
        self.w(self.conf, 0x13002)
        self.w(self.conf+4, OLD)
        if self.fs:
            self.w(self.conf+20, int(hs), 1)
            self.w(0x20006288, OLD)
            self.w(0x200062b4, OLD)
            self.set("s1", self.conf)
            self.service()
        else:
            self.w(0x200000cc, 1)
        # Full USB callback registration as executed by the original firmware.
        begin, end, table = (0xbc26, 0xbd94, 0x200023c4) if self.fs else (0x5904, 0x5a76, 0x20004654)
        self.run(begin, end)
        assert self.r(table + 0x274, 1) == 5
        assert self.r(self.r(table + 0x234) + 8) == self.syms["control"]

    def get(self, reg):
        return self.u.reg_read(getattr(rv, "UC_RISCV_REG_" + reg.upper()))

    def set(self, reg, value):
        self.u.reg_write(getattr(rv, "UC_RISCV_REG_" + reg.upper()), value & 0xffffffff)

    def r(self, addr, size=4):
        return int.from_bytes(self.u.mem_read(addr, size), "little")

    def w(self, addr, value, size=4):
        self.u.mem_write(addr, (value % (1 << (8*size))).to_bytes(size, "little"))

    def xw(self, v):
        # QingKe V4 XW byte/halfword opcodes share encodings with RV32D.
        if v & 0xe003 in (0x2000, 0x2002, 0xa000, 0xa002):
            reg = "x" + str(8 + (v >> 7 & 7))
            off = (v >> 7 & 0x18) | (v >> 4 & 6)
            off |= (v >> 7 & 32) if v & 2 else (v >> 12 & 1)
            size, store = (2 if v & 2 else 1), v >> 15
        elif v & 0xf803 == 0x8000:
            reg, off = "sp", v >> 7 & 15
            if v & 32:
                off = (off & 14) | ((off & 1) << 4)
            size, store = (2 if v & 32 else 1), v & 64
        else:
            return False
        target = "x" + str(8 + (v >> 2 & 7))
        addr = (self.get(reg) + off) & 0xffffffff
        if store:
            self.w(addr, self.get(target), size)
        else:
            self.set(target, self.r(addr, size))
        return True

    def run(self, start, stop=END, skip=()):
        self.set("pc", start)
        self.set("ra", END)
        for _ in range(65000):
            p = self.get("pc")
            if p == stop:
                return
            if p in skip:
                self.set("pc", self.get("ra"))
                continue
            if self.r(0xe000e048) == 0xbeef0080:
                assert stop == -1, "unexpected reset"
                return
            assert 0 < p < len(self.rom), hex(p)
            if self.xw(self.r(p, 2)):
                self.set("pc", p + 2)
            else:
                try:
                    self.u.emu_start(p, END, count=1)
                except uc.UcError as e:
                    raise RuntimeError(f"CPU at {p:#x}") from e
        raise RuntimeError(f"instruction limit at {p:#x}")

    def control(self, payload=None, request=0xd7):
        # Invoke the real CherryUSB setup dispatcher and its registered callback.
        base = 0x20007200
        setup = struct.pack("<BBHHH", 0x41 if payload else 0xc1, request, 0x5344, 0, 16)
        self.u.mem_write(base, setup)
        self.w(base + 8, base + 32)
        self.w(base + 12, 16)
        if payload:
            self.u.mem_write(base + 32, payload)
        for reg, value in enumerate([0, base, base+8, base+12]):
            self.set(f"a{reg}", value)
        self.run(0x80b0 if self.fs else 0x2944, skip=(0x725a,) if not self.fs else ())
        if not self.get("a0"):
            return None
        return bytes(self.u.mem_read(self.r(base + 8), self.r(base + 12)))

    def service(self, reset=False, skip=()):
        if self.fs:
            self.set('s1', self.conf)
            self.run(0xc252, -1 if reset else 0xc256, skip)
            if not reset:
                assert self.get("a4") == self.r(self.conf+20, 1) and self.get("a5") == 1
        else:
            self.run(0x5b5e, -1 if reset else 0x45f6)

    def recv(self, message):
        buf = 0x20007505
        self.u.mem_write(buf, message)
        self.set("a0", buf)
        self.set("a1", len(message))
        self.set("a2", len(message))
        pc = 0xacfe if self.fs else 0x5254
        self.run(pc, pc+4)

    def queued(self):
        # Drain just one frame as a DMA transport would. The SPI wires,
        # device clocks and host controller are not simulated.
        base = 0x20002c8c if self.fs else 0x200010c8
        off = 0x1c if self.fs else 0xc
        idx = self.r(base + off - 4)
        assert self.r(base + off) == self.r(base + off + 4) + 1
        start = base + (0x1824 if self.fs else 0x24) + idx * 0xc0
        self.w(base + off - 4, (idx+1) % 32)
        self.w(base + off + 4, self.r(base+off))
        return bytes(self.u.mem_read(start, 16))


def pair():
    radio, bridge = Core(208, True), Core(305)
    assert bridge.control(frame()) is None
    bridge.recv(radio.queued())
    assert bridge.control() == REPLY + frame(0, OLD, 0)[4:]
    return radio, bridge


def restart():
    fs = Core(208)
    assert fs.control() == REPLY + frame(0, OLD, 0)[4:]
    for data in (bytes(16), frame(99), frame(addr=0), frame(token=0)):
        assert fs.control(data) is None
    assert fs.control(frame()) == b""
    assert fs.control(frame()) is None
    fs.service()
    assert fs.control()[5] == 1
    fs.w(fs.clock, 120000)
    fs.service(True)
    radio, bridge = pair()
    assert bridge.control(frame()) == b""
    bridge.service()
    assert bridge.control()[5] == 4
    radio.recv(bridge.queued())
    radio.service()
    bridge.recv(radio.queued())
    assert bridge.control()[5] == 1
    for core, delay in ((radio, 120000), (bridge, 220000)):
        core.w(core.clock, delay-1)
        core.service()
        core.w(core.clock, delay)
        core.service(True)
    _, bridge = pair()
    assert bridge.control(frame()) == b""
    bridge.service()
    bridge.w(bridge.clock, 1500001)
    bridge.service()
    assert bridge.control()[5] == 3
    print("PASS: FS and HS USB dispatcher, version handshake, invalid/busy requests, reset order and timeout")


if __name__ == "__main__":
    restart()
