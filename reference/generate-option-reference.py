#!/usr/bin/env python3
"""Check renderer grammar coverage and produce the JSON catalogue and man page."""

import argparse
import csv
import json
import re
import sys
import textwrap
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MANIFEST = "reference/option-metadata.tsv"
JSON_PATH = "docs/xplanet.schema.json"
MAN_PATH = "docs/man/xplanet.1"
MANUAL_DATE = "December 5, 2026"
GROUPS = {
    "mode": "COMMAND MODES",
    "legacy": "LEGACY COMMAND OPTIONS",
    "exact-scene-option": "EXACT LEGACY SCENE OPTIONS",
    "scene-option": "OPTIONS FOR SCENE MODE",
    "timeline-option": "OPTIONS FOR TIMELINE MODE",
    "conf": "LEGACY BODY CONFIGURATION KEYWORDS",
    "conf-pattern": "LEGACY CONFIGURATION KEY PATTERNS",
    "marker": "MARKER RECORD KEYWORDS",
    "arc": "ARC RECORD KEYWORDS",
    "satellite": "SATELLITE RECORD KEYWORDS",
    "spice": "SPICE ANNOTATION KEYWORDS",
    "scattering": "ATMOSPHERE RECIPE KEYWORDS",
    "scene": "PORTABLE SCENE FIELDS",
}

LEGACY_APPLICABILITY = {
    "legacy": (
        "Legacy command syntax is for the development compatibility build. "
        "Only options explicitly supported by --import-legacy are accepted as migration input."
    ),
    "exact-scene-option": (
        "Exact legacy scene switches are for the development compatibility CLI. "
        "Use authored scene fields for the release renderer."
    ),
    "conf": (
        "Legacy .conf keywords are reference and migration input, not v2 runtime configuration."
    ),
    "conf-pattern": (
        "These .conf keyword families are reference and migration input, not v2 runtime configuration."
    ),
}

# This is a tokenizer for the explicitly named parser declarations below, not
# a Rust parser. Quoted errors, comments, and nested match values are never
# mistaken for first-level keyword patterns. If a declaration moves or its
# grammar stops being a match, this check fails rather than silently omitting it.
LEX = re.compile(
    r'''//[^\n]*|/\*.*?\*/|r(?P<hashes>\#{0,16})".*?"(?P=hashes)|'''
    r'''b?"(?:[^"\\]|\\.)*"|b?'(?:[^'\\]|\\.)'|=>|[A-Za-z_][A-Za-z_0-9]*|[^\s]''',
    re.DOTALL,
)
LITERAL = re.compile(r'"[A-Za-z_0-9-]+"')


def tokens(text):
    return [m[0] for m in LEX.finditer(text) if not m[0].startswith(("//", "/*"))]


def block(items, start):
    """Return the tokens inside a brace or bracket declaration."""
    close = {"(": ")", "[": "]", "{": "}"}
    stack = [close[items[start]]]
    for i in range(start + 1, len(items)):
        token = items[i]
        if token in close:
            stack.append(close[token])
        elif token in close.values():
            if token != stack.pop():
                raise ValueError("unbalanced parser declaration")
            if not stack:
                return items[start + 1 : i]
    raise ValueError("unterminated parser declaration")


def literal_arms(items):
    keys = set()
    close = {"(": ")", "[": "]", "{": "}"}
    start = 0
    arrow = None
    stack = []
    block_arm = False
    for i, token in enumerate(items):
        if token == "=>" and not stack:
            pattern = items[start:i]
            if "if" in pattern:
                pattern = pattern[: pattern.index("if")]
            if (
                pattern
                and all(LITERAL.fullmatch(key) for key in pattern[::2])
                and all(t == "|" for t in pattern[1::2])
            ):
                keys.update(json.loads(key) for key in pattern[::2])
            arrow = i
        elif token in close:
            if not stack:
                block_arm = token == "{" and arrow == i - 1
            stack.append(close[token])
        elif token in close.values():
            if not stack or token != stack.pop():
                raise ValueError("unbalanced match arm")
            if block_arm and not stack:
                start = i + 1
        elif token == "," and not stack:
            start = i + 1
    return keys


def match_keys(text, expression, expected_matches=None):
    items = tokens(text)
    prefix = tokens("match " + expression + " {")
    matches = [
        literal_arms(block(items, i + len(prefix) - 1))
        for i, token in enumerate(items)
        if token == "match" and items[i : i + len(prefix)] == prefix
    ]
    if not matches or (expected_matches is not None and len(matches) != expected_matches):
        raise ValueError(f"expected {expected_matches or 'at least one'} match for {expression!r}, found {len(matches)}")
    return set().union(*matches)


def one(pattern, source):
    values = re.findall(pattern, source, re.MULTILINE)
    if len(values) != 1:
        raise ValueError(f"expected one declaration for {pattern!r}, found {len(values)}")
    return values[0]


def inventory(root):
    def read(name):
        return (root / "src" / name).read_text(encoding="utf-8")

    arg = read("scene/runtime/arguments.rs")
    config = read("scene/runtime/configuration.rs")
    document = read("scene/runtime/document.rs")
    timeline = read("scene/timeline.rs")
    atmosphere = read("render/atmosphere.rs")
    scatter = read("render/atmosphere_tables.rs")

    legacy = re.findall(r'"(-[A-Za-z0-9_-]+)"', one(r"(?s)const LEGACY_SWITCHES:.*?=\s*&?\s*\[(.*?)\];", arg))
    if len(legacy) != len(set(legacy)):
        raise ValueError("duplicated name in legacy option parser")
    known_value_arms = match_keys(arg, "key", 1)
    # Some selectors don't take a value and are handled before the keyword
    # match. The legacy validator also accepts only as the first token.
    known_no_value = set(re.findall(r'\bif key == "(-[^"]+)"', arg))
    direct_dispatch = set(re.findall(r'\|arg\| matches!\(arg.as_str\(\), "(-[a-z-]+)"', read("scene/runtime/command.rs")))
    grouped_no_value = set()
    grouped = r'if matches!\(\s*key,\s*("[^"]+"(?:\s*\|\s*"[^"]+")*)\s*\)'
    for guard in re.finditer(grouped, arg):
        # A direct refusal may name retired options for a clearer error. It
        # does not implement them, unlike a guard that consumes those options.
        if not re.match(r'\s*\{\s*return Err\b', arg[guard.end():]):
            grouped_no_value.update(re.findall(r'"(-[^"]+)"', guard[1]))
    implemented = known_value_arms | known_no_value | grouped_no_value | direct_dispatch
    exact_scene = {option for option in implemented if option.startswith("--")}
    implemented.difference_update(exact_scene)

    # Rendered config matches and alias rewrites include validation-only
    # checks of the same names. Use the union of actual accepted patterns.
    keywords = match_keys(config, "key", 5)
    wildcard_families = {
        prefix + "*"
        for prefix in re.findall(r'key\.starts_with\("([a-z_]+)"\)', config)
    }

    scene = set()
    scene_structs = {
        "WireScene": "",
        "Camera": "camera.",
        "TomlTarget": "target.",
        "SystemSpec": "system.",
        "Clock": "clock.",
        "Replay": "replay.",
        "ReplayChapter": "replay.chapters.",
        "ReplayCameraKey": "replay.camera.",
        "Textures": "maps.",
        "EphemerisSpec": "ephemeris.",
        "SpiceSpec": "spice.",
        "BodyLighting": "lighting.",
        "RayleighSpec": "lighting.rayleigh.",
        "BodyTextures": "system.bodies.*.maps.",
        "BodyStyleSpec": "system.bodies.*.",
        "BodyGroundLayers": "system.bodies.*.layers.",
        "BodyGridSpec": "system.bodies.*.layers.grid.",
        "BodyAnnotation": "system.bodies.*.annotation.",
        "Layers": "layers.",
        "Output": "output.",
        "StatusLabel": "label.",
    }
    for kind, prefix in scene_structs.items():
        fields = one(rf"(?s)struct {kind} \{{(.*?)\n\}}", document)
        if any(word in fields for word in ("serde(rename", "serde(alias", "serde(flatten", "serde(skip")):
            raise ValueError(f"{kind} changes wire field names; extend the schema inventory")
        scene.update(prefix + f for f in re.findall(r"(?m)^    ([a-z][a-z0-9_]*):", fields))

    # All body-scoped lighting fields share the same target shorthand.
    scene.update("system.bodies.*." + field for field in tuple(scene) if field.startswith("lighting."))
    scene.update("system.defaults." + field.split("*.", 1)[1] for field in tuple(scene) if field.startswith("system.bodies.*.") and field.split("*.", 1)[1] not in {"name", "maps.day", "maps.no_default_map", "maps.night", "maps.specular"})

    # Command switches are observed where dispatched rather than inferred from help.
    main = read("main.rs")
    mode = set(re.findall(r'\bmode == "(--[a-z0-9-]+)"', main))
    for pattern in re.findall(r'matches!\(\s*mode\.as_str\(\),\s*("[^"]+"(?:\s*\|\s*"[^"]+")*)\s*\)', main):
        mode.update(re.findall(r'"(--[a-z0-9-]+)"', pattern))
    mode.update(re.findall(r'\|s\| s == "(--[a-z-]+)"', arg))
    mode.update(re.findall(r'\bSome\("(--[a-z-]+)"\)\s*=>', read("scene/runtime/command.rs")))
    projections = one(r"(?s)const PROJECTIONS:.*?=\s*&?\s*\[(.*?)\];", arg)
    return {
        "mode": mode,
        "legacy": set(legacy),
        "exact-scene-option": exact_scene,
        "scene-option": set(re.findall(r'\bflag\s*(?:==|!=)\s*"(--[a-z-]+)"', document)),
        "timeline-option": set(re.findall(r'\("(--[a-z-]+)", ', timeline))
        | set(re.findall(r'\b(?:help|flag) == "(--[a-z-]+)"', timeline)),
        "conf": keywords,
        "conf-pattern": wildcard_families,
        "marker": match_keys(read("overlay/markers.rs"), "name", 1),
        "arc": match_keys(read("overlay/arcs.rs"), "key", 1),
        "satellite": match_keys(read("overlay/satellites.rs"), "k", 1),
        "spice": match_keys(read("scene/runtime/spice_layers.rs"), "key.to_ascii_lowercase().as_str()", 1),
        "scattering": set(re.findall(r'\b(?:axis|scalar)\("([A-Z_]+)"', atmosphere + scatter))
        | set(re.findall(r'(?:Some\(|!=\s*|==\s*)"([A-Z_]{2,})"', atmosphere + scatter)),
        "scene": scene,
    }, implemented, {
        "legacy_projection_prefixes": dict(re.findall(r'\("([a-z_]+)", "([a-z_]+)"\)', projections)),
        "body_names": one(r'const RANDOM_BODY_NAMES: &str = "([^"]+)";', arg).split(),
        "authored_north_names": [
            name.lower()
            for name in re.findall(r"(?m)^    ([A-Z][A-Za-z0-9]*),", one(
                r"(?s)enum AuthoredNorth \{(.*?)\n\}", document
            ))
        ],
        "authored_projection_names": [
            re.sub(r"(?<=[a-z])([A-Z])", r"_\1", name).lower()
            for name in re.findall(r"(?m)^    ([A-Z][A-Za-z0-9]*),", one(
                r"(?s)enum ProjectionName \{(.*?)\n\}", document
            ))
        ],
    }


def catalogue(root):
    actual, implemented, values = inventory(root)
    entries = {group: {} for group in GROUPS}
    with (root / MANIFEST).open(encoding="utf-8", newline="") as stream:
        for line, row in enumerate(csv.reader(stream, delimiter="\t", quoting=csv.QUOTE_NONE), 1):
            if not row or row[0].startswith("#"):
                continue
            if len(row) != 6:
                raise ValueError(f"{MANIFEST}:{line}: expected six tab-separated fields")
            group, name, kind, syntax, status, summary = row
            if group not in entries or name in entries[group] or not name:
                raise ValueError(f"{MANIFEST}:{line}: duplicate or unknown group/name")
            if (status not in {"supported", "deprecated", "ignored", "retired", "compatibility"}
                    or (status == "compatibility" and group != "scene") or not summary):
                raise ValueError(f"{MANIFEST}:{line}: invalid status or missing description")
            if (kind == "flag") != (syntax == "-"):
                raise ValueError(f"{MANIFEST}:{line}: flag and syntax disagree")
            entries[group][name] = {
                "name": name,
                "value_kind": kind,
                "syntax": None if syntax == "-" else syntax,
                "status": status,
                "description": summary,
            }
    problems = []
    for group in ("legacy", "conf"):
        for entry in entries[group].values():
            alias = re.fullmatch(r"Alias for ([-A-Za-z_]+)\.", entry["description"])
            if alias:
                target = alias[1]
                if target not in entries[group] or target == entry["name"]:
                    problems.append(f"{group}: invalid alias {entry['name']} -> {target}")
                entry["alias_of"] = target
    for name, expected in actual.items():
        registered = set(entries[name])
        if expected != registered:
            problems.append(f"{name}: missing {sorted(expected - registered)}, stale {sorted(registered - expected)}")
    # The unavailable XYZ command has a dedicated rejection branch; other
    # retired names are only reserved so abbreviations don't change behavior.
    rejected = {name for name, entry in entries["legacy"].items() if entry["status"] == "retired"}
    if (implemented - {"-XYZ_file"}) & rejected:
        problems.append(f"retired options with active parser branches: {sorted((implemented - {'-XYZ_file'}) & rejected)}")
    if actual["legacy"] - rejected - implemented:
        problems.append(f"described as available without a parser branch: {sorted(actual['legacy'] - rejected - implemented)}")
    if implemented - actual["legacy"]:
        problems.append(f"parser branches missing from the legacy table: {sorted(implemented - actual['legacy'])}")
    if problems:
        raise ValueError("\n".join(problems))
    return {
        "schema_version": 1,
        "format": "xplanet-option-catalogue",
        "description": "Renderer syntax for authored TOML runtime scenes, with a separate legacy compatibility and migration reference. The renderer remains authoritative for dependent constraints, runtime assets and feature availability.",
        "group_applicability": LEGACY_APPLICABILITY,
        "legacy_parsing": {
            "applicability": "Development compatibility CLI, not the v2 release CLI. The importer has its own supported subset.",
            "leading_dashes": "Canonical legacy switches accept - and --.",
            "abbreviation": "A unique prefix is accepted, except for fixed command-mode tokens. Retired tokens still participate in ambiguity resolution.",
            "assignment": "Value-taking legacy switches accept a separate value or a single OPTION=VALUE argument.",
        },
        "groups": {
            group: [v for _, v in sorted(rows.items()) if v["status"] != "compatibility"]
            for group, rows in entries.items()
        },
        "named_values": values,
        "out_of_scope": [
            "Command options owned by the Xplanet launcher rather than the renderer.",
            "Positional record formats, such as camera rows, TLE, OMM CSV and ephemeris tables; this catalogue describes names rather than external positional or provider formats.",
            "A complete validator for numerical, cross-field, record, build-feature or asset constraints; use xplanet2 --validate --scene for the actual authored input.",
        ],
    }


def roff(text):
    # Don't let marker syntax or a leading control character become a macro.
    escaped = text.replace("\\", r"\e").replace("-", r"\-")
    return r"\&" + escaped if escaped.startswith((".", "'")) else escaped


def man_page(data):
    def prose(s):
        return [roff(line) for line in textwrap.wrap(s, 72, break_long_words=False, break_on_hyphens=False)]

    lines = [
        '.\\" Generated by reference/generate-option-reference.py. Do not edit.',
        f'.TH XPLANET2 1 "{MANUAL_DATE}" "Xplanet" "User Commands"',
        ".SH NAME",
        r"xplanet2 \- render a planet or another solar-system body",
        ".SH SYNOPSIS",
        r".B xplanet2 \-\-scene SCENE.toml \-\-output FILE.png",
        ".br",
        r".B xplanet2 \-\-validate \-\-scene SCENE.toml",
        ".br",
        r".B xplanet2 \-\-frame\-pipe WIDTHxHEIGHT \-\-scene SCENE.toml",
        ".br",
        r".B xplanet2 \-\-import\-legacy CONFIG.conf \-\-write SCENE.toml \-\- [render options]",
        ".br",
        r".B xplanet2 \-\-timeline START END STEP \-\-plan",
        ".SH DESCRIPTION",
        *prose(data["description"]),
        ".PP",
        "Release builds take authored TOML at runtime. Legacy switches below describe the",
        "development compatibility build and, where applicable, importer options.",
        "New command modes must be spelled in full.",
        "Optional codecs, FreeType and CSPICE depend on the installed build.",
    ]
    for group, entries in data["groups"].items():
        if not entries:
            continue
        lines.append(".SH " + GROUPS[group])
        if group in data["group_applicability"]:
            lines.extend(prose(data["group_applicability"][group]))
        for entry in entries:
            label = entry["name"]
            if entry["syntax"]:
                label += (" " if label.startswith("-") else " = ") + entry["syntax"]
            lines.extend([".TP", ".B " + roff(label)])
            qualifier = {"supported": "", "deprecated": "Deprecated: ", "ignored": "Ignored: ", "retired": "Retired: "}[entry["status"]]
            lines.extend(prose(qualifier + entry["description"]))
    lines.extend([
        ".SH BODIES",
        *prose(", ".join(data["named_values"]["body_names"])),
        ".SH SEE ALSO",
        r".B xplanet \-\-dump\-schema",
        *prose("The exported option catalogue includes named values and exact legacy projection prefixes."),
    ])
    return "\n".join(lines) + "\n"


def main():
    p = argparse.ArgumentParser(description=__doc__)
    modes = p.add_mutually_exclusive_group()
    modes.add_argument("--check", action="store_true", help="check source coverage and generated files without writing")
    modes.add_argument("--inventory", action="store_true", help="print names extracted from checked parser declarations")
    p.add_argument("--root", type=Path, default=ROOT, help=argparse.SUPPRESS)
    args = p.parse_args()
    try:
        if args.inventory:
            actual, implemented, _ = inventory(args.root)
            print(json.dumps({k: sorted(v) for k, v in actual.items()}, indent=2))
            print("Legacy implemented:", " ".join(sorted(implemented)), file=sys.stderr)
            return 0
        data = catalogue(args.root)
        outputs = {
            JSON_PATH: json.dumps(data, indent=2, ensure_ascii=False) + "\n",
            MAN_PATH: man_page(data),
        }
        for name, content in outputs.items():
            path = args.root / name
            if args.check:
                if not path.is_file() or path.read_bytes() != content.encode("utf-8"):
                    raise ValueError(f"{name} is stale; regenerate the renderer option reference")
            else:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(content.encode("utf-8"))
        return 0
    except (OSError, ValueError) as e:
        p.exit(1, f"option-reference: {e}\n")


if __name__ == "__main__":
    raise SystemExit(main())
