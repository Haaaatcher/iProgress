import json
from pathlib import Path
import unittest

from iprogress import validate_event

ROOT = Path(__file__).resolve().parents[3]
FIXTURES = ROOT / "contracts" / "v1" / "fixtures"
NAMES = [
    "run-started.json",
    "progress-updated.json",
    "log.json",
    "run-completed.json",
    "run-failed.json",
]


class ContractTests(unittest.TestCase):
    def test_fixtures_validate(self):
        for name in NAMES:
            with self.subTest(name=name):
                event = json.loads((FIXTURES / name).read_text(encoding="utf-8"))
                self.assertEqual(event["version"], 1)
                self.assertEqual(validate_event(event), [])

    def test_rejects_malformed_fields(self):
        base = {
            "version": 1,
            "event_id": "e1",
            "run_id": "r1",
            "type": "log",
            "timestamp": "2026-12-11T10:00:00Z",
            "message": "x",
        }
        self.assertTrue(
            any("type" in problem for problem in validate_event({**base, "type": ["log"]}))
        )
        self.assertTrue(
            any("message" in problem for problem in validate_event({**base, "message": "x" * 4097}))
        )
        self.assertTrue(
            any("run_id" in problem for problem in validate_event({**base, "run_id": "r\u0085"}))
        )
        self.assertTrue(
            any(
                "progress" in problem
                for problem in validate_event({**base, "progress": "bad"})
            )
        )
        self.assertTrue(
            validate_event(
                {**base, "progress": {"current": 2, "total": 1}}
            )
        )

    def test_rejects_missing_run_id(self):
        event = {
            "version": 1,
            "event_id": "e1",
            "type": "log",
            "timestamp": "2026-12-11T10:00:00Z",
            "message": "x",
        }
        problems = validate_event(event)
        self.assertTrue(any("run_id" in problem for problem in problems))


if __name__ == "__main__":
    unittest.main()
