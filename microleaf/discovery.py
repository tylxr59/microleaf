"""Minimal mDNS browser for `_nanoleafapi._tcp` (no third-party deps).

Answers may arrive directly from the device or via an mDNS reflector (e.g. a
UniFi gateway), so the device IP is taken from A records, not the UDP source.
"""

from __future__ import annotations

import socket
import struct
import time
from dataclasses import dataclass, field

MDNS_ADDR = ("224.0.0.251", 5353)
SERVICE = "_nanoleafapi._tcp.local"

T_A, T_PTR, T_TXT, T_SRV = 1, 12, 16, 33


@dataclass
class Found:
    instance: str
    host: str = ""
    port: int = 16021
    ip: str = ""
    txt: dict[str, str] = field(default_factory=dict)

    @property
    def name(self) -> str:
        return self.instance.split("._nanoleafapi")[0]

    @property
    def model(self) -> str:
        return self.txt.get("md", "")


def _query(name: str, qtype: int = T_PTR) -> bytes:
    header = struct.pack(">HHHHHH", 0, 0, 1, 0, 0, 0)
    qname = b"".join(bytes([len(p)]) + p.encode() for p in name.split(".")) + b"\0"
    return header + qname + struct.pack(">HH", qtype, 1)


def _read_name(buf: bytes, off: int) -> tuple[str, int]:
    labels: list[str] = []
    jumped, end, hops = False, off, 0
    while True:
        if off >= len(buf) or hops > 64:
            raise ValueError("bad name")
        ln = buf[off]
        if ln == 0:
            off += 1
            break
        if ln & 0xC0 == 0xC0:
            ptr = ((ln & 0x3F) << 8) | buf[off + 1]
            if not jumped:
                end = off + 2
            off, jumped, hops = ptr, True, hops + 1
            continue
        labels.append(buf[off + 1 : off + 1 + ln].decode(errors="replace"))
        off += 1 + ln
    return ".".join(labels), (end if jumped else off)


def parse_records(buf: bytes) -> list[tuple[str, int, object]]:
    """Return (name, type, data) for all answer/authority/additional RRs."""
    _id, _flags, qd, an, ns, ar = struct.unpack(">HHHHHH", buf[:12])
    off = 12
    for _ in range(qd):
        _, off = _read_name(buf, off)
        off += 4
    out: list[tuple[str, int, object]] = []
    for _ in range(an + ns + ar):
        name, off = _read_name(buf, off)
        rtype, _cls, _ttl, rdlen = struct.unpack(">HHIH", buf[off : off + 10])
        off += 10
        rd = buf[off : off + rdlen]
        data: object = rd
        if rtype == T_A and rdlen == 4:
            data = socket.inet_ntoa(rd)
        elif rtype == T_PTR:
            data = _read_name(buf, off)[0]
        elif rtype == T_SRV:
            _prio, _w, port = struct.unpack(">HHH", rd[:6])
            data = (port, _read_name(buf, off + 6)[0])
        elif rtype == T_TXT:
            kv: dict[str, str] = {}
            i = 0
            while i < len(rd):
                ln = rd[i]
                item = rd[i + 1 : i + 1 + ln].decode(errors="replace")
                k, _, v = item.partition("=")
                kv[k] = v
                i += 1 + ln
            data = kv
        out.append((name, rtype, data))
        off += rdlen
    return out


def discover(timeout: float = 3.0) -> list[Found]:
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM, socket.IPPROTO_UDP)
    sock.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_TTL, 255)
    sock.bind(("", 0))
    sock.settimeout(0.3)
    q = _query(SERVICE)
    # QU bit asks for unicast replies to our ephemeral port.
    q = q[:-2] + struct.pack(">H", 0x8001)
    found: dict[str, Found] = {}
    hosts: dict[str, str] = {}
    try:
        deadline = time.monotonic() + timeout
        next_send = 0.0
        while time.monotonic() < deadline:
            if time.monotonic() >= next_send:
                sock.sendto(q, MDNS_ADDR)
                next_send = time.monotonic() + 1.0
            try:
                buf, src = sock.recvfrom(9000)
            except socket.timeout:
                continue
            try:
                recs = parse_records(buf)
            except (ValueError, struct.error, IndexError):
                continue
            for name, rtype, data in recs:
                if rtype == T_PTR and name.lower() == SERVICE.lower():
                    found.setdefault(str(data), Found(str(data)))
                elif rtype == T_SRV:
                    f = found.setdefault(name, Found(name))
                    f.port, f.host = data  # type: ignore[misc]
                elif rtype == T_TXT:
                    found.setdefault(name, Found(name)).txt.update(data)  # type: ignore[arg-type]
                elif rtype == T_A:
                    hosts[name.lower()] = str(data)
            for f in found.values():
                if f.host and f.host.lower() in hosts:
                    f.ip = hosts[f.host.lower()]
                elif not f.ip and src[0] and not f.host:
                    f.ip = src[0]
    finally:
        sock.close()
    return [f for f in found.values() if f.ip]
