"""Delay, reverb, sends and returns, tested with generated audio.

An effect chain is run on its own by rendering a song that plays the test signal
once on a track with those effects; the track's stem is the chain's output.
"""

import numpy as np
import pytest
import soundfile as sf
import yaml
from scipy.signal import butter, sosfilt
from agent_daw.model import load, save, validate
from agent_daw.perception import compare, listen
from helpers import SR, cli, daw, drum_track, level_db, render, run_chain, stem


def impulse(seconds, amp=0.5):
    x = np.zeros((round(seconds * SR), 2))
    x[0] = amp
    return x


def noise(seconds, seed=1, amp=0.1):
    n = np.random.default_rng(seed).normal(0, amp, round(seconds * SR))
    return np.column_stack([n, n])


def decay_time(x, low, high):
    """Schroeder backward-integrated T30 in a band, extrapolated to 60 dB."""
    band = sosfilt(butter(4, [low, high], "bandpass", fs=SR, output="sos"), x)
    energy = np.cumsum(band[::-1] ** 2)[::-1]
    curve = 10 * np.log10(energy / energy[0] + 1e-300)
    return (np.argmax(curve < -35) - np.argmax(curve < -5)) / SR * 2


def delay(**kw):
    return {"type": "delay", "time_beats": "1/2", **kw}


def reverb(**kw):
    return {"type": "reverb", **kw}


def test_delay_echoes_land_on_tempo_synced_frames(tmp_path):
    # A third of a beat at 120 BPM is exactly 8000 frames.
    spec = delay(time_beats="1/3", feedback_percent=50)
    y, _ = run_chain(tmp_path / "a", [spec], impulse(1))
    assert list(np.flatnonzero(y[:30000, 0])) == [8000, 16000, 24000]
    assert list(y[[8000, 16000, 24000], 0]) == [0.5, 0.25, 0.125]
    assert np.array_equal(y[:, 0], y[:, 1])


def test_ping_pong_starts_left_and_alternates(tmp_path):
    spec = delay(feedback_percent=50, ping_pong=True)
    y, _ = run_chain(tmp_path / "a", [spec], impulse(2))
    assert list(y[[12000, 24000, 36000], 0]) == [0.5, 0, 0.125]
    assert list(y[[12000, 24000, 36000], 1]) == [0, 0.25, 0]


def test_delay_highcut_darkens_each_repeat(tmp_path):
    spec = delay(feedback_percent=80, highcut_hz=3000)
    y = run_chain(tmp_path / "a", [spec], impulse(2))[0][:, 0]
    bright = []
    for k in (1, 2, 3):
        echo = y[k * 12000 : k * 12000 + 4000]
        power = abs(np.fft.rfft(echo)) ** 2
        freqs = np.fft.rfftfreq(len(echo), 1 / SR)
        bright.append(power[freqs > 6000].sum() / power.sum())
    assert bright[0] > bright[1] > bright[2]


def test_reverb_decay_damping_and_predelay(tmp_path):
    spec = reverb(decay_seconds=2, predelay_ms=20, damping_hz=3000)
    y, report = run_chain(tmp_path / "a", [spec], impulse(4))
    mid = decay_time(y[:, 0], 700, 1400)
    assert mid == pytest.approx(2, rel=0.1)
    # Above damping_hz the decay time falls as 1/f: about 0.6 s at 10 kHz.
    assert decay_time(y[:, 0], 8000, 12000) < 0.5 * mid
    assert np.max(abs(y[:960])) < 1e-12  # 20 ms at 48 kHz
    assert np.max(abs(y[960:1500])) > 1e-3
    # Each channel's response has the energy of its input.
    assert np.sum(y**2, axis=0) == pytest.approx([0.25, 0.25], rel=1e-4)
    assert report == [{"type": "reverb", "latency_frames": 0}]


def test_reverb_is_seeded_and_width_controls_correlation(tmp_path):
    x = noise(2)
    a, _ = run_chain(tmp_path / "a", [reverb()], x)
    assert np.array_equal(a, run_chain(tmp_path / "again", [reverb()], x)[0])
    assert not np.allclose(a, run_chain(tmp_path / "seed", [reverb(seed=1)], x)[0])
    assert abs(np.corrcoef(a[:, 0], a[:, 1])[0, 1]) < 0.1
    mono, _ = run_chain(tmp_path / "mono", [reverb(width_percent=0)], x)
    assert np.array_equal(mono[:, 0], mono[:, 1])


def test_reverb_level_is_energy_normalized(tmp_path):
    x = noise(6, amp=0.1)
    y, _ = run_chain(tmp_path / "a", [reverb(decay_seconds=1)], x)
    assert level_db(y[3 * SR :]) == pytest.approx(level_db(x[3 * SR :]), abs=0.5)


def test_reverb_spaces_have_their_own_responses(tmp_path):
    """A space shapes the response: a hall builds, a room answers at once with
    reflections, a plate keeps less low end, a gated one stops after its hold,
    a spring's first echo waits for its trip; each keeps the energy, and a song
    without one renders as before."""
    x = impulse(4)

    def response(space, **fields):
        y, _ = run_chain(tmp_path / f"{space}-{len(fields)}", [reverb(space=space, predelay_ms=0, **fields)], x)
        return y[:, 0]

    def share(y, ms):
        return np.sum(y[: int(ms * SR / 1000)] ** 2) / np.sum(y**2)

    hall, room, plate = response("hall"), response("room", decay_seconds=0.8), response("plate", decay_seconds=2)
    assert share(room, 30) > 0.4 > 0.003 > share(hall, 10)
    assert decay_time(hall, 100, 200) > 1.15 * decay_time(hall, 700, 1400)
    assert decay_time(plate, 100, 200) < 0.8 * decay_time(plate, 700, 1400)
    for y in (hall, room, plate):
        assert np.sum(y**2) == pytest.approx(0.25, rel=1e-4)
    gated = response("gated", decay_seconds=0.3)
    assert np.max(abs(gated[int(0.32 * SR) :])) < 1e-9
    assert np.max(abs(gated[int(0.25 * SR) : int(0.3 * SR)])) > 0.05 * np.max(abs(gated))
    spring = response("spring")
    # Its highs come round first, about 18 ms in on the shortest trip.
    assert share(spring, 15) < 0.05
    # Unless given, the space is diffuse, as every reverb was.
    plain, _ = run_chain(tmp_path / "plain", [reverb()], x)
    diffuse, _ = run_chain(tmp_path / "diffuse", [reverb(space="diffuse")], x)
    assert np.array_equal(plain, diffuse)
    with pytest.raises(ValueError, match="space"):
        run_chain(tmp_path / "bad", [reverb(space="cathedral")], x)


def test_reverb_lowcut_removes_low_end(tmp_path):
    t = np.arange(3 * SR) / SR
    x = np.column_stack([0.3 * np.sin(2 * np.pi * 60 * t)] * 2)
    full, _ = run_chain(tmp_path / "full", [reverb(lowcut_hz=20)], x)
    cut, _ = run_chain(tmp_path / "cut", [reverb(lowcut_hz=400)], x)
    assert level_db(cut[SR:]) < level_db(full[SR:]) - 15


def test_zero_mix_is_identity(tmp_path):
    x = noise(1)
    dry = x.astype(np.float32)
    assert np.array_equal(run_chain(tmp_path / "d", [delay(mix_percent=0)], x)[0], dry)
    assert np.array_equal(run_chain(tmp_path / "r", [reverb(mix_percent=0)], x)[0], dry)


def test_new_devices_are_block_partition_invariant(tmp_path):
    specs = [
        delay(time_beats="3/4", ping_pong=True, lowcut_hz=200, highcut_hz=5000),
        reverb(decay_seconds=0.5, predelay_ms=12),
        {"type": "compressor", "threshold_db": -24, "sidechain": "kick"},
        reverb(decay_seconds=3, mix_percent=30, seed=7),
    ]
    rng = np.random.default_rng(3)
    x = rng.normal(0, 0.3, (3 * SR, 2))
    keys = {"kick": rng.normal(0, 0.5, (3 * SR, 2))}
    a, b, c = (
        run_chain(tmp_path / str(size), specs, x, keys=keys, tempo=128, block_size=size)[0]
        for size in (127, 4096, 6 * SR)
    )
    assert np.array_equal(a, b) and np.array_equal(b, c)


@pytest.fixture
def mix(tmp_path):
    t = np.arange(SR // 4) / SR
    kick = 0.9 * np.sin(2 * np.pi * 55 * t) * np.exp(-t * 18)
    click = np.zeros(SR // 50)
    click[:480] = 0.5 * np.sin(2 * np.pi * 1000 * np.arange(480) / SR)
    sf.write(tmp_path / "kick.wav", kick, SR, subtype="FLOAT")
    sf.write(tmp_path / "click.wav", click, SR, subtype="FLOAT")
    data = {
        "session": {"tempo": 120, "length_beats": 8, "master_gain_db": -6},
        "samples": {"kick": {"path": "kick.wav"}, "click": {"path": "click.wav"}},
        "tracks": [
            drum_track(
                "snare",
                "s",
                "click",
                4,
                [3],
                sends=[
                    {"to": "plate", "gain_db": -6},
                    {"to": "echo", "gain_db": -12},
                ],
            ),
            drum_track("kick", "k", "kick", 8, [0, 1, 2, 3], loop_beats=4),
        ],
        "returns": [
            {"id": "plate", "effects": [{"type": "reverb", "decay_seconds": 1}]},
            {
                "id": "echo",
                "effects": [
                    {
                        "type": "delay",
                        "time_beats": "3/4",
                        "feedback_percent": 40,
                        "highcut_hz": 5000,
                        "ping_pong": True,
                    }
                ],
            },
        ],
        "sections": [{"id": "end", "at": 4, "length_beats": 4}],
    }
    path = tmp_path / "song.yaml"
    save(data, path)
    return path, data


def rerender(path, data, directory, **kw):
    save(data, path)
    render(path, directory, **kw)
    return directory


def test_returns_have_stems_that_sum_to_mix(mix, tmp_path):
    path, data = mix
    report = render(path, tmp_path / "full")
    assert list(report["tracks"]) == ["snare", "kick", "plate", "echo"]
    assert report["tracks"]["plate"]["kind"] == "return"
    assert report["tracks"]["plate"]["senders"] == ["snare"]
    assert report["tracks"]["plate"]["effects"][0]["type"] == "reverb"
    assert report["tracks"]["snare"]["kind"] == "track"
    assert report["tracks"]["snare"]["events"] == 1
    assert report["stems_sum_to_mix"] is True
    out = tmp_path / "full"
    total = sum(stem(out, n) for n in ["snare", "kick", "plate", "echo"])
    mixed = sf.read(out / "mix.wav", always_2d=True)[0]
    assert np.max(abs(mixed - total)) < 2e-7
    # The snare stem is dry; its reverb and echoes live on the return stems.
    after = round(1.5 * SR) + SR // 10
    assert not stem(out, "snare")[after:].any()
    assert level_db(stem(out, "plate")[after : after + SR // 2]) > -60
    echoes = stem(out, "echo")
    first = round(1.5 * SR) + 18000  # 3/4 beat after the hit
    assert abs(echoes[first : first + 480, 0]).max() > 0.01
    assert abs(echoes[first : first + 480, 1]).max() == 0


def test_post_fader_send_follows_gain_and_pre_fader_does_not(mix, tmp_path):
    path, data = mix
    base = stem(rerender(path, data, tmp_path / "base"), "plate")
    data["tracks"][0]["gain_db"] = -6
    quieter = stem(rerender(path, data, tmp_path / "quieter"), "plate")
    assert level_db(quieter) - level_db(base) == pytest.approx(-6, abs=1e-6)
    data["tracks"][0].update(pan=0.5)
    data["tracks"][0]["sends"][0]["pre_fader"] = True
    pre = stem(rerender(path, data, tmp_path / "pre"), "plate")
    assert np.array_equal(pre, base)


def test_mute_and_solo_silence_sends_but_never_returns(mix, tmp_path):
    path, data = mix
    data["tracks"][0]["mute"] = True
    assert not stem(rerender(path, data, tmp_path / "muted"), "plate").any()
    data["tracks"][0]["mute"] = False
    data["tracks"][1]["solo"] = True
    assert not stem(rerender(path, data, tmp_path / "kick-solo"), "plate").any()
    data["tracks"][1]["solo"] = False
    data["tracks"][0]["solo"] = True
    out = rerender(path, data, tmp_path / "snare-solo")
    assert stem(out, "plate").any() and not stem(out, "kick").any()
    data["returns"][0]["mute"] = True
    assert not stem(rerender(path, data, tmp_path / "return-muted"), "plate").any()


def test_return_preview_is_wet_stem_and_track_preview_is_dry(mix, tmp_path):
    path, data = mix
    render(path, tmp_path / "full")
    preview = render(path, tmp_path / "plate", track_id="plate")
    assert list(preview["tracks"]) == ["plate"]
    assert np.array_equal(
        stem(tmp_path / "plate", "plate"), stem(tmp_path / "full", "plate")
    )
    dry = render(path, tmp_path / "snare", track_id="snare")
    assert list(dry["tracks"]) == ["snare"]
    assert np.array_equal(
        stem(tmp_path / "snare", "snare"), stem(tmp_path / "full", "snare")
    )
    with pytest.raises(ValueError, match="Unknown track, group or return"):
        render(path, track_id="absent")


def test_section_preview_keeps_tails_from_earlier_notes(mix, tmp_path):
    path, data = mix
    render(path, tmp_path / "full")
    render(path, tmp_path / "end", section="end")
    full = sf.read(tmp_path / "full/mix.wav", always_2d=True)[0]
    region = sf.read(tmp_path / "end/mix.wav", always_2d=True)[0]
    assert np.array_equal(region, full[2 * SR : 4 * SR])
    # Half a second after the hit, a 1 s reverb tail is quiet but present.
    assert level_db(stem(tmp_path / "end", "plate")[: SR // 4]) > -90


def test_return_compressor_ducks_under_sidechain(mix, tmp_path):
    path, data = mix
    sf.write(path.parent / "pad.wav", noise(4, amp=0.2)[:, 0], SR, subtype="FLOAT")
    data["samples"]["pad"] = {"path": "pad.wav"}
    data["tracks"].append(drum_track("pad", "p", "pad", 8, [0], sends=[{"to": "plate"}]))
    data["returns"][0]["effects"].append(
        {
            "type": "compressor",
            "threshold_db": -40,
            "ratio": 10,
            "attack_ms": 1,
            "release_ms": 100,
            "sidechain": "kick",
        }
    )
    save(data, path)
    report = render(path, tmp_path / "duck")
    plate = stem(tmp_path / "duck", "plate")
    beat = SR // 2
    after = level_db(plate[5 * beat + 1000 : 5 * beat + 3000])
    before = level_db(plate[6 * beat - 3000 : 6 * beat - 1000])
    assert after < before - 6
    assert report["tracks"]["plate"]["effects"][1]["max_gain_reduction_db"] > 6


def test_render_with_returns_is_block_size_invariant(mix, tmp_path):
    path, data = mix
    a = render(path, tmp_path / "a", 127)
    b = render(path, tmp_path / "b", 4096)
    assert a["audio_sha256"] == b["audio_sha256"]
    assert a["tracks"]["echo"]["audio_sha256"] == b["tracks"]["echo"]["audio_sha256"]


def test_float_stems_have_no_timestamped_peak_chunk(mix, tmp_path):
    # libsndfile's PEAK chunk holds a write time, which made equal audio hash unequally.
    path, data = mix
    render(path, tmp_path / "a")
    assert b"PEAK" not in (tmp_path / "a" / "stems" / "echo.wav").read_bytes()


def slow_long_delay(d):
    d["session"]["tempo"] = 60
    d["returns"][1]["effects"][0]["time_beats"] = 12  # 12 s at 60 BPM


@pytest.mark.parametrize(
    "change, message",
    [
        (lambda d: d["tracks"][0]["sends"][0].update(to="hall"), "unknown return"),
        (lambda d: d["tracks"][0]["sends"][1].update(to="plate"), "one send"),
        (lambda d: d["returns"][0].update(id="kick"), "distinct from track"),
        (
            lambda d: d["tracks"][0].update(
                effects=[
                    {"type": "compressor", "threshold_db": -20, "sidechain": "plate"}
                ]
            ),
            "not return plate",
        ),
        (
            lambda d: d["returns"][0]["effects"].append(
                {"type": "compressor", "threshold_db": -20, "sidechain": "nope"}
            ),
            "unknown sidechain",
        ),
        (lambda d: d["returns"][0].update(sends=[]), "sends"),
        (
            lambda d: d["returns"][1]["effects"][0].update(time_beats="1/10000"),
            "1 ms to 10 s",
        ),
        (slow_long_delay, "1 ms to 10 s"),
        (lambda d: d["returns"][1]["effects"][0].update(time_beats=0), "time_beats"),
        (
            lambda d: d["returns"][1]["effects"][0].update(lowcut_hz=6000),
            "below highcut",
        ),
        (
            lambda d: d["returns"][0]["effects"][0].update(decay_seconds=30),
            "decay_seconds",
        ),
        (
            lambda d: d["returns"][0]["effects"][0].update(width_percent=150),
            "width_percent",
        ),
    ],
)
def test_routing_validation(mix, change, message):
    path, data = mix
    change(data)
    with pytest.raises(ValueError, match=message):
        validate(data)


def test_routing_round_trip_and_cli(mix, tmp_path):
    path, data = mix
    text = path.read_text()
    save(load(path), path)
    assert path.read_text() == text
    assert yaml.safe_load(text)["tracks"][0]["sends"][0] == {"to": "plate", "gain_db": -6.0}
    assert "time_beats: 3/4" in text
    code, inspected = cli("inspect", path)
    assert code == 0, inspected
    assert inspected["returns"][0] == {
        "id": "plate",
        "group": None,
        "gain_db": 0,
        "mute": False,
        "effects": ["reverb"],
        "sidechain": [],
        "senders": ["snare"],
        "automation": [],
    }
    snare = inspected["tracks"][0]
    assert snare["sends"][0] == {"to": "plate", "gain_db": -6, "pre_fader": False}
    code, described = cli("describe", "effects", "--schema")
    assert {"delay", "reverb"} <= set(described["schema"])
    assert set(described["routing"]) == {"send", "group", "return"}
    assert "returns" in described["semantics"]


def test_listen_measures_return_stems(mix, tmp_path):
    path, data = mix
    render(path, tmp_path / "full")
    report = listen(tmp_path / "full", images=False)
    assert report["tracks"]["plate"]["kind"] == "return"
    assert report["tracks"]["snare"]["kind"] == "track"
    assert report["tracks"]["plate"]["audio"]["silent"] is False
    assert "plate" not in report["musical_context"]["tracks"]


def test_compare_diffs_returns_present_in_both_renders(mix, tmp_path):
    path, data = mix
    before = rerender(path, data, tmp_path / "before")
    data["tracks"][0]["sends"][0]["gain_db"] = -12
    after = rerender(path, data, tmp_path / "after")
    report = compare(before, after, images=False)
    assert report["tracks"]["plate"]["actual_delta"]["rms_dbfs"] == pytest.approx(
        -6, abs=1e-3
    )
    assert report["tracks"]["snare"]["actual_delta"]["rms_dbfs"] == 0
    assert set(report["musical_context_delta"]) == {"snare", "kick"}


def test_a_group_sums_its_tracks_through_its_own_chain_and_has_a_stem(mix, tmp_path):
    path, data = mix
    base = render(path, tmp_path / "base")
    data["groups"] = [{"id": "drums", "gain_db": -6, "sends": [{"to": "echo", "gain_db": -12}]}]
    for track in data["tracks"]:
        track["group"] = "drums"
    save(data, path)
    report = render(path, tmp_path / "grouped")
    assert list(report["tracks"]) == ["snare", "kick", "drums", "plate", "echo"]
    assert report["tracks"]["drums"]["kind"] == "group"
    assert report["tracks"]["drums"]["tracks"] == ["snare", "kick"]
    assert report["tracks"]["snare"]["group"] == "drums"
    assert report["tracks"]["echo"]["senders"] == ["snare", "drums"]
    assert report["stems_sum_to_mix"] is False
    out = tmp_path / "grouped"
    # The tracks' stems are before the group; the group's is their sum at its level.
    gain = 10 ** (-6 / 20)
    assert np.array_equal(stem(out, "snare"), stem(tmp_path / "base", "snare"))
    expected = (stem(out, "snare") + stem(out, "kick")) * gain
    assert np.max(abs(stem(out, "drums") - expected)) < 1e-6
    # The ungrouped stems, the groups and the returns to the master sum to the mix.
    total = stem(out, "drums") + stem(out, "plate") + stem(out, "echo")
    mixed = sf.read(out / "mix.wav", always_2d=True)[0]
    assert np.max(abs(mixed - total)) < 2e-7
    # The group's preview is its stem.
    preview = render(path, tmp_path / "drums", track_id="drums")
    assert list(preview["tracks"]) == ["drums"]
    assert np.array_equal(stem(tmp_path / "drums", "drums"), stem(out, "drums"))
    assert np.array_equal(stem(tmp_path / "base", "kick"), stem(tmp_path / "grouped", "kick"))
    with pytest.raises(ValueError, match="Unknown track, group or return"):
        render(path, track_id="absent")


def test_a_return_in_a_group_is_turned_down_with_it(mix, tmp_path):
    path, data = mix
    daw("group", "add", path, "drums", "--tracks", "snare,kick", "--gain-db", "-6")
    assert daw("set", path, "returns.plate.group", "drums")["changed"]
    assert daw("inspect", path)["groups"][0]["returns"] == ["plate"]
    report = render(path, tmp_path / "inside")
    out = tmp_path / "inside"
    assert report["tracks"]["plate"]["group"] == "drums"
    assert report["tracks"]["drums"]["returns"] == ["plate"]
    assert report["stems_sum_to_mix"] is False
    # The plate's stem is before the group, which turns it down with the drums.
    gain = 10 ** (-6 / 20)
    expected = (stem(out, "snare") + stem(out, "kick") + stem(out, "plate")) * gain
    assert np.max(abs(stem(out, "drums") - expected)) < 1e-6
    assert np.max(abs(stem(out, "plate"))) > 0.01
    total = stem(out, "drums") + stem(out, "echo")
    mixed = sf.read(out / "mix.wav", always_2d=True)[0]
    assert np.max(abs(mixed - total)) < 2e-7
    # The group's preview takes the plate with it.
    preview = render(path, tmp_path / "drums", track_id="drums")
    assert list(preview["tracks"]) == ["drums", "plate"]
    assert np.max(abs(stem(tmp_path / "drums", "drums") - stem(out, "drums"))) < 1e-6
    # The drums cannot send to it: its sound would come back to it.
    with pytest.raises(ValueError, match="plate: its sound would come back to it: plate is in drums, drums sends to plate"):
        daw("send", "set", path, "drums", "plate", "--gain-db", "-10")
    # Removing the group leaves it on the master.
    daw("group", "remove", path, "drums")
    assert load(path)["returns"][0]["group"] is None
    assert "returns[].group" in daw("describe", "project")["fields"]
    assert "returns in it" in daw("describe", "effects")["semantics"]["groups"]


def test_a_group_of_groups_sums_them_and_is_made_from_the_command_line(mix, tmp_path):
    path, data = mix
    data["tracks"].insert(1, drum_track("pad", "k", "kick", 4, []) | {"clips": []})
    save(data, path)
    base = render(path, tmp_path / "base")
    daw("group", "add", path, "drums", "--tracks", "snare,kick")
    daw("group", "add", path, "synths", "--tracks", "pad")
    # A group of the two groups: the pad's track moves after the drums'.
    daw("group", "add", path, "music", "--groups", "drums,synths", "--gain-db", "-6")
    song = load(path)
    assert [t["id"] for t in song["tracks"]] == ["snare", "kick", "pad"]
    assert [g.get("group") for g in song["groups"]] == ["music", "music", None]
    summary = daw("inspect", path)
    music = next(g for g in summary["groups"] if g["id"] == "music")
    assert (music["groups"], music["tracks"], music["group"]) == (["drums", "synths"], [], None)
    assert next(g for g in summary["groups"] if g["id"] == "drums")["group"] == "music"
    # A cycle is refused with the names.
    with pytest.raises(Exception, match="cannot be in group"):
        daw("set", path, "groups.music.group", "drums")
    report = render(path, tmp_path / "nested")
    out = tmp_path / "nested"
    entry = report["tracks"]["music"]
    assert (entry["kind"], entry["tracks"], entry["groups"]) == ("group", ["snare", "kick", "pad"], ["drums", "synths"])
    assert report["tracks"]["drums"]["group"] == "music"
    assert report["stems_sum_to_mix"] is False
    # The outer group's stem is the inner groups' summed at its level, and
    # with the returns it is the mix.
    gain = 10 ** (-6 / 20)
    expected = (stem(out, "drums") + stem(out, "synths")) * gain
    assert np.max(abs(stem(out, "music") - expected)) < 1e-6
    total = stem(out, "music") + stem(out, "plate") + stem(out, "echo")
    mixed = sf.read(out / "mix.wav", always_2d=True)[0]
    assert np.max(abs(mixed - total)) < 2e-7
    assert np.array_equal(stem(out, "snare"), stem(tmp_path / "base", "snare"))
    # Removing the outer group leaves the inner ones on the master.
    daw("group", "remove", path, "music")
    assert [g.get("group") for g in load(path)["groups"]] == [None, None]
    assert "groups nest" in daw("describe", "project")["semantics"]["groups"]


def test_a_group_is_made_and_described_from_the_command_line(mix, tmp_path):
    path, data = mix
    data["tracks"].insert(1, drum_track("pad", "k", "kick", 4, []) | {"clips": []})
    save(data, path)
    daw("group", "add", path, "drums", "--tracks", "snare,kick", "--gain-db", "-3")
    song = load(path)
    assert [t["id"] for t in song["tracks"]] == ["snare", "kick", "pad"]
    assert [t.get("group") for t in song["tracks"]] == ["drums", "drums", None]
    assert (song["groups"][0]["id"], song["groups"][0]["gain_db"]) == ("drums", -3.0)
    daw("set", path, "tracks.pad.group", "drums")
    assert daw("inspect", path)["groups"][0]["tracks"] == ["snare", "kick", "pad"]
    daw("group", "remove", path, "drums")
    assert load(path)["groups"] == []
    fields = daw("describe", "project")["fields"]
    assert fields["tracks[].group"] == "id or null, default null"
    assert fields["groups[].solo"] == "true|false, default false"
    assert "drum bus" in daw("describe", "project")["semantics"]["groups"]
    assert "soloed group" in daw("describe", "effects")["semantics"]["groups"]


def test_a_track_added_in_a_group_from_the_command_line_takes_its_color(mix):
    path, _ = mix
    daw("group", "add", path, "drums", "--tracks", "snare,kick")
    daw("set", path, "groups.drums.color", "white")
    daw("track", "add", path, "clap", "--group", "drums", "--index", "1")
    daw("track", "add", path, "hat", "--group", "drums", "--index", "1", "--color", "red")
    tracks = {t["id"]: t for t in load(path)["tracks"]}
    assert (tracks["clap"]["color"], tracks["clap"]["group"]) == ("white", "drums")
    assert tracks["hat"]["color"] == "red"


def test_a_groups_color_is_applied_to_its_tracks_from_the_command_line(mix):
    path, _ = mix
    daw("group", "add", path, "drums", "--tracks", "snare,kick")
    daw("set", path, "groups.drums.color", "white")
    daw("set", path, "tracks.kick.color", "red")
    daw("group", "color-tracks", path, "drums")
    tracks = {t["id"]: t for t in load(path)["tracks"]}
    assert tracks["snare"]["color"] == tracks["kick"]["color"] == "white"
