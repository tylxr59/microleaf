"""Metadata for Nanoleaf motion plugins and their options.

The controller reports installed plugins (uuid/name/type/description) via
`requestPlugins`, but not their option schemas, so option sets come from saved
effects using the plugin, falling back to the documented defaults below.
"""

from __future__ import annotations

import copy
from dataclasses import dataclass, field
from typing import Any


@dataclass(frozen=True)
class OptionSpec:
    label: str
    kind: str  # "int" | "float" | "bool" | "choice"
    default: Any
    minimum: float = 0
    maximum: float = 100
    choices: tuple[str, ...] = ()
    hint: str = ""


OPTION_SPECS: dict[str, OptionSpec] = {
    "transTime": OptionSpec("Transition time", "int", 20, 1, 600, hint="tenths of a second"),
    "delayTime": OptionSpec("Hold time", "int", 10, 0, 600, hint="tenths of a second"),
    "linDirection": OptionSpec("Direction", "choice", "right", choices=("left", "right", "up", "down")),
    "rotDirection": OptionSpec("Rotation", "choice", "cw", choices=("cw", "ccw")),
    "radialDirection": OptionSpec("Radial direction", "choice", "out", choices=("in", "out")),
    "loop": OptionSpec("Loop", "bool", True),
    "nColorsPerFrame": OptionSpec("Colors on screen", "int", 2, 1, 50),
    "mainColorProb": OptionSpec("Main color share", "float", 80.0, 0, 100, hint="percent"),
}

# Documented option sets for the stock color plugins.
DEFAULT_OPTIONS: dict[str, list[str]] = {
    "027842e4-e1d6-4a4c-a731-be74a1ebd4cf": ["transTime", "delayTime", "linDirection", "loop"],  # Flow
    "6970681a-20b5-4c5e-8813-bdaebc4ee4fa": ["transTime", "linDirection", "loop", "nColorsPerFrame"],  # Wheel
    "713518c1-d560-47db-8991-de780af71d1e": ["transTime", "delayTime", "loop"],  # Burst/Explode
    "b3fd723a-aae8-4c99-bf2b-087159e0ef53": ["transTime", "delayTime", "loop"],  # Fade
    "ba632d3e-9c2b-4413-a965-510c839b3f71": ["transTime", "delayTime"],  # Random
    "70b7c636-6bf8-491f-89c1-f4103508d642": ["transTime", "delayTime", "mainColorProb"],  # Highlight
}


@dataclass
class PluginInfo:
    uuid: str
    name: str
    type: str  # "color" | "rhythm"
    description: str = ""
    options: list[dict] = field(default_factory=list)  # [{"name":..,"value":..}]


def _default_options(uuid: str) -> list[dict]:
    return [{"name": n, "value": OPTION_SPECS[n].default} for n in DEFAULT_OPTIONS.get(uuid, [])]


def catalog(device_plugins: list[dict], effects: list[dict]) -> list[PluginInfo]:
    """Merge plugins reported by the device with ones seen in saved effects."""
    templates: dict[str, dict] = {}
    for e in effects:
        if e.get("animType") == "plugin" and e.get("pluginUuid"):
            templates.setdefault(e["pluginUuid"], e)
    out: dict[str, PluginInfo] = {}
    for p in device_plugins:
        uuid = p.get("uuid")
        if uuid:
            out[uuid] = PluginInfo(uuid, p.get("name") or uuid[:8], p.get("type") or "color", p.get("description", ""))
    for uuid, eff in templates.items():
        out.setdefault(uuid, PluginInfo(uuid, uuid[:8], eff.get("pluginType", "color")))
    for uuid, info in out.items():
        tmpl = templates.get(uuid)
        info.options = copy.deepcopy(tmpl.get("pluginOptions", [])) if tmpl else _default_options(uuid)
        if not info.options:
            info.options = _default_options(uuid)
    return sorted(out.values(), key=lambda p: (p.type != "color", p.name.lower()))


def spec_for(name: str, value: Any) -> OptionSpec:
    if name in OPTION_SPECS:
        return OPTION_SPECS[name]
    if isinstance(value, bool):
        return OptionSpec(name, "bool", value)
    if isinstance(value, int):
        return OptionSpec(name, "int", value, 0, 1000)
    if isinstance(value, float):
        return OptionSpec(name, "float", value, 0, 1000)
    return OptionSpec(name, "choice", value, choices=(str(value),))


def new_plugin_effect(name: str, plugin: PluginInfo, palette: list[dict], options: list[dict]) -> dict:
    return {
        "animName": name,
        "animType": "plugin",
        "colorType": "HSB",
        "palette": palette,
        "pluginType": plugin.type,
        "pluginUuid": plugin.uuid,
        "pluginOptions": options,
        "version": "2.0",
    }
