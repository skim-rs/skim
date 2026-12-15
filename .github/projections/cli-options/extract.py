"""Extractor for the "cli-options" projection: the `sk` command-line flags.

Reads the `SkimOptions` struct in src/options.rs and emits one entity per clap
flag, inside a group for its `help_heading` (Search, Interface, Layout, ...).
Source parsing only: nothing is built or run.
"""

import os
import re

from projections import request, result

SOURCE = "src/options.rs"
FIELD = re.compile(r"^\s*(?:pub(?:\(\w+\))? )?(\w+)\s*:\s*(.+?),\s*$")
STR_ARG = r'{}\s*=\s*(r?"(?:[^"\\]|\\.)*"|\'.\')'


def str_arg(attrs, name):
    m = re.search(STR_ARG.format(name), attrs)
    return m.group(1).lstrip("r").strip("\"'") if m else None


with open(os.path.join(request.root, SOURCE), encoding="utf-8") as f:
    lines = f.read().split("\n")

start = next(i for i, line in enumerate(lines) if line.startswith("pub struct SkimOptions"))
entities, relationships = {}, {}
doc, attrs = [], []
for number, line in enumerate(lines[start + 1 :], start + 2):
    if line.startswith("}"):
        break
    stripped = line.strip()
    if stripped.startswith("///"):
        doc.append(stripped[3:].strip())
        continue
    field = FIELD.match(line)
    if not field:
        attrs.append(stripped)
        continue
    name, rust_type = field.groups()
    text = " ".join(attrs)
    help_line = next((d for d in doc if d), "")
    doc, attrs = [], []
    # Fields without a clap `arg(...)`, or with `skip`, are not flags.
    arg = re.search(r"\b(?:arg|clap)\((.*)\)", text)
    if not arg or re.search(r"\bskip\b", arg.group(1)):
        continue
    a = arg.group(1)
    long = str_arg(a, "long") or (name.replace("_", "-") if re.search(r"\blong\b", a) else None)
    short = str_arg(a, "short") or (name[0] if re.search(r"\bshort\b", a) else None)
    flag = f"--{long}" if long else f"-{short}"
    heading = str_arg(a, "help_heading") or "Other"
    if re.search(r"\bhide\s*=\s*true", a):
        heading = "Hidden"
    data = {"field": name, "type": rust_type, "help": help_line}
    if short:
        data["short"] = f"-{short}"
    aliases = re.findall(STR_ARG.format(r"\balias"), a)
    if aliases:
        data["aliases"] = ", ".join(f"--{x.strip(chr(34))}" for x in aliases)
    default = str_arg(a, "default_value")
    if default is not None:
        data["default"] = default
    group = f"heading:{heading}"
    entities.setdefault(group, {"kind": "module", "label": heading, "data": {}})
    entities[f"option:{flag}"] = {
        "kind": "option",
        "label": flag + (f" / -{short}" if short and long else ""),
        "data": data,
        "evidence": [{"kind": "file", "source": SOURCE, "location": {"line": number}}],
    }
    relationships[f"contains:{group}->{flag}"] = {"kind": "contains", "from": group, "to": f"option:{flag}"}

assert any(e["kind"] == "option" for e in entities.values()), "no flags found in SkimOptions"
result(entities=entities, relationships=relationships)
