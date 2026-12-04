"""Publication transaction regressions, without a forge write."""

import hashlib
import importlib.util
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

SCRIPT = Path(__file__).resolve().parents[1] / "release/publish-gitea.py"
SPEC = importlib.util.spec_from_file_location("publish_gitea", SCRIPT)
publish = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(publish)

TAG = "v0.1.0-beta.4"
SOURCE = "a" * 40
INDEX = "release-evidence.json"


class Forge:
    def __init__(self):
        self.release = None
        self.assets = {}
        self.changes = []
        self.tag_sha = SOURCE

    def json(self, path, method="GET", payload=None, **kwargs):
        if method == "POST":
            self.changes.append("create")
            assert payload["draft"] is True
            self.release = {"id": 12, **payload}
            return self.release
        if method == "PATCH":
            self.changes.append("publish")
            self.release.update(payload)
            return self.release
        if path.endswith("/assets"):
            return [{"name": name, "size": len(content)} for name, content in self.assets.items()]
        if path.endswith(f"/releases/tags/{TAG}"):
            return self.release
        if path.endswith(f"/tags/{TAG}"):
            return {"commit": {"sha": self.tag_sha}}
        raise AssertionError(path)

    def digest_attachment(self, asset, size):
        return hashlib.sha256(self.assets[asset["name"]]).hexdigest()

    def upload(self, service, release_path, path, record):
        assert self.release["draft"]
        self.changes.append(path.name)
        self.assets[path.name] = path.read_bytes()


class PublishTest(unittest.TestCase):
    def setUp(self):
        folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.assets = {}
        for name, data in {"tool.tar.gz": b"tool", INDEX: b"evidence"}.items():
            path = folder / name
            path.write_bytes(data)
            self.assets[name] = path, publish.asset_record(path, "x86_64-unknown-linux-gnu")
        self.forge = Forge()

    def run_publish(self):
        return publish.publish_release(self.forge, TAG, SOURCE, self.assets, "notes")

    def test_publish_verifies_draft_and_is_idempotent(self):
        with patch.object(publish, "upload", self.forge.upload):
            self.assertFalse(self.run_publish()["draft"])
            self.run_publish()
        self.assertEqual(self.forge.changes, ["create", "tool.tar.gz", INDEX, "publish"])

    def test_interruption_leaves_a_draft_and_resumes_only_missing_assets(self):
        def fail_index(service, path, asset, record):
            if asset.name == INDEX:
                raise ConnectionError("interrupted")
            self.forge.upload(service, path, asset, record)

        with patch.object(publish, "upload", fail_index):
            with self.assertRaises(ConnectionError):
                self.run_publish()
        self.assertTrue(self.forge.release["draft"])
        self.assertEqual(self.forge.changes, ["create", "tool.tar.gz"])
        with patch.object(publish, "upload", self.forge.upload):
            self.assertFalse(self.run_publish()["draft"])
        self.assertEqual(self.forge.changes, ["create", "tool.tar.gz", INDEX, "publish"])

    def test_rejects_changed_public_bytes_and_a_moved_tag(self):
        with patch.object(publish, "upload", self.forge.upload):
            self.forge.tag_sha = "b" * 40
            with self.assertRaisesRegex(publish.PublicationError, "tag moved"):
                self.run_publish()
            self.assertTrue(self.forge.release["draft"])
            self.forge.tag_sha = SOURCE
            self.run_publish()
            self.forge.assets["tool.tar.gz"] = b"oops"
            with self.assertRaisesRegex(publish.PublicationError, "published bytes differ"):
                self.run_publish()
        self.assertEqual(self.forge.changes, ["create", "tool.tar.gz", INDEX, "publish"])


if __name__ == "__main__":
    unittest.main()
