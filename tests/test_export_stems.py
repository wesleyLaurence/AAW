"""`daw export --stems`: a WAV of each family, with its share of the returns and
without the master chain, checked to sum to the mix."""

import json

import numpy as np
import pytest
import soundfile as sf

from agent_daw.model import load, save
from helpers import SR, cli, daw, drum_track, render


def ok(*args):
    status, out = cli("export", *args)
    if status:
        raise ValueError(out["error"])
    return out


def wav(path):
    x, rate = sf.read(path, always_2d=True, dtype="float64")
    assert rate == SR
    return x


@pytest.fixture
def song(tmp_path):
    """Drums in a group, a bass ducked by the kick, keys alone, the snare and
    the keys in one reverb, and a master chain pushing into a limiter."""
    folder = tmp_path / "song"
    folder.mkdir()
    t = np.arange(4 * SR) / SR
    sf.write(folder / "low.wav", 0.6 * np.sin(2 * np.pi * 55 * t), SR, subtype="FLOAT")
    sf.write(folder / "high.wav", 0.4 * np.sin(2 * np.pi * 660 * t[: SR // 2]) * np.hanning(SR // 2), SR, subtype="FLOAT")
    hit = np.random.default_rng(0).standard_normal(SR // 10) * np.exp(-np.arange(SR // 10) / 500)
    sf.write(folder / "hit.wav", 0.5 * hit / np.abs(hit).max(), SR, subtype="FLOAT")
    save(
        {
            "session": {"title": "Fam", "tempo": 120, "length_beats": 8, "master_gain_db": 0, "end_fade_ms": 0},
            "samples": {"low": {"path": "low.wav"}, "high": {"path": "high.wav"}, "hit": {"path": "hit.wav"}},
            "groups": [{"id": "drums"}],
            "returns": [{"id": "verb", "effects": [{"type": "reverb", "mix_percent": 100, "decay_seconds": 1.5}]}],
            "tracks": [
                drum_track("kick", "k", "hit", 8, range(0, 8, 2), group="drums", gain_db=-6),
                drum_track("snare", "s", "hit", 8, range(1, 8, 2), group="drums", gain_db=-9, sends=[{"to": "verb", "gain_db": -6}]),
                drum_track("bass", "b", "low", 8, [0], effects=[{"type": "compressor", "threshold_db": -30, "ratio": 8, "sidechain": "kick", "release_ms": 80}]),
                drum_track("keys", "x", "high", 8, [0, 4], sends=[{"to": "verb", "gain_db": -3}]),
            ],
            "master": {"effects": [{"type": "utility", "gain_db": 6}, {"type": "limiter", "ceiling_db": -1}]},
        },
        folder / "song.yaml",
    )
    return folder / "song.yaml"


def unmastered(song, tmp_path):
    """The song rendered by `daw render` without its master chain: the mix
    the stems are to sum to, made another way."""
    copy = tmp_path / "bare" / "song.yaml"
    copy.parent.mkdir()
    for f in song.parent.glob("*.wav"):
        (copy.parent / f.name).write_bytes(f.read_bytes())
    d = load(song)
    d["master"]["effects"] = []
    save(d, copy)
    render(copy, output=tmp_path / "bare-render")
    return wav(tmp_path / "bare-render" / "mix.wav")


def test_each_family_has_its_share_of_the_returns_and_they_sum_to_the_mix(song, tmp_path):
    out = ok(song, "--stems", "--bits", "32")
    folder = song.parent / "exports" / "Fam stems"
    assert out["folder"] == str(folder.resolve())
    assert [f["file"] for f in out["files"]] == ["drums.wav", "bass.wav", "keys.wav"]
    assert out["files"][0]["tracks"] == ["kick", "snare"] and out["files"][0]["kind"] == "group"
    assert out["sum"]["sums_to_mix"] is True and out["sum"]["difference_under_mix_db"] > 100
    assert out["master_chain_left_out"] == ["utility", "limiter"]
    assert any("not in the stems" in w for w in out["warnings"])
    stems = {f["family"]: wav(folder / f["file"]) for f in out["files"]}
    # The sum is the song rendered without its master chain, by the render.
    bare = unmastered(song, tmp_path)
    assert np.max(np.abs(sum(stems.values()) - bare)) < 1e-6
    # The keys stop at beat 5 and their reverb rings on in their stem, as
    # the snare's does in the drums'.
    after = slice(int(2.6 * SR), int(2.9 * SR))
    assert np.sqrt(np.mean(stems["keys"][after] ** 2)) > 1e-3
    # The muted kick still ducks the bass in its stem: the bass is lower
    # just after each kick than just before the next.
    bass = stems["bass"][:, 0]
    hit, gap = slice(int(0.01 * SR), int(0.05 * SR)), slice(int(0.85 * SR), int(0.95 * SR))
    assert np.sqrt(np.mean(bass[hit] ** 2)) < 0.5 * np.sqrt(np.mean(bass[gap] ** 2))
    record = json.loads((folder / "stems.json").read_text())
    assert record["files"] == out["files"] and str(tmp_path) not in json.dumps(record)


def test_a_compressor_two_families_share_is_named_when_the_sum_parts(song):
    d = load(song)
    d["returns"][0]["effects"].append({"type": "compressor", "threshold_db": -40, "ratio": 10})
    save(d, song)
    out = ok(song, "--stems", "drums,keys,bass", "--to", "Parted", "--bits", "32")
    assert out["sum"]["sums_to_mix"] is False
    assert out["shared"] == [{"row": "returns.verb", "families": ["drums", "keys"], "effects": ["reverb", "compressor"]}]
    assert any("do not sum" in w and "returns.verb (reverb, compressor) is shared by drums, keys" in w for w in out["warnings"])


def test_families_are_named_by_group_or_track_and_each_track_is_in_one(song):
    out = ok(song, "--stems", "kick,snare", "--bits", "32")
    assert [f["family"] for f in out["files"]] == ["kick", "snare"]
    assert out["left_out"] == ["bass", "keys"] and out["sum"]["sums_to_mix"] is False
    assert any("bass, keys are heard and in no stem" in w for w in out["warnings"])
    for named, error in [
        ("drums,kick", "kick is in both drums and kick"),
        ("verb", "verb is a return"),
        ("drums,drums", "drums is named twice"),
        ("toms", "Unknown track or group: toms"),
    ]:
        status, said = cli("export", song, "--stems", named, "--to", "x", "--replace")
        assert status and error in said["error"], (named, said)
    status, said = cli("export", song, "--stems", "--peak", "-1")
    assert status and "--peak does not go with --stems" in said["error"]


def test_the_persons_mute_holds_in_the_stems(song):
    daw("set", song, "tracks.snare.mute", "true")
    out = ok(song, "--stems", "--bits", "32")
    assert out["files"][0]["tracks"] == ["kick"]
    assert out["sum"]["sums_to_mix"] is True and out["left_out"] == []


def test_unlimited_stems_over_full_scale_are_refused_unless_turned_down_or_float(song):
    daw("set", song, "tracks.bass.gain_db", "12")
    daw("set", song, "tracks.bass.effects.0.bypass", "true")
    status, said = cli("export", song, "--stems")
    assert status and "bass peaks at" in said["error"] and "--bits 32" in said["error"]
    assert not (song.parent / "exports" / "Fam stems").exists()
    out = ok(song, "--stems", "--gain", "-12")
    assert out["gain_db"] == -12 and out["format"]["bits"] == 24
    assert max(f["peak_dbfs"] for f in out["files"]) < 0
    assert out["sum"]["sums_to_mix"] is True
    out = ok(song, "--stems", "--bits", "32", "--to", "Float")
    assert max(f["peak_dbfs"] for f in out["files"]) > 0


def test_a_folder_with_stems_is_kept_unless_replaced_and_old_stems_go(song):
    ok(song, "--stems", "--bits", "32")
    folder = song.parent / "exports" / "Fam stems"
    (folder / "notes.txt").write_text("mine")
    status, said = cli("export", song, "--stems")
    assert status and "pass --replace" in said["error"]
    out = ok(song, "--stems", "kick,snare,bass,keys", "--replace", "--bits", "16")
    names = sorted(p.name for p in folder.iterdir())
    assert names == ["bass.wav", "keys.wav", "kick.wav", "notes.txt", "snare.wav", "stems.json"]
    assert out["format"] == {"container": "wav", "bits": 16, "dither": "triangular, one step"}
    # A run that fails leaves the stems there as they were.
    before = {p.name: p.read_bytes() for p in folder.iterdir()}
    daw("set", song, "tracks.bass.gain_db", "24")
    daw("set", song, "tracks.bass.effects.0.bypass", "true")
    status, said = cli("export", song, "--stems", "drums,bass,keys", "--replace")
    assert status and "bass peaks at" in said["error"]
    assert {p.name: p.read_bytes() for p in folder.iterdir()} == before
    daw("set", song, "tracks.bass.gain_db", "0")
    daw("set", song, "tracks.bass.effects.0.bypass", "false")
    assert out["sum"]["sums_to_mix"] is True
    # Each stem's dither is its own: the noise two stems carry over their
    # float selves is not the same noise.
    floats = ok(song, "--stems", "kick,snare,bass,keys", "--bits", "32", "--to", "Float")
    noise = [wav(folder / f["file"]) - wav(song.parent / "exports" / "Float" / f["file"]) for f in floats["files"]]
    assert all(np.std(n) > 1e-6 for n in noise)
    assert abs(np.corrcoef(noise[0][:, 0], noise[1][:, 0])[0, 1]) < 0.1


def test_a_range_of_the_stems_is_cut_from_the_song(song):
    out = ok(song, "--stems", "--bars", "2", "--bits", "32")
    x = wav(song.parent / "exports" / "Fam stems" / "keys.wav")
    assert len(x) == 2 * SR and out["range"]["start"] == "2:1" and out["range"]["whole_song"] is False
    # The keys' second note, at beat 4, starts the bar.
    assert np.max(np.abs(x[: SR // 4])) > 0.05


def test_a_stem_renamed_only_in_case_is_kept_on_replace(song):
    ok(song, "--stems", "--bits", "32")
    folder = song.parent / "exports" / "Fam stems"
    record = json.loads((folder / "stems.json").read_text())
    record["files"][0]["file"] = "Drums.wav"
    (folder / "stems.json").write_text(json.dumps(record))
    out = ok(song, "--stems", "--bits", "32", "--replace")
    assert {f["file"] for f in out["files"]} <= {p.name for p in folder.iterdir()}
