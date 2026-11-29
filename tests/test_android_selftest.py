"""`freeflix --test android`: the on-device self-test must be safe and complete.

It is what a phone user sends back when playback misbehaves, so it has to run
everywhere (desktop included, where the Android checks simply skip), never
raise, and finish with a summary.
"""

import io
from contextlib import redirect_stdout

from freeflix_cli import android_selftest as at


def _offline(monkeypatch):
    """The report must not touch the network in tests: patch the probes."""
    monkeypatch.setattr(at, "_need", lambda pa: True)
    monkeypatch.setattr(at, "_find_multi_variant", lambda *a, **k: None)
    monkeypatch.setattr(at, "_check_match", lambda: [
        {"section": "android", "label": "match catalogue",
         "status": at.PASS, "detail": "stubbed", "action": ""},
        {"section": "android", "label": "match streams",
         "status": at.PASS, "detail": "stubbed", "action": ""}])
    monkeypatch.setattr(at, "_check_open_intent",
                        lambda pa, timeout=0.0: [
                            {"section": "android", "label": "open player",
                             "status": at.SKIP, "detail": "stubbed",
                             "action": ""}])


def _run(monkeypatch, android):
    _offline(monkeypatch)
    buf = io.StringIO()
    with redirect_stdout(buf):
        code = at.run_android_test()
    return code, buf.getvalue()


def test_runs_and_reports_on_a_non_android_box(monkeypatch):
    code, out = _run(monkeypatch, False)
    assert "ANDROID SELF-TEST" in out
    assert "PASS" in out or "SKIP" in out or "WARN" in out
    assert code in (0, 1)


def test_quality_handoff_is_verified_locally(monkeypatch):
    """No phone needed: the master/variant contract is served over loopback."""
    entries = at._check_hls_quality()
    status = {e["label"]: e["status"] for e in entries}
    assert status.get("quality list") == at.PASS
    assert status.get("chosen variant") == at.PASS


def test_a_broken_check_does_not_stop_the_report(monkeypatch):
    _offline(monkeypatch)
    def boom(*_a, **_k):
        raise RuntimeError("boom")

    monkeypatch.setattr(at, "_check_proxy", boom)
    monkeypatch.setattr(at, "_need", lambda pa: True)
    buf = io.StringIO()
    with redirect_stdout(buf):
        code = at.run_android_test()
    out = buf.getvalue()
    assert "ERROR" in out and "ANDROID SELF-TEST" in out
    assert code == 1


def test_cli_flag_is_wired():
    from freeflix_cli import cli

    src = open(cli.__file__, encoding="utf-8").read()
    assert "--test" in src and "run_android_test" in src


def test_report_covers_the_extended_checks(monkeypatch):
    """Everything I want to know from a phone must appear in one run."""
    _offline(monkeypatch)
    buf = io.StringIO()
    with redirect_stdout(buf):
        at.run_android_test()
    out = buf.getvalue()
    for needle in ("terminal size", "stdout encoding", "ffmpeg", "free space",
                   "dns ", "configured player", "quality list",
                   "match streams", "playback routing", "intent dry-run"):
        assert needle in out, f"missing {needle!r} in the Android report"


def test_open_flag_is_skipped_by_default(monkeypatch):
    entries = at._check_open_intent(pa=None, timeout=0.0)
    assert entries[0]["status"] == at.SKIP
