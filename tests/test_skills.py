"""Exercise profile installation without touching the invoking user's home."""

import os
import shutil
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import skills


class Skills(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        shutil.copytree(skills.ROOT / "skills", self.root / "skills")
        self.pack = skills.catalog(self.root, "amk")
        with patch.dict(
            os.environ, {"HOME": tmp.name, "USERPROFILE": tmp.name}, clear=True
        ):
            self.clients = list(skills.destinations().values())
        self.assertTrue(all(c.is_relative_to(self.root) for c in self.clients))

    def test_roundtrip(self):
        def run(action):
            return skills.sync(skills.catalog(self.root, "amk"), self.clients, action)

        self.assertEqual(run("install"), 36)
        self.assertEqual(run("install"), 0)
        self.assertEqual(run("check"), 0)
        source = self.root / "skills/amk-guide/SKILL.md"
        source.write_bytes(source.read_bytes() + b"\nReviewed revision.\n")
        with self.assertRaises(ValueError):
            run("check")
        self.assertEqual(run("update"), 4)
        self.assertEqual(run("check"), 0)
        self.assertEqual(run("remove"), 36)
        self.assertEqual(run("remove"), 0)

    def test_refuse_foreign_folder_before_any_write(self):
        foreign = self.clients[-1] / "amk-recipes"
        foreign.mkdir(parents=True)
        for action in ["install", "update", "remove"]:
            with self.assertRaises(ValueError):
                skills.sync(self.pack, self.clients, action)
            self.assertFalse(self.clients[0].exists())
            self.assertTrue(foreign.exists())

    def test_preserve_local_edits(self):
        skills.sync(self.pack, self.clients, "install")
        local = self.clients[-1] / "amk-guide/SKILL.md"
        local.write_text("custom")
        for action in ["check", "update", "remove"]:
            with self.assertRaises(ValueError):
                skills.sync(self.pack, self.clients, action)
        self.assertEqual(local.read_text(), "custom")

    def test_wrong_name(self):
        source = self.root / "skills/amk-guide/SKILL.md"
        source.write_text(source.read_text().replace("name: amk-guide", "name: other"))
        with self.assertRaises(ValueError):
            skills.catalog(self.root, "amk")


if __name__ == "__main__":
    unittest.main()
