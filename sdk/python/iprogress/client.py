"""iProgress Python SDK (Python 3.11+).

Events are buffered in a bounded queue and delivered by a daemon thread with at
most three retries. An unavailable service never raises into the business
program: events are dropped with a warning after the SDK gives up.
"""

from __future__ import annotations

from collections import deque
import json
import logging
import os
from pathlib import Path
import threading
import time
from datetime import datetime, timezone
import urllib.error
import urllib.request
import uuid
from typing import Any, Callable, Iterator

EVENT_VERSION = 1
DEFAULT_PORT = 43127
MAX_QUEUE = 256
MAX_RETRIES = 3
MAX_MESSAGE_CHARS = 4096
RETRY_DELAYS = (0.1, 0.3, 0.7)
TERMINAL_TYPES = {"run.completed", "run.failed"}
EVENT_TYPES = {
    "run.started",
    "progress.updated",
    "log",
    "run.completed",
    "run.failed",
}

log = logging.getLogger("iprogress")
log.addHandler(logging.NullHandler())


def _utc_now() -> str:
    return (
        datetime.now(timezone.utc)
        .isoformat(timespec="milliseconds")
        .replace("+00:00", "Z")
    )


def _has_control_chars(text: str) -> bool:
    return any(ord(ch) < 32 or 0x7F <= ord(ch) <= 0x9F for ch in text)


def _clamp_message(message: str) -> str:
    if len(message) <= MAX_MESSAGE_CHARS:
        return message
    return message[:MAX_MESSAGE_CHARS]


def _default_data_dir() -> Path:
    explicit = os.environ.get("IPROGRESS_DATA_DIR")
    if explicit:
        return Path(explicit)
    if os.name == "nt":
        base = os.environ.get("LOCALAPPDATA") or str(Path.home())
        return Path(base) / "iProgress"
    xdg = os.environ.get("XDG_DATA_HOME")
    if xdg:
        return Path(xdg) / "iprogress"
    return Path.home() / ".local" / "share" / "iprogress"


def _base_url(explicit: str | None = None) -> str:
    candidate = explicit or os.environ.get("IPROGRESS_URL")
    if candidate and candidate.strip():
        return candidate.strip().rstrip("/")
    raw_port = os.environ.get("IPROGRESS_PORT", str(DEFAULT_PORT))
    try:
        port = int(raw_port)
    except ValueError:
        port = DEFAULT_PORT
    return f"http://127.0.0.1:{port if port > 0 else DEFAULT_PORT}"


def validate_event(value: Any) -> list[str]:
    """Returns a list of contract problems; an empty list means valid."""
    if not isinstance(value, dict):
        return ["event must be an object"]
    problems: list[str] = []
    if value.get("version") != EVENT_VERSION:
        problems.append(f"version must be {EVENT_VERSION}")
    for field in ("event_id", "run_id"):
        text = value.get(field)
        if not isinstance(text, str) or not text or len(text) > 200:
            problems.append(f"{field} must be a non-empty string of at most 200 characters")
        elif _has_control_chars(text):
            problems.append(f"{field} must not contain control characters")
    event_type = value.get("type")
    if not isinstance(event_type, str) or event_type not in EVENT_TYPES:
        problems.append("type is not a known event type")
    timestamp = value.get("timestamp")
    if not isinstance(timestamp, str):
        problems.append("timestamp must be an RFC 3339 string")
    else:
        try:
            datetime.fromisoformat(timestamp.replace("Z", "+00:00"))
        except ValueError:
            problems.append("timestamp must be an RFC 3339 string")
    message = value.get("message")
    if not isinstance(message, str):
        problems.append("message must be a string")
    elif len(message) > MAX_MESSAGE_CHARS:
        problems.append(f"message must be at most {MAX_MESSAGE_CHARS} characters")
    progress = value.get("progress")
    if progress is not None:
        if not isinstance(progress, dict):
            problems.append("progress must be an object")
        else:
            current = progress.get("current", 0)
            total = progress.get("total")
            if not isinstance(current, int) or isinstance(current, bool) or current < 0:
                problems.append("progress.current must be a non-negative integer")
            if total is not None:
                if not isinstance(total, int) or isinstance(total, bool) or total <= 0:
                    problems.append("progress.total must be a positive integer")
                elif (
                    isinstance(current, int)
                    and not isinstance(current, bool)
                    and current > total
                ):
                    problems.append("progress.current must not exceed progress.total")
            if "unit" in progress and not isinstance(progress["unit"], str):
                problems.append("progress.unit must be a string")
    if "data" in value and not isinstance(value["data"], dict):
        problems.append("data must be an object")
    return problems


def _validate_progress(current: int, total: int | None) -> None:
    if not isinstance(current, int) or isinstance(current, bool) or current < 0:
        raise ValueError("progress current must be a non-negative integer")
    if total is not None:
        if not isinstance(total, int) or isinstance(total, bool) or total <= 0:
            raise ValueError("progress total must be a positive integer")
        if current > total:
            raise ValueError("progress current must not exceed total")


Sender = Callable[[dict[str, Any], str], int]


class ProgressClient:
    """Queue and background delivery for one or more runs."""

    def __init__(
        self,
        *,
        base_url: str | None = None,
        token: str | None = None,
        data_dir: str | os.PathLike[str] | None = None,
        enabled: bool = True,
        warn: Callable[[str], None] | None = None,
        sender: Sender | None = None,
        request_timeout: float = 2.0,
    ) -> None:
        self.base_url = _base_url(base_url)
        self.data_dir = Path(data_dir) if data_dir else _default_data_dir()
        self._explicit_token = token or os.environ.get("IPROGRESS_TOKEN")
        self.enabled = enabled
        self._warn_callback = warn or log.warning
        self._sender = sender
        self.request_timeout = request_timeout
        self._queue: deque[dict[str, Any]] = deque()
        self._condition = threading.Condition()
        self._worker: threading.Thread | None = None
        self._busy = False
        self._dropped = 0
        self._token_cache: tuple[str, float] | None = None
        self._last_warn: dict[str, float] = {}
        self._closed = False

    @property
    def queued(self) -> int:
        with self._condition:
            return len(self._queue)

    @property
    def dropped(self) -> int:
        """Number of events discarded because the queue was full."""
        return self._dropped

    def start(
        self,
        title: str,
        *,
        run_id: str | None = None,
        total: int | None = None,
        unit: str | None = None,
        current: int = 0,
        metadata: dict[str, Any] | None = None,
    ) -> "ProgressRun":
        run_id = run_id or str(uuid.uuid4())
        if not run_id or len(run_id) > 200 or _has_control_chars(run_id):
            raise ValueError("run_id must be a non-empty string of at most 200 characters")
        title = title.strip()
        if not title:
            raise ValueError("title must not be empty")
        title = _clamp_message(title)
        if total is not None:
            _validate_progress(current, total)
        progress = None
        if total is not None:
            progress = {"current": current, "total": total}
            if unit:
                progress["unit"] = unit
        event: dict[str, Any] = {
            "version": EVENT_VERSION,
            "event_id": str(uuid.uuid4()),
            "run_id": run_id,
            "type": "run.started",
            "timestamp": _utc_now(),
            "message": title,
        }
        if progress:
            event["progress"] = progress
        if metadata is not None:
            event["data"] = {"metadata": metadata}
        run = ProgressRun(self, run_id, title, total, unit, current)
        self._enqueue(event)
        return run

    def flush(self, timeout: float = 5.0) -> bool:
        """Waits until the queue drains, or until the timeout expires."""
        deadline = time.monotonic() + max(0.0, timeout)
        with self._condition:
            if self._queue:
                self._ensure_worker()
            while self._queue or self._busy:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    return False
                self._condition.wait(remaining)
            return True

    def close(self, timeout: float = 2.0) -> None:
        self.flush(timeout)
        with self._condition:
            self._closed = True
            self._condition.notify_all()
        worker = self._worker
        if worker and worker.is_alive():
            worker.join(timeout=1.0)

    def _enqueue(self, event: dict[str, Any]) -> None:
        if not self.enabled:
            return
        with self._condition:
            if self._closed:
                return
            if len(self._queue) >= MAX_QUEUE:
                # Never evict run.started or a terminal event: the service
                # rejects runs without their start marker and the final state
                # would be lost. Drop the oldest intermediate event instead; if
                # none exists, drop the new event.
                removed = self._drop_intermediate_locked()
                self._dropped += 1
                if removed is None:
                    self._warn_locked(
                        "queue-full",
                        f"queue full ({MAX_QUEUE}); dropped new {event.get('type')} "
                        f"for {event.get('run_id')}",
                    )
                    return
                self._warn_locked(
                    "queue-full",
                    f"queue full ({MAX_QUEUE}); dropped {removed}",
                )
            self._queue.append(event)
            self._ensure_worker_locked()
            self._condition.notify_all()

    def _drop_intermediate_locked(self) -> str | None:
        removed: str | None = None
        kept: deque[dict[str, Any]] = deque()
        for candidate in self._queue:
            if removed is None and candidate.get("type") in ("progress.updated", "log"):
                removed = str(candidate.get("type"))
            else:
                kept.append(candidate)
        if removed is not None:
            self._queue = kept
        return removed

    def _ensure_worker(self) -> None:
        if self._worker is None or not self._worker.is_alive():
            self._ensure_worker_locked()

    def _ensure_worker_locked(self) -> None:
        if self._closed:
            return
        if self._worker is None or not self._worker.is_alive():
            self._worker = threading.Thread(
                target=self._run_worker,
                name="iprogress-sender",
                daemon=True,
            )
            self._worker.start()

    def _run_worker(self) -> None:
        while True:
            with self._condition:
                while not self._queue and not self._closed:
                    self._condition.wait()
                if not self._queue:
                    return
                event = self._queue.popleft()
                self._busy = True
            self._deliver(event)
            with self._condition:
                self._busy = False
                self._condition.notify_all()

    def _deliver(self, event: dict[str, Any]) -> None:
        for attempt in range(MAX_RETRIES + 1):
            try:
                status = self._send(event)
            except Exception as error:  # network failures are expected
                status = 0
                self._warn(
                    f"network:{event.get('run_id')}",
                    f"cannot reach iprogressd at {self.base_url}: {error}",
                )
            if status in (0, 401, 429) or status >= 500:
                if attempt < MAX_RETRIES:
                    time.sleep(RETRY_DELAYS[min(attempt, len(RETRY_DELAYS) - 1)])
                    continue
                self._warn(
                    f"exhausted:{event.get('run_id')}",
                    f"dropped {event.get('type')} for run {event.get('run_id')} "
                    f"after {MAX_RETRIES} retries",
                )
                return
            if status == 409:
                return
            if status >= 300:
                self._warn(
                    f"http:{status}:{event.get('run_id')}",
                    f"event {event.get('event_id')} rejected with HTTP {status}",
                )
            return

    def _send(self, event: dict[str, Any]) -> int:
        token = self._token()
        if not token:
            self._warn("no-token", "bearer token not found; start iprogressd once")
            raise ConnectionError("bearer token not found")
        if self._sender is not None:
            return self._sender(event, token)
        body = json.dumps(event, separators=(",", ":")).encode("utf-8")
        request = urllib.request.Request(
            f"{self.base_url}/v1/events",
            data=body,
            method="POST",
            headers={
                "Content-Type": "application/json",
                "Authorization": f"Bearer {token}",
            },
        )
        try:
            with urllib.request.urlopen(request, timeout=self.request_timeout) as response:
                response.read()
                return int(response.status)
        except urllib.error.HTTPError as error:
            error.read()
            if error.code == 401:
                self._token_cache = None
            return int(error.code)

    def _token(self) -> str | None:
        if self._explicit_token:
            return self._explicit_token
        if self._token_cache and time.monotonic() - self._token_cache[1] < 2.0:
            return self._token_cache[0] or None
        try:
            value = (self.data_dir / "token").read_text(encoding="utf-8").strip()
            self._token_cache = (value, time.monotonic())
            return value or None
        except OSError:
            self._token_cache = ("", time.monotonic())
            return None

    def _warn(self, key: str, message: str) -> None:
        now = time.monotonic()
        if now - self._last_warn.get(key, 0.0) < 30.0:
            return
        self._last_warn[key] = now
        self._warn_callback(message)

    def _warn_locked(self, key: str, message: str) -> None:
        self._warn(key, message)


class ProgressRun:
    """A single run. Use ``ProgressRun.start(...)`` or a client's ``start``."""

    def __init__(
        self,
        client: ProgressClient,
        run_id: str,
        title: str,
        total: int | None,
        unit: str | None,
        current: int,
    ) -> None:
        self.client = client
        self.id = run_id
        self.run_id = run_id
        self.title = title
        self._total = total
        self._unit = unit
        self._current = current
        self._finished = False

    @classmethod
    def start(
        cls,
        title: str,
        *,
        run_id: str | None = None,
        total: int | None = None,
        unit: str | None = None,
        current: int = 0,
        metadata: dict[str, Any] | None = None,
        client: ProgressClient | None = None,
    ) -> "ProgressRun":
        return (client or default_client()).start(
            title,
            run_id=run_id,
            total=total,
            unit=unit,
            current=current,
            metadata=metadata,
        )

    def progress(
        self,
        current: int,
        total: int | None = None,
        unit: str | None = None,
        message: str | None = None,
    ) -> None:
        if self._finished:
            return
        _validate_progress(current, total)
        self._current = current
        self._total = total
        self._unit = unit
        if message is None:
            if total is None:
                message = f"{current} {unit} processed" if unit else f"{current} steps processed"
            else:
                suffix = f" {unit}" if unit else ""
                message = f"{current} / {total}{suffix}"
        event: dict[str, Any] = {
            "version": EVENT_VERSION,
            "event_id": str(uuid.uuid4()),
            "run_id": self.id,
            "type": "progress.updated",
            "timestamp": _utc_now(),
            "message": _clamp_message(message),
        }
        if total is not None:
            event["progress"] = {
                "current": current,
                "total": total,
                **({"unit": unit} if unit else {}),
            }
        self.client._enqueue(event)

    def log(self, message: str, data: dict[str, Any] | None = None) -> None:
        if self._finished:
            return
        event: dict[str, Any] = {
            "version": EVENT_VERSION,
            "event_id": str(uuid.uuid4()),
            "run_id": self.id,
            "type": "log",
            "timestamp": _utc_now(),
            "message": _clamp_message(message),
        }
        if data:
            event["data"] = data
        self.client._enqueue(event)

    def complete(
        self,
        message: str = "Completed",
        data: dict[str, Any] | None = None,
        timeout: float = 2.0,
    ) -> None:
        if self._finished:
            return
        self._finished = True
        event: dict[str, Any] = {
            "version": EVENT_VERSION,
            "event_id": str(uuid.uuid4()),
            "run_id": self.id,
            "type": "run.completed",
            "timestamp": _utc_now(),
            "message": _clamp_message(message),
        }
        if self._total is not None:
            event["progress"] = {
                "current": self._total,
                "total": self._total,
                **({"unit": self._unit} if self._unit else {}),
            }
        if data:
            event["data"] = data
        self.client._enqueue(event)
        self.client.flush(timeout)

    def fail(
        self,
        message: str = "Failed",
        data: dict[str, Any] | None = None,
        timeout: float = 2.0,
    ) -> None:
        if self._finished:
            return
        self._finished = True
        event: dict[str, Any] = {
            "version": EVENT_VERSION,
            "event_id": str(uuid.uuid4()),
            "run_id": self.id,
            "type": "run.failed",
            "timestamp": _utc_now(),
            "message": _clamp_message(message),
        }
        if data:
            event["data"] = data
        self.client._enqueue(event)
        self.client.flush(timeout)

    def flush(self, timeout: float = 5.0) -> bool:
        return self.client.flush(timeout)

    def __enter__(self) -> "ProgressRun":
        return self

    def __exit__(self, exc_type: Any, exc: BaseException | None, tb: Any) -> bool:
        if exc is None:
            self.complete()
        else:
            self.fail(str(exc) or exc_type.__name__)
        return False


_default_client: ProgressClient | None = None


def default_client() -> ProgressClient:
    global _default_client
    if _default_client is None:
        _default_client = ProgressClient()
    return _default_client


def create_client(**kwargs: Any) -> ProgressClient:
    return ProgressClient(**kwargs)


def with_run(
    title: str,
    *,
    total: int | None = None,
    unit: str | None = None,
    run_id: str | None = None,
    client: ProgressClient | None = None,
) -> ProgressRun:
    """Context manager that completes on success and fails on exception.

    ```python
    with with_run("Index files", total=10, unit="files") as run:
        run.progress(1, 10, "files")
    ```
    """
    return ProgressRun.start(
        title,
        total=total,
        unit=unit,
        run_id=run_id,
        client=client,
    )


__all__ = [
    "EVENT_VERSION",
    "MAX_MESSAGE_CHARS",
    "MAX_QUEUE",
    "ProgressClient",
    "ProgressRun",
    "create_client",
    "default_client",
    "validate_event",
    "with_run",
]
