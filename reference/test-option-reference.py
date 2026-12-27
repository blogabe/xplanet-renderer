#!/usr/bin/env python3
"""Negative coverage and generated-output drift tests."""

import importlib.util
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


GENERATOR = Path(__file__).with_name("generate-option-reference.py")
SPEC = importlib.util.spec_from_file_location("option_reference", GENERATOR)
MOD = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MOD)


class OptionReference(unittest.TestCase):
    def setup_tree(self, folder):
        root = Path(folder)
        shutil.copytree(MOD.ROOT / "src", root / "src")
        for name in (MOD.MANIFEST, MOD.JSON_PATH, MOD.MAN_PATH):
            target = root / name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(MOD.ROOT / name, target)
        return root

    def test_scanner_ignores_guards_nested_arms_and_comments(self):
        text = '''
        match name {
            "known" | "also" if value == "not-a-key" => {
                // "not-a-key-either" =>
                match other { "nested" => go(), _ => {} }
            }
            "next" => braces(format!("another literal =>")),
            _ => (),
        }
        '''
        self.assertEqual(MOD.match_keys(text, "name", 1), {"known", "also", "next"})

    def test_changed_parsers_require_metadata_updates(self):
        tests = (
            ("src/scene/runtime/arguments.rs", '"-arc_file",', '"-new-flag",\n    "-arc_file",', "legacy: missing ['-new-flag']"),
            ("src/scene/runtime/configuration.rs", '"random_origin" | "random_target"', '"new_config" | "random_origin" | "random_target"', "conf: missing ['new_config']"),
            ("src/scene/runtime/document.rs", "    seed: Option<u32>,", "    new_clock_field: Option<u32>,\n    seed: Option<u32>,", "scene: missing ['clock.new_clock_field']"),
            ("src/scene/runtime/document.rs", "    twilight_deg: Option<u8>,", "    twilight_deg: Option<u8>,\n    new_light_field: Option<u8>,", "scene: missing ['lighting.new_light_field', 'system.bodies.*.lighting.new_light_field', 'system.defaults.lighting.new_light_field']"),
        )
        for path, old, new, expected in tests:
            with self.subTest(path=path), tempfile.TemporaryDirectory() as d:
                root = self.setup_tree(d)
                target = root / path
                source = target.read_text(encoding="utf-8")
                self.assertIn(old, source)
                target.write_text(source.replace(old, new, 1), encoding="utf-8")
                with self.assertRaises(ValueError) as error:
                    MOD.catalogue(root)
                self.assertIn(expected, str(error.exception))

    def test_release_preflights_and_development_applicability_are_exported(self):
        catalogue = MOD.catalogue(MOD.ROOT)
        groups = catalogue["groups"]
        self.assertIn("--validate", {entry["name"] for entry in groups["mode"]})
        self.assertTrue({"--monthly-earth-map", "--require-fixed-clock"} <= {
            entry["name"] for entry in groups["scene-option"]
        })
        for group in ("legacy", "exact-scene-option", "conf", "conf-pattern"):
            self.assertIn(group, catalogue["group_applicability"])
        self.assertIn("not the v2 release CLI", catalogue["legacy_parsing"]["applicability"])
        self.assertIn("LEGACY BODY CONFIGURATION KEYWORDS", MOD.man_page(catalogue))

    def test_stale_manual_fails_read_only_check(self):
        with tempfile.TemporaryDirectory() as d:
            root = self.setup_tree(d)
            manual = root / MOD.MAN_PATH
            stale = b"stale\n"
            manual.write_bytes(stale)
            result = subprocess.run(
                [sys.executable, "-B", str(GENERATOR), "--root", str(root), "--check"],
                check=False, capture_output=True, text=True,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("is stale", result.stderr)
            self.assertEqual(manual.read_bytes(), stale)


if __name__ == "__main__":
    unittest.main()
