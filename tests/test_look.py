"""`daw look`: a stretch of a render or a file drawn on its bars.

What is drawn is checked through what it is drawn from: the stretch, the clips
and notes found there, and the spectrogram's numbers on sounds that are known.
"""

import shutil

import numpy as np
import pytest
import soundfile as sf

from agent_daw import look
from agent_daw.model import TempoMap, load_snapshot, save
from helpers import SR, beat_song, cli, daw, drum_track, render, tone

PNG = b"\x89PNG\r\n\x1a\n"


@pytest.fixture(scope="module")
def song(tmp_path_factory):
    """Two sections at 120 in 3/4: a click on each bar, and a tone in two audio
    clips crossing over at beat 6, the first looped, with one clip switched off."""
    folder = tmp_path_factory.mktemp("look") / "song"
    folder.mkdir()
    sf.write(folder / "hit.wav", np.r_[np.ones((48, 2)) * 0.5, np.zeros((4800, 2))], SR)
    sf.write(folder / "tone.wav", tone(440, 4), SR)
    save(
        {
            "session": {"tempo": 120, "sample_rate": SR, "length_beats": 12, "time_signature": "3/4"},
            "samples": {"hit": {"path": "hit.wav"}, "tone": {"path": "tone.wav"}},
            "sections": [{"id": "one", "at": 0, "length_beats": 6}, {"id": "two", "at": 6, "length_beats": 6}],
            "tracks": [
                drum_track("drums", "kick", "hit", 12, [0, 3, 6, 9]),
                {
                    "id": "pad",
                    "audio": [
                        {"sample": "tone", "at": 0, "source_end_seconds": 1, "active": False},
                        {"sample": "tone", "at": 0, "length_beats": 6, "loop_beats": 2, "fade_out_ms": 20},
                        {"sample": "tone", "at": 6, "source_end_seconds": 1.5, "fade_in_ms": 20, "lead_ms": 0},
                    ],
                },
            ],
        },
        folder / "song.yaml",
    )
    render(folder / "song.yaml")
    return folder


def test_a_stretch_of_two_tracks(song):
    latest = song / "renders" / "latest.json"
    # The Rust command and the Python one are one command.
    said = daw("look", latest, "--bars", "2-3", "--track", "drums,pad", "--track", "mix")
    picture = song / "renders" / daw_folder(song) / "analysis" / "look" / "drums-pad-mix-bars-2-3.png"
    assert said["picture"] == str(picture.resolve()) and picture.read_bytes()[:8] == PNG
    assert said["from"] == {"seconds": 1.5, "bar": 2, "beat": 1, "beats": 3}
    assert said["to"] == {"seconds": 4.5, "bar": 4, "beat": 1, "beats": 9}
    assert said["sections"] == ["one", "two"]
    drums, pad, mix = said["rows"]
    assert [r["kind"] for r in said["rows"]] == ["track", "track", "mix"]
    # The notes at beats 3 and 6, and not the one at 9, where the stretch ends.
    assert drums["notes"] == 2 and [c["path"] for c in drums["clips"]] == ["tracks.drums.clips.drums"]
    # Each clip by its own number in the song: the one switched off is not drawn,
    # and a looped one is there once for each time round.
    assert [c["path"] for c in pad["clips"]] == ["tracks.pad.audio.1"] * 2 + ["tracks.pad.audio.2"]
    assert pad["clips"][-1]["from"]["bar"] == 3 and pad["clips"][-1]["from"]["beat"] == 1
    assert "clips" not in mix and pad["peak_dbfs"] == -6


def daw_folder(song):
    return next(p.name for p in (song / "renders").iterdir() if p.is_dir())


@pytest.mark.parametrize(
    "asked, start, end",
    [
        (["--bars", "4"], 4.5, 6.0),
        (["--beats", "5.5-13/2"], 2.75, 3.25),
        (["--seconds", "0:01-1.25"], 1.0, 1.25),
        (["--section", "two"], 3.0, 6.0),
        (["--bars", "4-9"], 4.5, 6.0),  # what there is of it
        ([], 0.0, 6.0),
    ],
)
def test_each_way_to_name_a_stretch(song, tmp_path, asked, start, end):
    picture = tmp_path / "out" / "look.png"
    code, said = cli("look", song / "renders" / "latest.json", *asked, "--picture", picture)
    assert code == 0, said
    assert (said["from"]["seconds"], said["to"]["seconds"]) == (start, end)
    assert said["picture"] == str(picture.resolve()) and picture.read_bytes()[:8] == PNG


@pytest.mark.parametrize(
    "asked, why",
    [
        (["--bars", "0-2"], "1 or later"),
        (["--bars", "3-2"], "same bar or a later one"),
        (["--bars", "two"], "such as 19-21"),
        (["--bars", "5-6"], "The audio goes from 0.000 to 6.000 s"),
        (["--beats", "3"], "from one beat to another"),
        (["--beats", "4-3"], "ends where it starts"),
        (["--seconds", "1-x"], "Not a time"),
        (["--section", "three"], "its sections are one, two"),
        (["--track", "bass"], "it has mix, drums, pad"),
        (["--track", "a,b,c,d,e,f,g"], "At most 6"),
        (["--picture", "look.jpg"], ".png"),
    ],
)
def test_what_is_refused_says_why(song, asked, why):
    code, said = cli("look", song / "renders" / "latest.json", *asked)
    assert code != 0 and why in said["error"], said


def test_a_preview_is_on_the_songs_bars(song):
    made = render(song / "song.yaml", section="two")
    code, said = cli("look", made["directory"], "--bars", "3")
    assert code == 0, said
    assert said["from"]["seconds"] == 3.0 and said["from"]["bar"] == 3 and said["sections"] == ["two"]
    code, said = cli("look", made["directory"], "--bars", "1")
    assert code != 0 and "from 3.000 to 6.000 s" in said["error"]


def test_audio_clips_whose_files_are_gone_are_said_and_not_drawn(song, tmp_path):
    moved = tmp_path / "elsewhere" / "renders"
    shutil.copytree(song / "renders" / daw_folder(song), moved / "kept")
    report = moved / "kept" / "report.json"
    report.write_text(report.read_text().replace(str(song), str(tmp_path / "gone")))
    code, said = cli("look", moved / "kept", "--track", "pad")
    assert code == 0, said
    assert said["rows"][0]["clips"] == [] and "does not read" in said["rows"][0]["no_clips"]


def test_a_file_has_bars_where_its_beat_map_is_kept(tmp_path, monkeypatch):
    monkeypatch.setenv("TMPDIR", str(tmp_path / "tmp"))
    (tmp_path / "tmp").mkdir()
    path = tmp_path / "library" / "song.wav"
    path.parent.mkdir()
    times = beat_song(path, bars=12, pickup=1)
    code, said = cli("look", path, "--seconds", "2-4")
    assert code == 0, said
    assert "daw samples beats" in said["no_beat_map"] and said["from"] == {"seconds": 2.0}
    # Nothing is written beside a file that may be in the person's library.
    assert [p.name for p in path.parent.iterdir()] == ["song.wav"]
    assert str(tmp_path / "tmp") in said["picture"]
    code, said = cli("look", path, "--bars", "2")
    assert code != 0 and "daw samples beats" in said["error"]
    code, _ = cli("samples", "--db", tmp_path / "index.sqlite", "beats", path)
    assert code == 0
    code, said = cli("look", path, "--bars", "2-3")
    assert code == 0, said
    # The first downbeat is beat 1 of the list, after the pickup.
    assert said["from"]["seconds"] == pytest.approx(times[5], abs=0.01)
    assert said["to"]["seconds"] == pytest.approx(times[13], abs=0.01)
    assert (said["from"]["bar"], said["from"]["beat"], said["to"]["bar"]) == (2, 1, 4)
    code, said = cli("look", path, "--track", "drums")
    assert code != 0 and "this file has none" in said["error"]


def heard(tmp_path, x, first=0, last=None):
    path = tmp_path / "x.wav"
    sf.write(path, x, SR, subtype="FLOAT")
    return look.heard(look.Row("x", "file", path), SR, first, len(x) if last is None else last, 0.0)


@pytest.mark.parametrize("hz", [50, 220, 1000, 2100, 9000])
def test_a_tone_is_at_its_pitch_and_its_level(tmp_path, hz):
    """Through each window and where two meet: a sine at half scale reads -6 dB."""
    sound = heard(tmp_path, tone(hz, 4, 0.5))
    row = int(np.argmax(sound["db"][:, 600]))
    assert sound["edges"][row] * 0.99 <= hz <= sound["edges"][row + 1] * 1.01
    assert sound["db"][row, 600] == pytest.approx(-6, abs=1.5)
    assert sound["peak_dbfs"] == pytest.approx(-6, abs=0.1)


def test_channels_that_cancel_are_still_seen(tmp_path):
    x = tone(1000, 1, 0.5)
    x[:, 1] *= -1
    assert heard(tmp_path, x)["db"].max() == pytest.approx(-6, abs=1.5)


@pytest.mark.parametrize("seconds", [0.5, 8, 120])
def test_a_click_shows_however_long_the_stretch(tmp_path, seconds):
    """One sample out of place in a low tone is a line up the treble, at its time."""
    x = tone(100, seconds, 0.25)
    at = round(0.6 * len(x))
    x[at] += 0.5
    sound = heard(tmp_path, x)
    high = sound["db"][sound["edges"][:-1] > 5000].mean(axis=0)
    column = int(np.argmax(high))
    assert column == pytest.approx(0.6 * look.COLUMNS, abs=13)
    assert high[column] > np.median(high) + 20
    # And as a spike in the waveform, in the column it falls in.
    if not sound["samples"]:
        assert int(np.argmax(sound["wave"][0][1])) == pytest.approx(0.6 * look.COLUMNS, abs=1)


def test_the_edge_of_a_stretch_is_the_sound_there_and_not_silence(tmp_path):
    """A close look inside a held tone has no fade at its sides, and at the file's
    own start has."""
    x = tone(60, 4, 0.5)
    inside = heard(tmp_path, x, SR, 2 * SR)["db"].max(axis=0)
    assert inside.max() - inside.min() < 0.5
    whole = heard(tmp_path, x, 0, SR)["db"].max(axis=0)
    assert whole[0] < whole[600] - 4


def test_notes_and_bars_follow_a_tempo_that_changes():
    """Bars are where the song's tempo lane puts them."""
    ruler = look.SongRuler.__new__(look.SongRuler)
    ruler.tempo = TempoMap([(0, 120, 0.0), (4, 60, 2.0)])
    ruler.bar, ruler.unit = 4.0, 1.0
    assert [ruler.bar_at(b) for b in (1, 2, 3)] == [0.0, 2.0, 6.0]
    assert [line[0] for line in ruler.lines(1.5, 4.0)] == [1.5, 2.0, 3.0, 4.0]
    played = [("a", 4.0, 5.0, 60.0, ""), ("a", 0.0, 1.0, None, "kick -2"), ("b", 4.0, 5.0, 61.0, "")]
    assert look.notes_of(played, "a", ruler.tempo, 0.0, 6.0) == [(0.0, 0.5, "kick -2", 0.0), (2.0, 3.0, "C4", 60.0)]


def test_a_silent_stretch_is_drawn_as_silence(tmp_path):
    path = tmp_path / "quiet.wav"
    sf.write(path, np.zeros((SR, 2)), SR)
    code, said = cli("look", path, "--picture", tmp_path / "quiet.png")
    assert code == 0, said
    assert said["rows"][0]["peak_dbfs"] is None and (tmp_path / "quiet.png").read_bytes()[:8] == PNG


def test_it_is_described():
    said = daw("describe", "listen.look")["semantics"]["look"]
    for flag in ("--bars", "--beats", "--seconds", "--section", "--track", "--picture"):
        assert flag in said
    assert "do not say you listened" in daw("describe", "listen.look_for")["semantics"]["look_for"]
