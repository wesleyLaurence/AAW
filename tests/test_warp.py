"""`daw audio warp`: a generated song played live, with an intro, a step and a
band's drift, warped `--to-beats` into a session at a steady tempo, renders
every downbeat on the grid; a split of it renders the same; and `daw check`
warns of a stretch that can be heard."""

import numpy as np
import pytest

from agent_daw import beats
from agent_daw.model import TempoMap, load, save, validate
from helpers import daw, render
from test_tempo_follow import LIVE_BARS, live


def downbeats(path):
    report = beats.measure(path)
    return np.array([b["seconds"] for b in report["beats"] if b["beat"] == 1 and b["bar"] >= 1])


def song(tmp_path, tempo=128.0):
    project = {
        "session": {"tempo": tempo, "length_beats": 4 * (LIVE_BARS + 2), "end_fade_ms": 0},
        "samples": {"live": {"path": "live.wav"}},
        "tracks": [{"id": "live", "audio": [{"sample": "live", "at": 4, "stretch": "preserve_pitch"}]}],
    }
    path = tmp_path / "song.yaml"
    save(validate(project), path)
    return path


def test_a_live_song_warped_to_its_beats_plays_every_bar_on_the_grid(tmp_path):
    truth = live(tmp_path / "live.wav")
    path = song(tmp_path)
    reply = daw("audio", "warp", path, "tracks.live.audio.0", "--to-beats")
    assert reply["by"] == "bar" and reply["from_bar"] == 1
    # The clip starts on the first downbeat now, after the pickup.
    assert reply["starts_at_seconds"] == pytest.approx(truth[2], abs=0.005)
    assert "start_moved" in reply
    assert reply["markers"] == LIVE_BARS
    # From 120 and 150 to 128, the stretch at 150 is the furthest.
    assert reply["stretches"]["furthest"][0]["percent"] == pytest.approx(-14.7, abs=1.5)
    clip = load(path)["tracks"][0]["audio"][0]
    assert clip["warp"][1]["beat"] == 4 and clip["source_bpm"] is None

    checked = daw("check", path)
    assert any(w["code"] == "warp-audible" for w in checked["warnings"]), checked

    render(path, tmp_path / "render")
    lane = TempoMap.of(load(path))
    grid = np.array([lane.seconds(4 + 4 * i) for i in range(LIVE_BARS)])
    heard = downbeats(tmp_path / "render" / "stems" / "live.wav")
    assert len(heard) == LIVE_BARS
    assert np.abs(heard - grid).max() < 0.005

    # Split in the middle of a bar, it plays the same.
    daw("audio", "split", path, "tracks.live.audio.0", "--at", "62")
    render(path, tmp_path / "split")
    split = downbeats(tmp_path / "split" / "stems" / "live.wav")
    assert len(split) == LIVE_BARS
    assert np.abs(split - grid).max() < 0.005


def test_by_beat_from_a_bar_and_markers_by_hand(tmp_path):
    live(tmp_path / "live.wav")
    path = song(tmp_path, tempo=150.0)
    reply = daw("audio", "warp", path, "tracks.live.audio.0", "--to-beats", "--by", "beat", "--from-bar", "17")
    assert reply["from_bar"] == 17 and reply["by"] == "beat"
    clip = load(path)["tracks"][0]["audio"][0]
    marker_beats = [float(m["beat"]) for m in clip["warp"]]
    # Bars before the one the clip starts on are kept before its start.
    assert marker_beats[0] == -64 and 0 in marker_beats and 1 in marker_beats
    # At 150 the stretch from bar 17 on is the band's own speed, within its drift.
    assert all(abs(s["percent"]) < 30 for s in reply["stretches"]["furthest"])

    removed = daw("audio", "warp", path, "tracks.live.audio.0", "--remove", "1")
    assert removed["markers"] == len(marker_beats) - 1
    daw("audio", "warp", path, "tracks.live.audio.0", "--add", "1/2")
    daw("audio", "warp", path, "tracks.live.audio.0", "--move", "1/2", "--seconds", str(clip["warp"][65]["seconds"] - 0.1))
    daw("audio", "warp", path, "tracks.live.audio.0", "--clear")
    assert load(path)["tracks"][0]["audio"][0]["warp"] is None
