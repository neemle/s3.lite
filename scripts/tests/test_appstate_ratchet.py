"""Unit tests of scripts/appstate_ratchet.py (burn-down ratchet of AppState uses and of the concrete hub types, DOS-100):
python -m unittest discover -s scripts/tests"""
import json
import os
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, ".."))
import appstate_ratchet as A  # noqa: E402


def write(root, rel, text):
    path = os.path.join(root, rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf8") as fh:
        fh.write(text)


class RatchetTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.root = self.dir.name
        self.saved = (A.ROOT, A.BASELINE)
        A.ROOT = self.root
        A.BASELINE = os.path.join(self.root, "arch", "appstate_baseline.json")
        os.makedirs(os.path.dirname(A.BASELINE))

    def tearDown(self):
        A.ROOT, A.BASELINE = self.saved
        self.dir.cleanup()

    def test_counts_state_uses_and_foreign_hub_names_per_crate(self):
        write(self.root, "crates/s3lite-api/src/a.rs", "fn f(app: &AppState) { app.iam.iam_sys.x(); let _: IAMSys; let _: NotificationSys; }\n")
        write(self.root, "crates/s3lite-iam/src/b.rs", "fn g(app: &AppState) { let _: IAMSys; let _: NotificationSys; }\n")
        write(self.root, "crates/s3lite-api/src/a_tests.rs", "fn t(app: &AppState) {}\n")
        write(self.root, "crates/s3lite-app/src/c.rs", "fn w(app: &AppState) { let _: IAMSys; }\n")
        got = A.count()
        self.assertEqual(got["s3lite-api"], {"app_state_type": 1, "slice_field": 1, "slice_accessor": 0, "owner_cells": 0, "hub_concrete": 2})
        # the owner of IAMSys may name it; it may not name the notification system
        self.assertEqual(got["s3lite-iam"]["hub_concrete"], 1)
        # the composition root is exempt from the hub count
        self.assertEqual(got["s3lite-app"]["hub_concrete"], 0)

    def test_a_field_that_only_shares_a_slice_name_is_not_a_slice_use(self):
        write(self.root, "crates/s3lite-notify/src/k.rs",
              "fn close(&self) { self.batch.as_ref().map(|b| b.close()); info.buckets.clone(); x.iam.is_none(); }\n")
        self.assertNotIn("s3lite-notify", A.count(), "Option and Clone adapters after a slice name are no slice use")
        write(self.root, "crates/s3lite-notify/src/k.rs", "fn f(app: &App) { app.batch.batch_config.read(); }\n")
        self.assertEqual(A.count()["s3lite-notify"]["slice_field"], 1, "a real field of a slice is still counted")

    def test_a_rise_fails_the_check_and_a_fall_does_not(self):
        write(self.root, "crates/s3lite-api/src/a.rs", "fn f(app: &AppState) { let _: IAMSys; }\n")
        with open(A.BASELINE, "w", encoding="utf8") as fh:
            json.dump({"s3lite-api": {"app_state_type": 1, "slice_field": 0, "slice_accessor": 0, "hub_concrete": 1}}, fh)
        argv = sys.argv
        try:
            sys.argv = ["appstate_ratchet.py", "check"]
            self.assertEqual(A.main(), 0)
            write(self.root, "crates/s3lite-api/src/a.rs", "fn f(app: &AppState) { let _: IAMSys; let _: IAMSys; }\n")
            self.assertEqual(A.main(), 1)
            write(self.root, "crates/s3lite-api/src/a.rs", "fn f() {}\n")
            self.assertEqual(A.main(), 0)
        finally:
            sys.argv = argv

    def test_a_crate_that_is_not_in_the_baseline_starts_at_zero(self):
        write(self.root, "crates/s3lite-new/src/a.rs", "fn f(app: &AppState) {}\n")
        with open(A.BASELINE, "w", encoding="utf8") as fh:
            json.dump({}, fh)
        argv = sys.argv
        try:
            sys.argv = ["appstate_ratchet.py", "check"]
            self.assertEqual(A.main(), 1)
        finally:
            sys.argv = argv


if __name__ == "__main__":
    unittest.main()
