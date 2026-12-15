"""Extractor for the "default-keymap" projection: sk's default key bindings.

Reads `get_default_key_map()` in src/binds.rs and emits each bound key, each
action, and a `triggers` relationship from a key to every action in its chain
(chain position in the relationship's data). Source parsing only.
"""

import os
import re

from projections import request, result

SOURCE = "src/binds.rs"
INSERT = re.compile(r"ret\.insert\((.+?),\s*vec!\[(.*)\]\);")
KEY_EVENT = re.compile(r"KeyEvent::new\(KeyCode::(\w+)(?:\('(.)'\))?,\s*KeyModifiers::(\w+)(?:\(\))?\)")
SKIM_EVENT = re.compile(r"SkimEvent::(\w+)\.key_event\(\)")
MODS = {"NONE": "", "CONTROL": "ctrl-", "ALT": "alt-", "SHIFT": "shift-", "all": "any-"}


def kebab(name):
    return re.sub(r"(?<!^)(?=[A-Z])", "-", name).lower()


def key_name(expr):
    m = KEY_EVENT.fullmatch(expr.strip())
    if m:
        code, char, mods = m.groups()
        return MODS[mods] + (char if code == "Char" else kebab(code))
    m = SKIM_EVENT.fullmatch(expr.strip())
    if m:
        return kebab(m.group(1))
    raise ValueError(f"unrecognised key expression: {expr}")


with open(os.path.join(request.root, SOURCE), encoding="utf-8") as f:
    text = f.read()

body = text[text.index("pub fn get_default_key_map()") :]
body = body[: body.index("\n}\n")]
entities, relationships = {}, {}
for m in INSERT.finditer(body):
    key = key_name(m.group(1))
    # `Action::Down(1), Action::Up(1)` -> ["down(1)", "up(1)"]; args stay in the action id.
    chain = [kebab(name) + (args if args and args != "(None)" else "") for name, args in re.findall(r"Action::(\w+)(\([^)]*\))?", m.group(2))]
    entities[f"key:{key}"] = {
        "kind": "key",
        "label": key,
        "data": {"chain": "+".join(chain)},
        "evidence": [{"kind": "file", "source": SOURCE}],
    }
    for action in chain:
        entities.setdefault(f"action:{action}", {"kind": "action", "label": action, "data": {}})
        relationships[f"triggers:{key}->{action}"] = {
            "kind": "triggers",
            "from": f"key:{key}",
            "to": f"action:{action}",
        }

assert any(e["kind"] == "key" for e in entities.values()), "no bindings found in get_default_key_map"
result(entities=entities, relationships=relationships)
