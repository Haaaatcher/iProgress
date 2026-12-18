import threading
import unittest

from iprogress import ProgressClient


class Recorder:
    def __init__(self, fail_attempts=0):
        self.events = []
        self.attempts = 0
        self.fail_attempts = fail_attempts

    def __call__(self, event, token):
        self.attempts += 1
        if self.attempts <= self.fail_attempts:
            raise ConnectionError("refused")
        self.events.append(event)
        return 202


class BlockingRecorder(Recorder):
    """Holds the sender until the test has filled the bounded queue."""

    def __init__(self):
        super().__init__()
        self.entered = threading.Event()
        self.release = threading.Event()

    def __call__(self, event, token):
        if event["type"] == "run.started":
            self.entered.set()
            self.release.wait(2.0)
        return super().__call__(event, token)


class ClientTests(unittest.TestCase):
    def test_ordering_and_terminal_progress(self):
        sender = Recorder()
        client = ProgressClient(token="t", sender=sender)
        run = client.start("Index files", total=10, unit="files")
        run.progress(5, 10, "files", "Halfway")
        run.log("Checking links")
        run.complete("All done")

        self.assertEqual(
            [event["type"] for event in sender.events],
            ["run.started", "progress.updated", "log", "run.completed"],
        )
        self.assertEqual(sender.events[0]["run_id"], run.id)
        self.assertEqual(sender.events[0]["message"], "Index files")
        self.assertEqual(sender.events[1]["progress"]["current"], 5)
        self.assertEqual(sender.events[3]["progress"]["current"], 10)
        self.assertEqual(client.queued, 0)

    def test_retries_then_delivers(self):
        sender = Recorder(fail_attempts=2)
        client = ProgressClient(token="t", sender=sender)
        client.start("Retry me").log("hello")
        self.assertTrue(client.flush(3.0))
        self.assertGreaterEqual(sender.attempts, 3)
        self.assertEqual(sender.events[-1]["type"], "log")

    def test_bounded_queue_keeps_terminal_event(self):
        sender = BlockingRecorder()
        client = ProgressClient(token="t", sender=sender)
        run = client.start("Flood")
        self.assertTrue(sender.entered.wait(1.0), "sender thread did not start")

        # The sender is blocked on run.started, so the queue must fill and
        # start dropping intermediate progress events.
        for step in range(400):
            run.progress(step, 400, "items", f"step {step}")
        sender.release.set()
        run.complete("done")

        self.assertEqual(sender.events[0]["type"], "run.started")
        self.assertEqual(sender.events[-1]["type"], "run.completed")
        self.assertGreater(client.dropped, 0)
        self.assertLessEqual(client.queued, 1)

    def test_invalid_options(self):
        client = ProgressClient(token="t", sender=Recorder())
        with self.assertRaises(ValueError):
            client.start("x", total=0)
        with self.assertRaises(ValueError):
            client.start("x", total=3, current=4)
        with self.assertRaises(ValueError):
            client.start("   ")

    def test_run_id_rejects_del_and_c1_controls(self):
        client = ProgressClient(token="t", sender=Recorder())
        for bad in ("run\x7f", "run\u0085"):
            with self.assertRaises(ValueError):
                client.start("x", run_id=bad)

    def test_empty_metadata_is_sent_like_typescript(self):
        sender = Recorder()
        client = ProgressClient(token="t", sender=sender)
        run = client.start("Empty metadata", metadata={})
        run.complete()
        self.assertEqual(sender.events[0]["data"], {"metadata": {}})

    def test_close_ignores_later_events_and_empty_flush_starts_no_worker(self):
        sender = Recorder()
        client = ProgressClient(token="t", sender=sender)
        self.assertTrue(client.flush())
        self.assertIsNone(client._worker)
        run = client.start("Closing")
        client.close()
        delivered = len(sender.events)
        run.log("after close")
        self.assertTrue(client.flush())
        self.assertEqual(len(sender.events), delivered)
        self.assertEqual(client.queued, 0)

    def test_context_manager_marks_failure(self):
        sender = Recorder()
        client = ProgressClient(token="t", sender=sender)
        with self.assertRaises(RuntimeError):
            with client.start("Boom") as run:
                run.log("before")
                raise RuntimeError("boom")
        self.assertEqual(sender.events[-1]["type"], "run.failed")
        self.assertEqual(sender.events[-1]["message"], "boom")


if __name__ == "__main__":
    unittest.main()
