"""`daw align`: two tracks of one source lined up, as two microphones on a drum."""

from pathlib import Path

import numpy as np
import pytest
import soundfile as sf
from scipy.signal import butter, lfilter

from helpers import SR, cli, daw, render, stem

LAG = 163  # frames, 3.40 ms at 48 kHz


def drums(seconds=8, seed=1):
    """A kick and a snare in turn each half second."""
    rng = np.random.default_rng(seed)
    t = np.arange(int(0.3 * SR)) / SR
    kick = 0.8 * np.sin(2 * np.pi * (50 * t + 1.8 * (1 - np.exp(-t / 0.03)))) * np.exp(-t / 0.15)
    snare = 0.5 * rng.uniform(-1, 1, len(t)) * np.exp(-t / 0.06) + 0.3 * np.sin(2 * np.pi * 190 * t) * np.exp(-t / 0.05)
    out = np.zeros(seconds * SR)
    for k, at in enumerate(range(0, len(out) - len(t), SR // 2)):
        out[at : at + len(t)] += kick if k % 2 == 0 else snare
    return out


def room_of(close):
    """The room's take: LAG frames later, of the other polarity, dulled by a
    6 kHz lowpass and under a noise of its own."""
    later = np.concatenate([np.zeros(LAG), close[:-LAG]])
    b, a = butter(2, 6000, fs=SR)
    return -lfilter(b, a, later) + 0.05 * np.random.default_rng(7).uniform(-1, 1, len(close))


def project(tmp_path: Path, takes: dict) -> Path:
    path = tmp_path / "song" / "song.yaml"
    daw("init", path.parent, "--tempo", 120)
    daw("set", path, "session.sample_rate", SR)
    for name, x in takes.items():
        sf.write(tmp_path / f"{name}.wav", 0.5 * np.column_stack([x, x]), SR, subtype="FLOAT")
        code, out = cli("samples", "--db", tmp_path / "index.sqlite", "import", tmp_path / f"{name}.wav", "--project", path, "--id", name)
        assert code == 0, out
        daw("track", "add", path, name, "--type", "audio")
        daw("audio", "add", path, name, name, "--at", 0)
    return path


def mono(directory, name):
    return stem(directory, name).mean(axis=1)


def correlation(x, y):
    return float(np.dot(x, y) / np.sqrt(np.dot(x, x) * np.dot(y, y)))


@pytest.fixture
def kit(tmp_path):
    close = drums()
    return project(tmp_path, {"close": close, "room": room_of(close)})


def test_align_holds_the_earlier_back_and_flips_the_other(kit, tmp_path):
    render(kit, tmp_path / "before")
    x, y = mono(tmp_path / "before", "close"), mono(tmp_path / "before", "room")
    assert correlation(x, y) < 0.0

    # A dry run reads it and changes nothing.
    sha = daw("status", kit)["project_sha256"]
    dry = daw("align", kit, "close", "room", "--dry-run")
    assert dry["dry_run"] and dry["changed"] and dry["clear"]
    assert daw("status", kit)["project_sha256"] == sha

    out = daw("align", kit, "close", "room")
    m = out["measured"]
    # The lag and the lowpass's 1.7 frames.
    assert m["offset_ms"] == pytest.approx((LAG + 1.7) / SR * 1000, abs=0.03)
    assert m["polarity"] == "inverted" and m["correlation"] < -0.9 and m["clarity"] > 4
    assert out["changed"]
    assert out["align"] == {"close": {"delay_ms": 3.438, "invert": "none"}, "room": {"delay_ms": 0.0, "invert": "both"}}
    close, room = daw("get", kit, "tracks.close.effects"), daw("get", kit, "tracks.room.effects")
    assert [(e["type"], e["id"], e.get("delay_ms"), e.get("invert")) for e in close] == [("utility", "align", 3.438, None)]
    assert [(e["type"], e["id"], e.get("delay_ms"), e.get("invert")) for e in room] == [("utility", "align", None, "both")]

    # Now they sum: alike at no lag, and louder together than either.
    render(kit, tmp_path / "after")
    x, y = mono(tmp_path / "after", "close"), mono(tmp_path / "after", "room")
    assert correlation(x, y) > 0.9
    # The close take is the same, 165 frames later.
    assert np.array_equal(x[165:], mono(tmp_path / "before", "close")[:-165])

    # Lined up, a second run changes nothing.
    again = daw("align", kit, "close", "room")
    assert not again["changed"] and again["measured"]["polarity"] == "same"
    assert abs(again["measured"]["offset_frames"]) < 1


def test_the_one_that_leads_is_the_one_held_back(kit):
    # Lined up to the room, the close take leads it: the close one is held
    # back, and flipped, being b.
    out = daw("align", kit, "room", "close")
    assert out["measured"]["offset_ms"] < -3.3
    assert out["align"] == {"room": {"delay_ms": 0.0, "invert": "none"}, "close": {"delay_ms": 3.438, "invert": "both"}}
    assert [e.get("invert") for e in daw("get", kit, "tracks.close.effects")] == ["both"]
    assert daw("get", kit, "tracks.room.effects") == []


def test_an_align_utility_there_is_counted_and_changed(kit):
    # Held back too far by hand: the utility there is part of what is
    # measured, and set to what lines them up.
    daw("effect", "add", kit, "tracks.close", "--type", "utility", "--id", "align")
    daw("set", kit, "tracks.close.effects.align.delay_ms", 9)
    out = daw("align", kit, "close", "room")
    assert out["measured"]["offset_ms"] == pytest.approx(3.43 - 9, abs=0.05)
    assert out["align"]["close"]["delay_ms"] == 3.438
    assert daw("get", kit, "tracks.close.effects.align.delay_ms") == 3.438


def test_a_bypassed_align_utility_is_heard_as_nothing_and_switched_on(kit):
    daw("align", kit, "close", "room")
    daw("set", kit, "tracks.close.effects.align.bypass", "true")
    daw("set", kit, "tracks.room.effects.align.bypass", "true")
    out = daw("align", kit, "close", "room")
    assert out["measured"]["offset_ms"] == pytest.approx(3.43, abs=0.05)
    assert out["measured"]["polarity"] == "inverted" and out["changed"]
    assert out["align"] == {"close": {"delay_ms": 3.438, "invert": "none"}, "room": {"delay_ms": 0.0, "invert": "both"}}
    close, room = daw("get", kit, "tracks.close.effects.align"), daw("get", kit, "tracks.room.effects.align")
    assert close.get("bypass") in (None, False) and close["delay_ms"] == 3.438
    assert room.get("bypass") in (None, False) and room["invert"] == "both"
    assert not daw("align", kit, "close", "room")["changed"]


def test_a_lag_past_the_window_is_refused(kit):
    # Out of reach: the peak at the window's edge, or none clear in it.
    with pytest.raises(ValueError, match="edge of the 2 ms|no clear lag within 2 ms"):
        daw("align", kit, "close", "room", "--max-ms", 2)
    assert daw("get", kit, "tracks.close.effects") == []


def test_unrelated_tracks_are_refused_and_left_alone(tmp_path):
    path = project(tmp_path, {"one": drums(seed=1), "two": drums(seed=2)[::-1].copy()})
    sha = daw("status", path)["project_sha256"]
    with pytest.raises(ValueError, match="no clear lag"):
        daw("align", path, "one", "two")
    assert daw("status", path)["project_sha256"] == sha
    dry = daw("align", path, "one", "two", "--dry-run")
    assert dry["clear"] is False and dry["measured"]["clarity"] < 2
    with pytest.raises(ValueError, match="both tracks"):
        daw("align", path, "one", "one")
    daw("set", path, "tracks.two.mute", "true")
    with pytest.raises(ValueError, match="two is silent"):
        daw("align", path, "one", "two")
