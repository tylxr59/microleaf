"""Paired-device storage in $XDG_CONFIG_HOME/microleaf/devices.json (mode 0600)."""

from __future__ import annotations

import json
import os
from dataclasses import asdict, dataclass
from pathlib import Path

from .api import API_PORT, Nanoleaf


def config_dir() -> Path:
    base = os.environ.get("XDG_CONFIG_HOME") or os.path.expanduser("~/.config")
    return Path(base) / "microleaf"


@dataclass
class Device:
    name: str
    host: str
    token: str
    port: int = API_PORT
    model: str = ""

    def client(self, timeout: float = 5.0) -> Nanoleaf:
        return Nanoleaf(self.host, self.token, self.port, timeout)


class Store:
    def __init__(self, path: Path | None = None):
        self.path = path or config_dir() / "devices.json"
        self.devices: list[Device] = []
        self.default: str | None = None
        self.load()

    def load(self) -> None:
        if not self.path.exists():
            return
        data = json.loads(self.path.read_text())
        self.devices = [Device(**d) for d in data.get("devices", [])]
        self.default = data.get("default")

    def save(self) -> None:
        self.path.parent.mkdir(parents=True, exist_ok=True)
        tmp = self.path.with_suffix(".tmp")
        fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
        with os.fdopen(fd, "w") as f:
            json.dump({"default": self.default, "devices": [asdict(d) for d in self.devices]}, f, indent=2)
        os.replace(tmp, self.path)

    def get(self, key: str | None = None) -> Device | None:
        key = key or self.default
        if key is None:
            return self.devices[0] if self.devices else None
        for d in self.devices:
            if key in (d.host, d.name):
                return d
        return None

    def upsert(self, dev: Device) -> None:
        self.devices = [d for d in self.devices if d.host != dev.host]
        self.devices.append(dev)
        if self.default is None or self.get(self.default) is None:
            self.default = dev.host
        self.save()

    def remove(self, key: str) -> bool:
        dev = self.get(key)
        if dev is None:
            return False
        self.devices.remove(dev)
        if self.default in (dev.host, dev.name):
            self.default = self.devices[0].host if self.devices else None
        self.save()
        return True
