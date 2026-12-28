"""Tests for mac_publish.py: the publish decision and the ES256 token. python -m unittest (from here)."""

import base64
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import mac_publish as mp


def b(version, status, run=1):
    return mp.Build(version=version, submission=f"sub-{version}", status=status, run_id=run, marker_id=run)


class PlanTest(unittest.TestCase):
    def names(self, builds):
        return sorted(x.version for x in builds)

    def test_waits_while_apple_works(self):
        p = mp.plan([b("0.1.50", "In Progress")], "0.1.49")
        self.assertIsNone(p.publish)
        self.assertEqual(self.names(p.wait), ["0.1.50"])
        self.assertEqual(p.drop, [])

    def test_publishes_the_newest_accepted(self):
        p = mp.plan([b("0.1.50", "Accepted", 1), b("0.1.52", "Accepted", 2), b("0.1.51", "Accepted", 3)], "0.1.49")
        self.assertEqual(p.publish.version, "0.1.52")
        self.assertEqual(self.names([x for x, _ in p.drop]), ["0.1.50", "0.1.51"])

    def test_a_late_old_build_never_replaces_a_newer_one(self):
        # 0.1.55 is live; Apple finally accepts 0.1.53.
        p = mp.plan([b("0.1.53", "Accepted")], "0.1.55")
        self.assertIsNone(p.publish)
        self.assertEqual([x.version for x, _ in p.drop], ["0.1.53"])

    def test_the_same_version_is_not_published_again(self):
        p = mp.plan([b("0.1.55", "Accepted")], "0.1.55")
        self.assertIsNone(p.publish)
        self.assertEqual([x.version for x, _ in p.drop], ["0.1.55"])

    def test_newer_builds_still_at_apple_keep_waiting(self):
        p = mp.plan([b("0.1.50", "Accepted"), b("0.1.51", "In Progress"), b("0.1.49", "In Progress")], "0.1.48")
        self.assertEqual(p.publish.version, "0.1.50")
        self.assertEqual(self.names(p.wait), ["0.1.51"])
        self.assertEqual([x.version for x, _ in p.drop], ["0.1.49"])   # superseded by 0.1.50

    def test_rejected_builds_are_reported_and_dropped(self):
        p = mp.plan([b("0.1.50", "Invalid"), b("0.1.51", "Rejected")], "0.1.49")
        self.assertIsNone(p.publish)
        self.assertEqual(self.names(p.rejected), ["0.1.50", "0.1.51"])
        self.assertEqual(self.names([x for x, _ in p.drop]), ["0.1.50", "0.1.51"])

    def test_unknown_status_waits(self):
        p = mp.plan([b("0.1.50", None)], "0.1.49")
        self.assertEqual(self.names(p.wait), ["0.1.50"])

    def test_first_macos_release(self):
        p = mp.plan([b("0.1.50", "Accepted")], None)
        self.assertEqual(p.publish.version, "0.1.50")

    def test_versions_compare_as_numbers(self):
        p = mp.plan([b("0.1.100", "Accepted")], "0.1.99")
        self.assertEqual(p.publish.version, "0.1.100")


class WaitTest(unittest.TestCase):
    def test_stops_once_apple_answers_any_build(self):
        self.assertFalse(mp.something_to_do([b("0.1.135", "In Progress"), b("0.1.136", None)]))
        self.assertTrue(mp.something_to_do([b("0.1.135", "In Progress"), b("0.1.136", "Accepted")]))
        self.assertTrue(mp.something_to_do([b("0.1.135", "Rejected")]))
        self.assertTrue(mp.something_to_do([]))

    def test_age_from_artifact_time(self):
        now = mp.calendar.timegm((2026, 11, 9, 23, 45, 33, 0, 0, 0))
        self.assertAlmostEqual(mp.age_hours("2026-11-09T22:45:33Z", now), 1.0)
        self.assertIsNone(mp.age_hours(None, now))
        self.assertIsNone(mp.age_hours("soon", now))

    def test_runs_again_only_for_recent_builds(self):
        now = mp.calendar.timegm((2026, 11, 10, 22, 0, 0, 0, 0, 0))
        young, old, unknown = b("0.1.136", "In Progress"), b("0.1.135", "In Progress"), b("0.1.137", None)
        young.created, old.created = "2026-11-10T20:00:00Z", "2026-11-09T20:00:00Z"
        self.assertEqual(mp.keep_waiting([young, old, unknown], 24, now), [young])
        self.assertEqual(mp.keep_waiting([young], 0, now), [])


class TargetsTest(unittest.TestCase):
    """The Apple silicon and the Intel builds of a run, each published to its own feed."""

    def run_main(self, builds, published, fails=()):
        done, dropped, again = [], [], []

        def publish(x, work, dry):
            if x.target in fails:
                raise subprocess.CalledProcessError(1, "pp-release")
            done.append((x.target.feed, x.version))

        with (mock.patch.object(mp, "pending_builds", return_value=(builds, "token")),
              mock.patch.object(mp, "published_mac_version", side_effect=lambda t: published.get(t)),
              mock.patch.object(mp, "submission_log_url", return_value="url"),
              mock.patch.object(mp, "publish", side_effect=publish),
              mock.patch.object(mp, "delete_run_artifacts", side_effect=lambda x, dry: dropped.append(x)),
              mock.patch.object(mp, "dispatch_again", side_effect=lambda: again.append(1)),
              mock.patch("sys.argv", ["mac_publish.py", "--again-hours", "24"])):
            code = mp.main()
        return code, done, dropped, len(again)

    def x64(self, version, status):
        x = b(version, status)
        x.target = mp.X64
        x.created = mp.time.strftime("%Y-%m-%dT%H:%M:%SZ", mp.time.gmtime())
        return x

    def test_each_is_published_to_its_own_feed(self):
        code, done, dropped, _ = self.run_main([b("0.2.80", "Accepted"), self.x64("0.2.80", "Accepted")],
                                               {mp.ARM64: "0.2.79"})
        self.assertEqual((code, done), (0, [("latest-mac.yml", "0.2.80"), ("latest-mac-x64.yml", "0.2.80")]))
        self.assertEqual(len(dropped), 2)

    def test_apple_silicon_never_waits_for_intel(self):
        code, done, _, again = self.run_main([b("0.2.80", "Accepted"), self.x64("0.2.80", "In Progress")],
                                             {mp.ARM64: "0.2.79", mp.X64: "0.2.79"})
        self.assertEqual((code, done, again), (0, [("latest-mac.yml", "0.2.80")], 1))

    def test_a_newer_apple_silicon_build_does_not_drop_an_intel_one(self):
        _, done, dropped, _ = self.run_main([self.x64("0.2.79", "Accepted")], {mp.ARM64: "0.2.80", mp.X64: "0.2.78"})
        self.assertEqual(done, [("latest-mac-x64.yml", "0.2.79")])

    def test_one_failing_leaves_the_other_and_its_own_artifacts(self):
        for bad, feed in ((mp.ARM64, "latest-mac-x64.yml"), (mp.X64, "latest-mac.yml")):
            code, done, dropped, _ = self.run_main([b("0.2.80", "Accepted"), self.x64("0.2.80", "Accepted")], {}, (bad,))
            self.assertEqual((code, done), (1, [(feed, "0.2.80")]))
            self.assertNotIn(bad, [x.target for x in dropped])


class TokenTest(unittest.TestCase):
    def test_es256_token_verifies(self):
        with tempfile.TemporaryDirectory() as tmp:
            key, pub = Path(tmp) / "k.p8", Path(tmp) / "k.pub"
            subprocess.run(["openssl", "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256",
                            "-out", str(key)], check=True, capture_output=True)
            subprocess.run(["openssl", "pkey", "-in", str(key), "-pubout", "-out", str(pub)],
                           check=True, capture_output=True)
            env = {"APPLE_API_KEY_P8": key.read_text(), "APPLE_API_KEY_ID": "KEY123", "APPLE_API_ISSUER": "iss-uuid"}
            old = {k: os.environ.get(k) for k in env}
            os.environ.update(env)
            try:
                token = mp.notary_token()
            finally:
                for k, v in old.items():
                    if v is None:
                        os.environ.pop(k, None)
                    else:
                        os.environ[k] = v
            head, claims, sig = token.split(".")
            pad = lambda s: s + "=" * (-len(s) % 4)  # noqa: E731
            self.assertEqual(json.loads(base64.urlsafe_b64decode(pad(head)))["kid"], "KEY123")
            c = json.loads(base64.urlsafe_b64decode(pad(claims)))
            self.assertEqual((c["iss"], c["aud"]), ("iss-uuid", "appstoreconnect-v1"))
            raw = base64.urlsafe_b64decode(pad(sig))
            self.assertEqual(len(raw), 64)
            # r || s back to DER, then openssl verifies it against the public key.
            def der_int(x):
                x = x.lstrip(b"\0") or b"\0"
                if x[0] & 0x80:
                    x = b"\0" + x
                return b"\x02" + bytes([len(x)]) + x
            body = der_int(raw[:32]) + der_int(raw[32:])
            der = b"\x30" + bytes([len(body)]) + body
            (Path(tmp) / "sig").write_bytes(der)
            (Path(tmp) / "msg").write_bytes(f"{head}.{claims}".encode())
            out = subprocess.run(["openssl", "dgst", "-sha256", "-verify", str(pub), "-signature",
                                  str(Path(tmp) / "sig"), str(Path(tmp) / "msg")], capture_output=True, text=True)
            self.assertIn("Verified OK", out.stdout)


if __name__ == "__main__":
    unittest.main()
