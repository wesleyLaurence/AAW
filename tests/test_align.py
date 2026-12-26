"""`daw align`: two tracks of one source lined up, as two microphones on a drum."""

from pathlib import Path

import numpy as np
import pytest
import soundfile as sf
from scipy.signal import butter, hilbert, lfilter, sosfiltfilt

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


def test_half_a_frame_apart_a_second_run_changes_nothing(tmp_path):
    # 163.5 frames later, a fraction of a frame by the phase of each bin:
    # the whole frame nearest is as near as align comes, and stays.
    close = drums()
    spectrum = np.fft.rfft(close)
    shift = np.exp(-2j * np.pi * np.fft.rfftfreq(len(close)) * 163.5)
    path = project(tmp_path, {"close": close, "room": np.fft.irfft(spectrum * shift, len(close))})
    first = daw("align", path, "close", "room")
    assert first["measured"]["offset_frames"] == pytest.approx(163.5, abs=0.15)
    for _ in range(2):
        again = daw("align", path, "close", "room")
        assert not again["changed"] and abs(again["measured"]["offset_frames"]) < 0.75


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
    # measured; close, a, keeps it, and the room waits the rest.
    daw("effect", "add", kit, "tracks.close", "--type", "utility", "--id", "align")
    daw("set", kit, "tracks.close.effects.align.delay_ms", 9)
    out = daw("align", kit, "close", "room")
    assert out["measured"]["offset_ms"] == pytest.approx(3.43 - 9, abs=0.05)
    assert out["align"]["close"]["delay_ms"] == 9
    assert out["align"]["room"]["delay_ms"] == pytest.approx(9 - 3.43, abs=0.03)
    assert daw("get", kit, "tracks.room.effects.align.delay_ms") == out["align"]["room"]["delay_ms"]
    assert not daw("align", kit, "close", "room")["changed"]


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


def test_a_third_track_leaves_the_first_pair_lined_up(tmp_path):
    close = drums()
    top = np.concatenate([close[48:], np.zeros(48)])  # 1 ms ahead of close
    path = project(tmp_path, {"close": close, "room": room_of(close), "top": top})
    daw("align", path, "close", "room")
    assert daw("get", path, "tracks.close.effects.align.delay_ms") == 3.438
    # Top leads close by 1 ms and close is held back 3.438: top waits for it,
    # and close keeps what lines it up with the room.
    out = daw("align", path, "close", "top")
    assert out["align"]["close"]["delay_ms"] == 3.438
    assert out["align"]["top"]["delay_ms"] == pytest.approx(4.438, abs=0.03)
    # Top is new to it, but align cannot know nothing was lined up to it.
    assert "top" in out["note"] and "room" in out["note"]
    assert daw("get", path, "tracks.close.effects.align.delay_ms") == 3.438
    assert not daw("align", path, "close", "room")["changed"]


def test_a_delay_that_changes_names_the_tracks_lined_up_before(tmp_path):
    # Room lined up to close: room flipped, close held back. Then top to
    # room: room, b, is held back 1 ms more against top's lead, which moves
    # it against close too, and the reply says so.
    close = drums()
    room = room_of(close)
    top = np.concatenate([room[48:], np.zeros(48)])
    path = project(tmp_path, {"close": close, "room": room, "top": top})
    daw("align", path, "close", "room")
    out = daw("align", path, "top", "room")
    assert out["changed"] and "close" in out["note"] and "room" in out["note"]


def test_a_polarity_the_two_hardly_share_is_left_as_it_is(tmp_path):
    # The lows turned a quarter round and the highs as they were: a clear
    # lag, and a correlation at it too small to say which way up.
    close = drums()
    low = sosfiltfilt(butter(4, 400, output="sos", fs=SR), close)
    high = sosfiltfilt(butter(4, 2000, "high", output="sos", fs=SR), close)
    turned = np.imag(hilbert(low)) + 0.3 * high
    path = project(tmp_path, {"close": close, "turned": np.concatenate([np.zeros(100), turned[:-100]])})
    out = daw("align", path, "close", "turned")
    assert out["measured"]["polarity"] == "unclear" and out["measured"]["clarity"] > 4
    assert out["align"]["turned"]["invert"] == "none" and "polarity" in out["note"]
    assert daw("get", path, "tracks.turned.effects") == []
    assert daw("get", path, "tracks.close.effects.align.delay_ms") == 2.083


def test_a_bypassed_utility_of_its_own_settings_is_not_switched_on(kit):
    daw("effect", "add", kit, "tracks.room", "--type", "utility", "--id", "align")
    daw("set", kit, "tracks.room.effects.align.gain_db", -12)
    daw("set", kit, "tracks.room.effects.align.bypass", "true")
    with pytest.raises(ValueError, match="bypassed with gain"):
        daw("align", kit, "close", "room")
    assert daw("get", kit, "tracks.close.effects") == []
    # At its defaults, but with a lane of its own.
    daw("set", kit, "tracks.room.effects.align.gain_db", 0)
    daw("lane", "set", kit, "tracks.room", "effects.align.gain_db", '[{"at": 0, "value": 0}, {"at": 8, "value": -12}]')
    with pytest.raises(ValueError, match="lanes of its own"):
        daw("align", kit, "close", "room")
    # The lane by the utility's place in the chain.
    daw("lane", "remove", kit, "tracks.room", "effects.align.gain_db")
    daw("lane", "set", kit, "tracks.room", "effects.0.gain_db", '[{"at": 0, "value": 0}, {"at": 8, "value": -12}]')
    with pytest.raises(ValueError, match="lanes of its own"):
        daw("align", kit, "close", "room")


def test_a_delay_set_by_hand_counts_as_the_whole_frames_it_plays(kit):
    # 0.01 ms plays as no frame at all: the room's delay is worked out from 0.
    daw("effect", "add", kit, "tracks.room", "--type", "utility", "--id", "align")
    daw("set", kit, "tracks.room.effects.align.delay_ms", 0.01)
    out = daw("align", kit, "room", "close")
    assert out["align"]["room"]["delay_ms"] == 0.0
    assert out["align"]["close"]["delay_ms"] == 3.438


def test_an_edit_is_refused_unless_the_song_is_the_one_expected(kit):
    with pytest.raises(ValueError, match="not the one --expect names"):
        daw("--expect", "0" * 64, "align", kit, "close", "room")
    assert daw("get", kit, "tracks.close.effects") == []
    sha = daw("status", kit)["project_sha256"]
    assert daw("--expect", sha, "align", kit, "close", "room")["changed"]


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
    daw("set", path, "tracks.two.audio.0.active", "false")
    with pytest.raises(ValueError, match="two is silent"):
        daw("align", path, "one", "two")


def test_a_device_of_ones_own_is_fed_as_it_would_sound_too(kit, tmp_path, monkeypatch):
    # The room through a device of the person's own, the close one soloed:
    # the device's cache is made from the song with the solo left out, the
    # one a render of the song unsoloed finds; a solo would be another.
    monkeypatch.setenv("AAW_WORKSPACE", str(tmp_path / "workspace"))
    daw("plugin", "new", "Tilt EQ")
    daw("effect", "add", kit, "tracks.room", "--type", "tilt-eq")
    daw("set", kit, "tracks.close.solo", "true")
    out = daw("align", kit, "close", "room", "--dry-run")
    assert out["measured"]["polarity"] == "inverted" and out["measured"]["correlation"] < -0.9
    caches = kit.parent / ".daw" / "devices"
    made = sorted(caches.glob("*.wav"))
    assert len(made) == 1
    daw("set", kit, "tracks.close.solo", "false")
    render(kit, tmp_path / "unsoloed")
    assert sorted(caches.glob("*.wav")) == made


def test_mute_and_solo_are_listening_and_left_out(kit):
    # Close soloed, room muted: each still measured as it would sound.
    daw("set", kit, "tracks.close.solo", "true")
    daw("set", kit, "tracks.room.mute", "true")
    out = daw("align", kit, "close", "room")
    assert out["measured"]["polarity"] == "inverted" and out["align"]["close"]["delay_ms"] == 3.438
