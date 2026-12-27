"""Filter, eq and its dynamic bands, compressor, de-esser, gate, limiter and clipper, tested with generated audio.

An effect chain is run on its own by rendering a song that plays the test signal
once on a track with those effects; the track's stem is the chain's output.
"""

import numpy as np
import pytest
import soundfile as sf
import yaml
from agent_daw.model import load, save, validate
from agent_daw.perception import listen, oversampled_peak
from helpers import SR, cli, daw, drum_track, level_db, render, run_chain, stem, tone


def highpass(cutoff, slope=12, **kw):
    return {
        "type": "filter",
        "mode": "highpass",
        "cutoff_hz": cutoff,
        "slope_db_per_octave": slope,
        **kw,
    }


def lowpass(cutoff, slope=12, **kw):
    return {**highpass(cutoff, slope, **kw), "mode": "lowpass"}


@pytest.mark.parametrize("slope", [12, 24, 48])
def test_highpass_attenuates_below_cutoff(tmp_path, slope):
    spec = highpass(400, slope)
    low, high = tone(100), tone(4000)
    out_low, _ = run_chain(tmp_path / "low", [spec], low)
    out_high, _ = run_chain(tmp_path / "high", [spec], high)
    loss_low = level_db(out_low[SR // 2 :]) - level_db(low[SR // 2 :])
    loss_high = level_db(out_high[SR // 2 :]) - level_db(high[SR // 2 :])
    # Butterworth: two octaves below cutoff is attenuated about slope * 2 dB.
    assert loss_low < -2 * slope + 1
    assert abs(loss_high) < 0.1


@pytest.mark.parametrize("slope", [12, 24, 48])
def test_eq_pass_bands_cut_at_their_slope(tmp_path, slope):
    """A highpass band is the filter of its slope; its gain is ignored and its
    q lifts the corner; a lowpass band without gain_db loads."""

    def gain(name, spec, freq):
        out, _ = run_chain(tmp_path / name, [spec], tone(freq))
        return level_db(out[SR // 2 :]) - level_db(tone(freq))

    def eq(*bands):
        return {"type": "eq", "bands": list(bands)}

    low = {"shape": "highpass", "freq_hz": 400, "slope_db_per_octave": slope}
    assert gain("low", eq(low), 100) < -2 * slope + 1
    assert abs(gain("high", eq(low), 4000)) < 0.1
    assert abs(gain("corner", eq(low), 400) + 3) < 0.1
    # A pass band's gain changes nothing; its q is the resonance at the corner.
    with_gain, _ = run_chain(tmp_path / "with_gain", [eq({**low, "gain_db": 12})], tone(400))
    plain, _ = run_chain(tmp_path / "plain", [eq(low)], tone(400))
    assert np.array_equal(with_gain, plain)
    # A tone at the corner, quiet enough not to clip, comes through 9 dB
    # above the flat band's: q 2 over the Butterworth's 1/√2.
    def corner(name, spec):
        out, _ = run_chain(tmp_path / name, [spec], tone(400, amp=0.1))
        return level_db(out[SR // 2 :])

    assert abs(corner("resonant", eq({**low, "q": 2})) - corner("resonant_flat", eq(low)) - 9.03) < 0.15
    cut = eq({"shape": "lowpass", "freq_hz": 1000, "slope_db_per_octave": slope})
    assert gain("lowpass", cut, 8000) < -2.5 * slope
    # The bands are written as they came: the gain only when given, the slope only when it counts.
    text = (tmp_path / "lowpass" / "song.yaml").read_text()
    assert "slope_db_per_octave: %d" % slope in text if slope != 12 else "slope_db_per_octave" not in text


def test_lowpass_and_eq_bands(tmp_path):
    def gain(name, spec, freq):
        out, _ = run_chain(tmp_path / name, [spec], tone(freq))
        return level_db(out[SR // 2 :]) - level_db(tone(freq))

    assert gain("lp", lowpass(1000, 24), 8000) < -60
    bell = {
        "type": "eq",
        "bands": [{"shape": "bell", "freq_hz": 1000, "gain_db": 6, "q": 1}],
    }
    assert abs(gain("bell", bell, 1000) - 6) < 0.05
    assert abs(gain("far", bell, 60)) < 0.2
    shelves = {
        "type": "eq",
        "bands": [
            {"shape": "low_shelf", "freq_hz": 200, "gain_db": -9},
            {"shape": "high_shelf", "freq_hz": 5000, "gain_db": 4},
        ],
    }
    assert abs(gain("low", shelves, 40) + 9) < 0.3
    assert abs(gain("high", shelves, 15000) - 4) < 0.3


def test_eq_output_gain_follows_its_bands(tmp_path):
    """An equalizer's output_db is a gain after its bands, moved by a lane
    as effects.REF.output_db; at 0 it is left out and changes nothing."""
    bands = [{"shape": "low_shelf", "freq_hz": 200, "gain_db": 6}]
    x = tone(100, amp=0.25)
    plain, _ = run_chain(tmp_path / "plain", [{"type": "eq", "bands": bands}], x)
    down, _ = run_chain(tmp_path / "down", [{"type": "eq", "output_db": -6, "bands": bands}], x)
    assert np.allclose(down, plain * 10 ** (-6 / 20), atol=1e-7)
    zero, _ = run_chain(tmp_path / "zero", [{"type": "eq", "output_db": 0, "bands": bands}], x)
    assert np.array_equal(zero, plain)
    assert "output_db" not in (tmp_path / "zero" / "song.yaml").read_text()
    assert "output_db: -6" in (tmp_path / "down" / "song.yaml").read_text()
    # A lane at -6 is the field at -6.
    lane, _ = run_chain(tmp_path / "lane", [{"type": "eq", "bands": bands}], x, automation={0: {"output_db": [(0, -6)]}})
    assert np.allclose(lane, down, atol=1e-7)


def test_compressor_static_curve_and_report(tmp_path):
    spec = {
        "type": "compressor",
        "threshold_db": -20,
        "ratio": 4,
        "knee_db": 0,
        "attack_ms": 1,
        "release_ms": 200,
    }
    y, report = run_chain(tmp_path / "a", [spec], tone(1000, 2, amp=0.5))
    peak = 20 * np.log10(np.max(abs(y[SR:])))
    # -6.02 dBFS in, 14 dB over the threshold at 4:1 leaves 3.5 dB over.
    assert abs(peak - (-20 + (20 * np.log10(0.5) + 20) / 4)) < 0.3
    assert report[0]["type"] == "compressor"
    assert abs(report[0]["max_gain_reduction_db"] - 10.5) < 0.3
    assert report[0]["fraction_over_1db_reduction"] > 0.95


def test_compressor_mix_blends_the_input_back(tmp_path):
    """mix_percent sums the compressed signal, makeup included, with the input:
    parallel compression in one device, moved by a lane as effects.REF.mix_percent.
    At 100 it is left out and changes nothing."""
    spec = {"type": "compressor", "threshold_db": -20, "ratio": 4, "knee_db": 0, "attack_ms": 1, "release_ms": 200, "makeup_db": 3}
    x = tone(1000, 2, amp=0.5)
    full, _ = run_chain(tmp_path / "full", [spec], x)
    same, _ = run_chain(tmp_path / "same", [{**spec, "mix_percent": 100}], x)
    assert np.array_equal(same, full)
    assert "mix_percent" not in (tmp_path / "same" / "song.yaml").read_text()
    half, report = run_chain(tmp_path / "half", [{**spec, "mix_percent": 50}], x)
    assert np.allclose(half, 0.5 * x + 0.5 * full, atol=1e-6)
    # The detector works the same whatever the mix.
    assert abs(report[0]["max_gain_reduction_db"] - 10.5) < 0.3
    dry, _ = run_chain(tmp_path / "dry", [{**spec, "mix_percent": 0}], x)
    assert np.array_equal(dry, x.astype(np.float32))
    lane, _ = run_chain(tmp_path / "lane", [spec], x, automation={0: {"mix_percent": [(0, 50)]}})
    assert np.allclose(lane, half, atol=1e-7)


def test_compressor_detector_highpass(tmp_path):
    """detector_highpass_hz filters what the detector hears, not the audio: a
    low sine over the threshold is left alone through it."""
    spec = {"type": "compressor", "threshold_db": -20, "ratio": 4, "knee_db": 0}
    x = tone(40, 2, amp=0.5)
    _, plain = run_chain(tmp_path / "plain", [spec], x)
    assert plain[0]["max_gain_reduction_db"] > 9
    y, filtered = run_chain(tmp_path / "filtered", [{**spec, "detector_highpass_hz": 200}], x)
    assert filtered[0]["max_gain_reduction_db"] < 0.1
    assert np.array_equal(y, x.astype(np.float32))
    assert "detector_highpass_hz: 200" in (tmp_path / "filtered" / "song.yaml").read_text()
    with pytest.raises(ValueError, match="detector_highpass_hz"):
        run_chain(tmp_path / "low", [{**spec, "detector_highpass_hz": 10}], x)


def test_compressor_below_threshold_is_transparent(tmp_path):
    spec = {"type": "compressor", "threshold_db": -6, "knee_db": 0}
    x = tone(220, amp=0.25)
    y, _ = run_chain(tmp_path / "a", [spec], x)
    assert np.array_equal(y, x.astype(np.float32))


def tone_db(y, freq):
    """The amplitude of the tone at `freq` in the second half of `y`, in dB."""
    half = y[len(y) // 2 :, 0]
    w = 2 * np.pi * freq * np.arange(len(half)) / SR
    return 20 * np.log10(2 * abs(np.sum(half * np.exp(-1j * w))) / len(half))


def test_de_esser_turns_the_top_down(tmp_path):
    """A de-esser hears the signal over frequency_hz and holds it at the
    threshold, by range_db at most: split, in the top alone, as a shelf;
    wide, in all of it. Its report and daw listen say what it took off."""
    voice = tone(300, 2, amp=0.5) + tone(13337, 2, amp=10 ** (-18 / 20))
    spec = {"type": "de_esser", "id": "ess", "frequency_hz": 5000, "threshold_db": -30, "range_db": 24}
    split, report = run_chain(tmp_path / "split", [spec], voice)
    assert report[0]["type"] == "de_esser"
    assert report[0]["max_gain_reduction_db"] == pytest.approx(12, abs=0.3)
    assert tone_db(split, 13337) - tone_db(voice, 13337) == pytest.approx(-12, abs=0.6)
    assert abs(tone_db(split, 300) - tone_db(voice, 300)) < 0.05
    assert "mode" not in (tmp_path / "split" / "song.yaml").read_text()
    wide, _ = run_chain(tmp_path / "wide", [{**spec, "mode": "wide"}], voice)
    assert tone_db(wide, 300) - tone_db(voice, 300) == pytest.approx(-12, abs=0.6)
    six, _ = run_chain(tmp_path / "six", [{**spec, "range_db": 6}], voice)
    assert tone_db(six, 13337) - tone_db(voice, 13337) == pytest.approx(-6, abs=0.3)
    # Under the threshold it passes bit-identical.
    quiet, _ = run_chain(tmp_path / "quiet", [{**spec, "threshold_db": -12}], voice)
    assert np.array_equal(quiet, voice.astype(np.float32))
    # The threshold is a lane.
    lane, _ = run_chain(tmp_path / "lane", [{**spec, "threshold_db": 0}], voice, automation={0: {"threshold_db": [(0, -30)]}})
    assert np.allclose(lane, split, atol=1e-7)
    # Listening, it plays what its detector hears: the low tone is gone.
    heard, _ = run_chain(tmp_path / "heard", [{**spec, "listen": True}], voice)
    assert tone_db(heard, 300) < tone_db(voice, 300) - 80
    (device,) = listen(tmp_path / "split" / "out", images=False)["effects"]["tracks"]["chain"]
    assert (device["path"], device["type"]) == ("tracks.chain.effects.ess", "de_esser")
    assert device["max_gain_reduction_db"] == pytest.approx(12, abs=0.3)
    with pytest.raises(ValueError, match="mode"):
        run_chain(tmp_path / "bad", [{**spec, "mode": "both"}], voice)


def test_gate_turns_down_what_stays_under_its_threshold(tmp_path):
    """A gate opens on what reaches threshold_db, holds, and turns the rest
    down by range_db; a sidechain's key opens it on a signal that never
    reaches the threshold. Its report and daw listen say what it took off."""
    # A hit at -6 dB for a quarter of a second, then bleed at -60 dB.
    x = np.concatenate([tone(997, 0.25, amp=0.5), tone(997, 0.75, amp=0.001)])
    spec = {"type": "gate", "id": "g", "threshold_db": -30, "range_db": 40, "hold_ms": 20, "release_ms": 100}
    y, report = run_chain(tmp_path / "gate", [spec], x)
    assert report[0]["type"] == "gate"
    assert report[0]["max_gain_reduction_db"] == pytest.approx(40, abs=1e-6)
    # Open after its attack of half a millisecond, the hit passes bit-identical.
    hit = SR // 4
    assert np.array_equal(y[100:hit], x[100:hit].astype(np.float32))
    # The bleed comes out 40 dB down once it has held and closed.
    assert tone_db(y, 997) - tone_db(x, 997) == pytest.approx(-40, abs=0.05)
    assert "range_db" not in (tmp_path / "gate" / "song.yaml").read_text()
    # A key at -6 dB opens it on a signal at -50 dB.
    quiet = tone(997, 1.0, amp=0.003)
    keyed, _ = run_chain(tmp_path / "keyed", [{**spec, "sidechain": "hat"}], quiet, keys={"hat": x})
    assert np.array_equal(keyed[100:hit], quiet[100:hit].astype(np.float32))
    assert tone_db(keyed, 997) - tone_db(quiet, 997) == pytest.approx(-40, abs=0.05)
    # The threshold is a lane.
    lane, _ = run_chain(tmp_path / "lane", [{**spec, "threshold_db": 0}], x, automation={0: {"threshold_db": [(0, -30)]}})
    assert np.array_equal(lane, y)
    (device,) = listen(tmp_path / "keyed" / "out", images=False)["effects"]["tracks"]["chain"]
    assert (device["path"], device["type"], device["keyed_by"]) == ("tracks.chain.effects.g", "gate", "hat")
    assert device["max_gain_reduction_db"] == pytest.approx(40, abs=1e-6)


def test_a_dynamic_eq_band_moves_while_it_is_over_its_threshold(tmp_path):
    """A bell with dynamic_db holds what it hears of its frequency at
    threshold_db, by dynamic_db at most, and leaves what it does not hear;
    the eq's sidechain moves it on a key. The report and daw listen say how
    far it moved; a static eq is not listed."""
    # A tone at the bell's frequency, 4 dB over its threshold.
    x = tone(1000, 1.0, amp=0.1)
    bell = {"shape": "bell", "freq_hz": 1000, "q": 1, "dynamic_db": -6, "threshold_db": -24}
    spec = {"type": "eq", "id": "tame", "bands": [{"shape": "highpass", "freq_hz": 30}, bell]}
    y, report = run_chain(tmp_path / "eq", [spec], x)
    assert report[0]["type"] == "eq"
    assert report[0]["max_gain_reduction_db"] == pytest.approx(4, abs=0.2)
    assert tone_db(y, 1000) - tone_db(x, 1000) == pytest.approx(-4, abs=0.2)
    # A tone at 150 Hz, which the bell hears 16 dB down, passes as it was.
    low = tone(150, 1.0, amp=0.1)
    kept, _ = run_chain(tmp_path / "low", [spec], low)
    assert abs(tone_db(kept, 150) - tone_db(low, 150)) < 0.05
    written = yaml.safe_load((tmp_path / "eq" / "song.yaml").read_text())["tracks"][0]["effects"][0]
    assert not {"attack_ms", "release_ms", "sidechain"} & set(written)
    # Keyed by a loud tone, it moves its whole range on a quiet one.
    quiet = tone(1000, 1.0, amp=0.01)
    keyed, _ = run_chain(tmp_path / "keyed", [{**spec, "sidechain": "kick"}], quiet, keys={"kick": tone(1000, 1.0, amp=0.5)})
    assert tone_db(keyed, 1000) - tone_db(quiet, 1000) == pytest.approx(-6, abs=0.1)
    # The band's threshold is a lane.
    lane, _ = run_chain(tmp_path / "lane", [{**spec, "bands": [spec["bands"][0], {**bell, "threshold_db": 0}]}], x,
                        automation={0: {"bands.1.threshold_db": [(0, -24)]}})
    assert np.allclose(lane, y, atol=1e-6)
    (device,) = listen(tmp_path / "keyed" / "out", images=False)["effects"]["tracks"]["chain"]
    assert (device["path"], device["type"], device["keyed_by"]) == ("tracks.chain.effects.tame", "eq", "kick")
    # A static eq is not one of the devices that take something off.
    _, still = run_chain(tmp_path / "still", [{"type": "eq", "bands": [{"shape": "bell", "freq_hz": 1000, "gain_db": -3}]}], x)
    assert "max_gain_reduction_db" not in still[0]
    assert listen(tmp_path / "still" / "out", images=False)["effects"]["tracks"] == {}
    # A pass band has no gain to move: its dynamic_db is kept and ignored, so
    # a dynamic bell turned into a highpass is a static highpass.
    passed, kept = run_chain(tmp_path / "pass", [{"type": "eq", "bands": [{**bell, "shape": "highpass", "freq_hz": 30}]}], x)
    plain, _ = run_chain(tmp_path / "plain", [{"type": "eq", "bands": [{"shape": "highpass", "freq_hz": 30, "q": 1}]}], x)
    assert np.array_equal(passed, plain)
    assert "max_gain_reduction_db" not in kept[0]
    assert listen(tmp_path / "pass" / "out", images=False)["effects"]["tracks"] == {}


def test_limiter_ceiling_latency_and_transparency(tmp_path):
    spec = {"type": "limiter", "ceiling_db": -1}
    x = tone(100, amp=2.0)
    x[SR // 2 : SR // 2 + 10] *= 3  # a sharp transient over a loud tone
    y, report = run_chain(tmp_path / "loud", [spec], x)
    assert len(y) == len(x)
    assert 20 * np.log10(np.max(abs(y))) <= -1 + 1e-6
    # The 3 ms look-ahead is 144 frames; 6.02 dBFS is held 7.02 dB down.
    assert report[0]["latency_frames"] == 144
    assert report[0]["max_gain_reduction_db"] == pytest.approx(7.02, abs=0.01)
    quiet = tone(100, amp=0.3)
    # Below the ceiling, the look-ahead delay is compensated exactly.
    y, _ = run_chain(tmp_path / "quiet", [spec], quiet)
    assert np.array_equal(y, quiet.astype(np.float32))


def true_peak_db(y):
    """The level between the samples as a render's report estimates it."""
    return 20 * np.log10(max(oversampled_peak(np.ascontiguousarray(y[:, c], dtype=float)) for c in range(2)))


def test_limiter_on_a_true_peak_holds_the_level_between_the_samples(tmp_path):
    # A tone at a quarter of the rate whose samples lie at 0.707 of its
    # crests, swelling to 6 dB over full scale and dying away.
    t = np.arange(SR)
    crest = 2 * np.sin(np.pi * t / SR) ** 2 * np.sin(np.pi * (t / 2 + 0.25))
    x = np.column_stack([crest, crest])
    plain, _ = run_chain(tmp_path / "plain", [{"type": "limiter", "ceiling_db": -1}], x)
    assert 20 * np.log10(np.max(abs(plain))) <= -1 + 1e-6
    assert true_peak_db(plain) > 1.9
    # On a true peak it is the crests that are held, 0.01 dB under the
    # ceiling, and the samples lie 3 dB under them.
    spec = {"type": "limiter", "ceiling_db": -1, "true_peak": True}
    held, report = run_chain(tmp_path / "held", [spec], x)
    assert -1.02 < true_peak_db(held) <= -1
    assert 20 * np.log10(np.max(abs(held))) == pytest.approx(-4.02, abs=0.03)
    # It is 19 frames later than its look-ahead, which is made up for.
    assert report[0]["latency_frames"] == 163
    assert report[0]["max_gain_reduction_db"] == pytest.approx(7.03, abs=0.03)
    quiet = tone(100, amp=0.3)
    y, _ = run_chain(tmp_path / "quiet", [spec], quiet)
    assert np.array_equal(y, quiet.astype(np.float32))
    # Noise 12 dB over the ceiling, which keeps the gain moving.
    rng = np.random.default_rng(5)
    noise = rng.uniform(-4, 4, (SR, 2)) * np.sin(np.pi * t / SR)[:, None]
    for name, lookahead in [("short", 1), ("long", 3)]:
        y, _ = run_chain(tmp_path / name, [{**spec, "lookahead_ms": lookahead}], noise)
        assert true_peak_db(y) <= -1
    y, _ = run_chain(tmp_path / "samples", [{"type": "limiter", "ceiling_db": -1}], noise)
    assert true_peak_db(y) > 0


def test_master_limiter_on_a_true_peak_holds_the_reports_estimate(beat, tmp_path):
    path, data = beat
    data["session"]["master_gain_db"] = 12
    data["master"] = {"effects": [{"type": "limiter", "ceiling_db": -1}]}
    save(data, path)
    plain = render(path, tmp_path / "plain")
    assert plain["mix"]["peak_dbfs"] <= -1 + 1e-4
    assert plain["mix"]["estimated_true_peak_dbtp"] > -1
    assert daw("set", path, "master.effects.0.true_peak", "true")["changed"]
    a = render(path, tmp_path / "held", 127)
    b = render(path, tmp_path / "held-b", 4096)
    assert a["audio_sha256"] == b["audio_sha256"]
    assert -1.02 < a["mix"]["estimated_true_peak_dbtp"] <= -1
    assert a["master_effects"][0]["latency_frames"] == 163
    assert a["master_effects"][0]["max_gain_reduction_db"] >= plain["master_effects"][0]["max_gain_reduction_db"]
    # daw listen and daw export read the same estimate from the file.
    assert daw("listen", tmp_path / "held", "--no-images")["mix"]["estimated_true_peak_dbtp"] == pytest.approx(
        a["mix"]["estimated_true_peak_dbtp"], abs=1e-3
    )
    assert "true_peak: true" in path.read_text()


def test_clipper_ceiling_knee_oversampling_and_transparency(tmp_path):
    ceiling = 10 ** (-1 / 20)
    x = tone(100, amp=2.0)
    hard = {"type": "clipper", "ceiling_db": -1, "oversample": 1}
    y, report = run_chain(tmp_path / "hard", [hard], x)
    # Each sample over the ceiling is the ceiling, and the rest as they came.
    assert np.allclose(y, np.clip(x, -ceiling, ceiling), atol=1e-7)
    # What it took off each sample: 6.02 dBFS is cut 7.02 dB, and a sine of
    # twice full scale is 1 dB over this ceiling, at full scale, for two thirds of the time.
    taken = np.maximum(20 * np.log10(np.maximum(abs(x[:, 0]), 1e-9) / ceiling), 0)
    assert report == [
        {
            "type": "clipper",
            "latency_frames": 0,
            "max_gain_reduction_db": pytest.approx(7.02, abs=0.01),
            "mean_gain_reduction_db": pytest.approx(taken.mean(), abs=0.001),
            "fraction_over_1db_reduction": pytest.approx(2 / 3, abs=0.001),
        }
    ]
    # The drive is a gain into the ceiling.
    driven, _ = run_chain(tmp_path / "driven", [hard | {"drive_db": 12}], x / 10 ** (12 / 20))
    assert np.allclose(driven, y, atol=1e-6)
    # With a knee the curve leaves the line 6 dB under the ceiling and bends towards it.
    soft, _ = run_chain(tmp_path / "soft", [hard | {"knee_db": 6}], x)
    start = ceiling * 10 ** (-6 / 20)
    over = np.maximum(abs(x) - start, 0)
    bent = np.sign(x) * np.where(abs(x) <= start, abs(x), start + (ceiling - start) * np.tanh(over / (ceiling - start)))
    assert np.allclose(soft, bent, atol=1e-6)
    # Oversampled, which it is unless told otherwise, it is 16 frames late,
    # holds the ceiling all the same and renders alike in any block size.
    spec = {"type": "clipper", "ceiling_db": -1}
    y, report = run_chain(tmp_path / "over", [spec], x, block_size=127)
    assert report[0]["latency_frames"] == 16 and report[0]["max_gain_reduction_db"] == pytest.approx(7.02, abs=0.01)
    assert np.max(abs(y)) <= np.float32(ceiling) and np.max(abs(y)) > 0.99 * ceiling
    assert np.array_equal(y, run_chain(tmp_path / "over-b", [spec], x, block_size=4096)[0])
    # Under the ceiling the signal is the signal, its latency made up for.
    quiet = tone(100, amp=0.3)
    y, report = run_chain(tmp_path / "quiet", [spec], quiet)
    assert np.array_equal(y, quiet.astype(np.float32))
    assert report[0]["max_gain_reduction_db"] == 0
    # A lane moves the ceiling: the second half is held 6 dB lower.
    y, _ = run_chain(tmp_path / "lane", [hard], x, {0: {"ceiling_db": [(0, -1), (1, -1, "hold"), (1, -7)]}})
    assert np.max(abs(y[: SR // 2])) == pytest.approx(ceiling, abs=1e-6)
    assert np.max(abs(y[SR // 2 :])) == pytest.approx(10 ** (-7 / 20), abs=1e-6)


def test_master_clipper_allows_hot_mix(beat, tmp_path):
    path, data = beat
    data["session"]["master_gain_db"] = 12
    data["master"] = {"effects": [{"type": "clipper", "ceiling_db": -1}]}
    save(data, path)
    report = render(path, tmp_path / "clipped")
    assert report["mix"]["peak_dbfs"] <= -1 + 1e-4
    assert report["master_effects"][0]["max_gain_reduction_db"] > 3
    # What follows a clipper is not held: the refusal names it.
    data["master"]["effects"].append({"type": "utility", "gain_db": 6})
    save(data, path)
    with pytest.raises(ValueError, match="what follows the master clipper"):
        render(path, tmp_path / "hot")


def test_chain_block_partition_invariance(tmp_path):
    specs = [
        highpass(80, 24),
        {"type": "eq", "bands": [{"shape": "bell", "freq_hz": 300, "gain_db": -4}]},
        {"type": "limiter", "ceiling_db": -3, "lookahead_ms": 2},
        {"type": "compressor", "threshold_db": -18, "sidechain": "kick"},
        {"type": "clipper", "ceiling_db": -5, "knee_db": 3, "drive_db": 2},
        {"type": "limiter", "ceiling_db": -6},
    ]
    rng = np.random.default_rng(3)
    x = rng.normal(0, 0.5, (SR, 2))
    keys = {"kick": rng.normal(0, 0.5, (SR, 2))}
    a, b, c = (
        run_chain(tmp_path / str(size), specs, x, keys=keys, block_size=size)[0]
        for size in (127, 4096, SR * 2)
    )
    assert np.array_equal(a, b) and np.array_equal(b, c)


def test_bypass_is_identity(tmp_path):
    x = tone(300)
    y, report = run_chain(tmp_path / "a", [lowpass(100, bypass=True)], x)
    assert np.array_equal(y, x.astype(np.float32))
    assert report == [{"type": "filter", "bypass": True}]


def test_utility_moves_the_channels(tmp_path):
    t = np.arange(SR) / SR
    bass = 0.4 * np.sin(2 * np.pi * 60 * t)
    high = 0.3 * np.sin(2 * np.pi * 2000 * t)
    x = np.column_stack([bass + high, bass])
    rest, report = run_chain(tmp_path / "rest", [{"type": "utility"}], x)
    assert np.array_equal(rest, x.astype(np.float32))
    assert report == [{"type": "utility", "latency_frames": 0}]
    quiet, _ = run_chain(tmp_path / "quiet", [{"type": "utility", "gain_db": -6}], x)
    assert abs(level_db(quiet) - level_db(x) + 6) < 0.01
    mono, _ = run_chain(tmp_path / "mono", [{"type": "utility", "mono": True}], x)
    assert np.allclose(mono[:, 0], mono[:, 1]) and np.allclose(mono[:, 0], x.mean(axis=1), atol=1e-6)
    flipped, _ = run_chain(tmp_path / "flipped", [{"type": "utility", "invert": "left"}], x)
    assert np.allclose(flipped[:, 0], -x[:, 0], atol=1e-6) and np.allclose(flipped[:, 1], x[:, 1], atol=1e-6)
    # Below 200 Hz the bass is in both channels alike; the 2 kHz tone stays on the left.
    below, _ = run_chain(tmp_path / "below", [{"type": "utility", "mono_below_hz": 200}], x)
    tail = below[SR // 2 :]
    assert np.allclose(np.sqrt(np.mean(tail**2, axis=0)), [0.3 / np.sqrt(2) * np.sqrt(1 + (0.4 / 0.3) ** 2), 0.4 / np.sqrt(2)], atol=0.01)
    difference = tail[:, 0] - tail[:, 1]
    assert abs(np.sqrt(np.mean(difference**2)) - 0.3 / np.sqrt(2)) < 0.005, "the difference is the high tone alone"
    assert abs(np.corrcoef(difference, bass[SR // 2 :])[0, 1]) < 0.02, "no bass is left in it"


@pytest.fixture
def beat(tmp_path):
    t = np.arange(SR // 4) / SR
    kick = 0.9 * np.sin(2 * np.pi * 55 * t) * np.exp(-t * 18)
    sf.write(tmp_path / "kick.wav", kick, SR, subtype="FLOAT")
    sf.write(tmp_path / "bass.wav", tone(110, 4, 0.4)[:, 0], SR, subtype="FLOAT")
    data = {
        "session": {"tempo": 120, "length_beats": 8, "master_gain_db": 0},
        "samples": {"kick": {"path": "kick.wav"}, "bass": {"path": "bass.wav"}},
        "tracks": [
            drum_track("bass", "b", "bass", 8, [0], loop_beats=4)
            | {
                "effects": [
                    {"type": "filter", "mode": "highpass", "cutoff_hz": 40},
                    {
                        "type": "compressor",
                        "threshold_db": -30,
                        "ratio": 8,
                        "attack_ms": 1,
                        "release_ms": 150,
                        "sidechain": "kick",
                    },
                ],
            },
            drum_track("kick", "k", "kick", 8, [0, 1, 2, 3], loop_beats=4),
        ],
    }
    path = tmp_path / "song.yaml"
    save(data, path)
    return path, data


def test_sidechain_ducks_bass_under_kick(beat, tmp_path):
    path, data = beat
    report = render(path, tmp_path / "duck")
    bass = stem(tmp_path / "duck", "bass")
    beat_frames = SR // 2
    # Just after each kick versus just before the next one, over the held note.
    after = level_db(bass[beat_frames + 1000 : beat_frames + 3000])
    before = level_db(bass[2 * beat_frames - 3000 : 2 * beat_frames - 1000])
    assert after < before - 6
    effects = report["tracks"]["bass"]["effects"]
    assert effects[0] == {"type": "filter", "latency_frames": 0}
    assert effects[1]["max_gain_reduction_db"] > 6
    assert report["stems_sum_to_mix"] is True
    assert list(report["tracks"]) == [
        "bass",
        "kick",
    ]  # document order, not render order
    mix = sf.read(tmp_path / "duck/mix.wav", always_2d=True)[0]
    assert (
        np.max(
            abs(mix - stem(tmp_path / "duck", "bass") - stem(tmp_path / "duck", "kick"))
        )
        < 2e-7
    )


def test_sidechain_key_is_pre_fader_and_previews_match(beat, tmp_path):
    path, data = beat
    render(path, tmp_path / "full")
    data["tracks"][1].update(mute=True, gain_db=-40)
    save(data, path)
    render(path, tmp_path / "muted")
    assert np.array_equal(
        stem(tmp_path / "full", "bass"), stem(tmp_path / "muted", "bass")
    )
    preview = render(path, tmp_path / "preview", track_id="bass")
    assert list(preview["tracks"]) == ["bass"]
    assert np.array_equal(
        stem(tmp_path / "preview", "bass"), stem(tmp_path / "full", "bass")
    )


def test_master_limiter_allows_hot_mix(beat, tmp_path):
    path, data = beat
    data["session"]["master_gain_db"] = 12
    save(data, path)
    with pytest.raises(ValueError, match="master --type limiter"):
        render(path, tmp_path / "hot")
    data["master"] = {"effects": [{"type": "limiter", "ceiling_db": -1}]}
    save(data, path)
    a = render(path, tmp_path / "limited", 127)
    b = render(path, tmp_path / "limited-b", 4096)
    assert a["audio_sha256"] == b["audio_sha256"]
    assert a["mix"]["peak_dbfs"] <= -1 + 1e-4
    assert a["stems_sum_to_mix"] is False
    assert a["master_effects"][0]["max_gain_reduction_db"] > 3
    # Stems remain the pre-master bus and are not limited.
    total = stem(tmp_path / "limited", "bass") + stem(tmp_path / "limited", "kick")
    assert np.max(abs(total)) > 1


@pytest.mark.parametrize(
    "change, message",
    [
        (
            lambda d: d["tracks"][0]["effects"][1].update(sidechain="nope"),
            "unknown sidechain",
        ),
        (lambda d: d["tracks"][0]["effects"][1].update(sidechain="bass"), "itself"),
        (
            lambda d: d["tracks"][1].update(
                effects=[
                    {"type": "compressor", "threshold_db": -10, "sidechain": "bass"}
                ]
            ),
            "cycle",
        ),
        (
            lambda d: d.update(
                master={
                    "effects": [
                        {"type": "compressor", "threshold_db": -10, "sidechain": "kick"}
                    ]
                }
            ),
            "Master compressor",
        ),
        (
            lambda d: d.update(master={"effects": [{"type": "gate", "sidechain": "kick"}]}),
            "Master gate",
        ),
        (
            lambda d: d["tracks"][1].update(effects=[{"type": "gate", "sidechain": "bass"}]),
            "cycle",
        ),
        (
            lambda d: d["tracks"][1].update(
                effects=[{"type": "gate", "detector_highpass_hz": 2000, "detector_lowpass_hz": 500}]
            ),
            "must be under its detector_lowpass_hz",
        ),
        (lambda d: d["tracks"][0]["effects"][0].update(cutoff_hz=30000), "cutoff_hz"),
        (lambda d: d["tracks"][0]["effects"][0].update(type="flanger"), "type"),
        (
            lambda d: d["tracks"][0]["effects"][0].update(slope_db_per_octave=18),
            "slope",
        ),
        (
            lambda d: d.update(
                master={"effects": [{"type": "limiter", "ceiling_db": 0}]}
            ),
            "ceiling",
        ),
    ],
)
def test_effect_validation(beat, change, message):
    path, data = beat
    change(data)
    with pytest.raises(ValueError, match=message):
        validate(data)


def test_effects_round_trip_and_cli(beat, tmp_path):
    path, data = beat
    data["master"] = {"effects": [{"type": "limiter"}]}
    save(data, path)
    text = path.read_text()
    save(load(path), path)
    assert path.read_text() == text
    assert "type: limiter" in text
    code, described = cli("describe", "effects", "--schema")
    assert code == 0, described
    assert set(described["schema"]) >= {"filter", "eq", "compressor", "limiter"}
    code, inspected = cli("inspect", path)
    bass = next(t for t in inspected["tracks"] if t["id"] == "bass")
    assert bass["effects"] == ["filter", "compressor"]
    assert bass["sidechain"] == ["kick"]
    assert inspected["master_effects"] == ["limiter"]


def test_an_analyzer_changes_nothing(tmp_path):
    """An analyzer's output is its input, bit for bit, with no latency; it
    is refused inside a Synth's patch."""
    t = np.arange(SR) / SR
    x = np.column_stack([0.4 * np.sin(2 * np.pi * 60 * t), 0.3 * np.sin(2 * np.pi * 2000 * t)])
    out, report = run_chain(tmp_path / "watched", [{"type": "analyzer", "id": "meter"}, {"type": "limiter"}, {"type": "analyzer"}], x)
    plain, _ = run_chain(tmp_path / "plain", [{"type": "limiter"}], x)
    assert np.array_equal(out, plain)
    assert report[0] == {"type": "analyzer", "id": "meter", "latency_frames": 0}
    assert report[2] == {"type": "analyzer", "latency_frames": 0}
    song = daw("init", tmp_path / "song")["project"]
    daw("synth", "add", song, "keys")
    with pytest.raises(ValueError, match="not offered inside a patch"):
        daw("effect", "add", song, "tracks.keys.instrument.synth", "--type", "analyzer")
    daw("effect", "add", song, "tracks.keys", "--type", "analyzer")
    assert [e["type"] for e in load(song)["tracks"][0]["effects"]] == ["analyzer"]


def test_modulation_moves_on_the_beat_and_sweeps(tmp_path):
    """A tremolo in beats is loudest on each beat and silent between at full
    depth, a lane moves its depth, and a phaser and a flanger held still cut
    the notches their stages and delay put in a noise; past their ranges they
    are refused."""
    x = tone(997, 2.0)
    beat = SR // 2

    def level(y, at):
        return np.sqrt(np.mean(y[at - 240 : at + 240, 0] ** 2))

    spec = {"type": "tremolo", "rate_beats": 1, "depth_percent": 100}
    y, report = run_chain(tmp_path / "tremolo", [spec], x)
    assert report == [{"type": "tremolo", "latency_frames": 0}]
    for k in range(1, 4):
        assert level(y, k * beat) > 0.99 * level(x, k * beat)
        assert level(y, k * beat + beat // 2) < 0.01 * level(x, k * beat)
    # At 180 degrees the right side is loud where the left is silent.
    pan, _ = run_chain(tmp_path / "pan", [{**spec, "stereo_phase_degrees": 180}], x)
    assert np.sqrt(np.mean(pan[beat + beat // 2 - 240 : beat + beat // 2 + 240, 1] ** 2)) > 0.99 * level(x, beat)
    # Held at depth 0 by a lane for the first beat, then moved to 100.
    moved, _ = run_chain(tmp_path / "lane", [{**spec, "depth_percent": 0}], x, automation={0: {"depth_percent": [(0, 0, "hold"), (1, 100)]}})
    assert np.array_equal(moved[: beat - 1], x[: beat - 1].astype(np.float32))
    assert level(moved, 2 * beat + beat // 2) < 0.01 * level(x, beat)

    noise = np.random.default_rng(7).standard_normal((SR, 2)) * 0.1

    def notch_db(y, low, high):
        spectrum = np.abs(np.fft.rfft(y[SR // 4 :, 0])) ** 2
        hz = np.fft.rfftfreq(len(y) - SR // 4, 1 / SR)
        band = lambda f: spectrum[(hz > f * 0.97) & (hz < f * 1.03)].mean()
        return 10 * np.log10(band(low) / band(high))

    # Two stages held at 1 kHz null it; a delay of 1 ms nulls 500 Hz and
    # doubles 1 kHz.
    phased, _ = run_chain(tmp_path / "phaser", [{"type": "phaser", "low_hz": 1000, "high_hz": 1000, "stages": 2}], noise)
    assert notch_db(phased, 1000, 150) < -15
    flanged, _ = run_chain(tmp_path / "flanger", [{"type": "flanger", "delay_ms": 1, "depth_ms": 0, "feedback_percent": 0}], noise)
    assert notch_db(flanged, 500, 1000) < -15
    dry, _ = run_chain(tmp_path / "dry", [{"type": "flanger", "mix_percent": 0}, {"type": "phaser", "mix_percent": 0}], noise)
    assert np.array_equal(dry, noise.astype(np.float32))
    for bad, field in [({"type": "tremolo", "rate_beats": 0}, "rate_beats"), ({"type": "phaser", "stages": 3}, "stages"), ({"type": "flanger", "depth_ms": 11}, "depth_ms")]:
        with pytest.raises(ValueError, match=field):
            run_chain(tmp_path / f"bad-{field}", [bad], x)


def test_overdrive_distorts_darkens_and_mixes(tmp_path):
    """The curve adds odd harmonics, the tone takes the upper ones off, the
    output sets the top, a mix of 0 is the input, and a lane moves the drive."""
    x = tone(100, amp=0.5)

    def harmonic(y, k):
        spectrum = np.abs(np.fft.rfft(y[SR // 2 :, 0]))
        return spectrum[int(round(100 * k * (SR // 2) / SR))] / (SR // 4)

    # Driven, the top is at full scale through the open tone, and up to 2 dB over it
    # through a low one, which leaves the square's louder fundamental; a song trims
    # the output, as this does by 3 dB.
    open_, report = run_chain(tmp_path / "open", [{"type": "overdrive", "tone_hz": 20000, "output_db": -3}], x)
    assert report == [{"type": "overdrive", "latency_frames": 0}]
    assert harmonic(open_, 3) > 0.1 and harmonic(open_, 15) > 0.005 and harmonic(open_, 2) < 1e-4
    assert 0.98 * 10 ** (-3 / 20) < np.abs(open_).max() < 1.02 * 10 ** (-3 / 20)
    # The tone at 500 Hz takes the fifteenth harmonic by about 19 dB and leaves the third.
    dark, _ = run_chain(tmp_path / "dark", [{"type": "overdrive", "tone_hz": 500, "output_db": -3}], x)
    assert 1.0 * 10 ** (-3 / 20) < np.abs(dark).max() < 4 / np.pi * 10 ** (-3 / 20)
    assert 0.08 < harmonic(dark, 15) / harmonic(open_, 15) < 0.14
    assert harmonic(dark, 3) > harmonic(open_, 3) * 0.5
    # The output trims the result, and a mix of 0 passes the input through.
    quiet, _ = run_chain(tmp_path / "quiet", [{"type": "overdrive", "tone_hz": 20000, "output_db": -15}], x)
    assert abs(np.abs(quiet).max() - np.abs(open_).max() * 10 ** (-12 / 20)) < 0.01
    same, _ = run_chain(tmp_path / "same", [{"type": "overdrive", "mix_percent": 0}], x)
    assert np.array_equal(same, x.astype(np.float32))
    # A lane on the drive: clean in the first half, driven in the second.
    lane = {0: {"drive_db": [(0, 0, "hold"), (1, 48)]}}
    moved, _ = run_chain(tmp_path / "moved", [{"type": "overdrive", "tone_hz": 20000, "output_db": -3}], x, automation=lane)
    assert harmonic(moved, 3) > 0.1 and np.abs(moved[: SR // 4]).max() < 0.5 < np.abs(moved[3 * SR // 4 :]).max()
    # Past its ranges it is refused.
    with pytest.raises(ValueError, match="drive_db"):
        run_chain(tmp_path / "hot", [{"type": "overdrive", "drive_db": 61}], x)


def test_amp_drives_its_voicing_through_a_cabinet_late_by_its_latency(tmp_path):
    """The gain bends the signal through the voicing's stages, the cabinet takes
    the top off, the latency is made up for, a crossover keeps a bass's low end
    clean where a blend cancels it, and a lane moves the gain."""
    x = tone(110, amp=0.25)

    def share_over(y, hz):
        spectrum = np.abs(np.fft.rfft(y[SR // 2 :, 0])) ** 2
        cut = int(hz * (len(y) - SR // 2) / SR)
        return spectrum[cut:].sum() / spectrum.sum()

    def third(y, start=SR // 2, end=None):
        part = y[start:end, 0]
        spectrum = np.abs(np.fft.rfft(part))
        return spectrum[int(round(330 * len(part) / SR))] / spectrum[int(round(110 * len(part) / SR))]

    # Crunch through its own 4x12 unless told otherwise, 16 frames late. Driven, its
    # top is near full scale, so a song trims the output, as this does by 6 dB.
    amp = {"type": "amp", "output_db": -6}
    crunch, report = run_chain(tmp_path / "crunch", [amp], x)
    assert report == [{"type": "amp", "latency_frames": 16}]
    assert third(crunch) > 0.1
    # Without the cabinet the stages' fizz over 6 kHz is left; through it, it is
    # cut to a tenth or less.
    open_, _ = run_chain(tmp_path / "open", [amp | {"cabinet": "none"}], x)
    assert share_over(crunch, 6000) < share_over(open_, 6000) / 10
    # A mix of 0 is the input, its latency made up for; at 50 the dry half lines up
    # in time with the amp's, so the blend is the two halves summed.
    same, _ = run_chain(tmp_path / "same", [amp | {"mix_percent": 0}], x)
    assert np.array_equal(same, x.astype(np.float32))
    blend, _ = run_chain(tmp_path / "blend", [amp | {"mix_percent": 50}], x)
    assert np.allclose(blend, 0.5 * x + 0.5 * crunch, atol=1e-6)
    # A bass's low E: blended at 50 through the 8x10, the amp's highpasses turn
    # it round and the dry half cancels it; over a crossover at 100 Hz the dry
    # signal plays it, clean at its level.
    low = tone(41.2, seconds=2.0, amp=0.1)
    bass = {"type": "amp", "voicing": "bass", "gain_db": 6}

    def fundamental(y):
        part = y[SR:, 0]
        return np.abs(np.fft.rfft(part))[int(round(41.2 * len(part) / SR))]

    blended, _ = run_chain(tmp_path / "low-blend", [bass | {"mix_percent": 50}], low)
    split, _ = run_chain(tmp_path / "low-split", [bass | {"clean_below_hz": 100}], low)
    assert 20 * np.log10(fundamental(blended) / fundamental(low)) < -6
    assert abs(20 * np.log10(fundamental(split) / fundamental(low))) < 1
    # A lane on a clean amp's gain: clean in the first half, broken up in the second.
    lane = {0: {"gain_db": [(0, 0, "hold"), (1, 36)]}}
    moved, _ = run_chain(tmp_path / "moved", [amp | {"voicing": "clean", "gain_db": 0, "cabinet": "none"}], x, automation=lane)
    assert third(moved, SR // 8, 3 * SR // 8) < 0.03 < third(moved, 5 * SR // 8, 7 * SR // 8)
    # Past its ranges and choices it is refused.
    for bad, field in [({"gain_db": 61}, "gain_db"), ({"voicing": "metal"}, "voicing"), ({"cabinet": "3x12"}, "cabinet"), ({"treble_db": 13}, "treble_db"), ({"clean_below_hz": 501}, "clean_below_hz")]:
        with pytest.raises(ValueError, match=field):
            run_chain(tmp_path / f"bad-{field}", [amp | bad], x)


def test_exciter_adds_the_bands_harmonics_and_nothing_under_it(tmp_path):
    """The exciter adds harmonics of the band above its frequency, a share of
    the band whatever its level, nothing under the frequency and nothing of the
    band itself; under band below a bass gets its upper harmonics; the latency is
    made up for, mix scales what is added, and a lane moves it."""
    voice = tone(300, 2, amp=0.5) + tone(4000, 2, amp=0.1)
    excite = {"type": "exciter"}
    bright, report = run_chain(tmp_path / "bright", [excite], voice)
    assert report == [{"type": "exciter", "latency_frames": 16}]
    # Each note's own level is as it was; the 2nd of the note over 3 kHz is added,
    # and nothing of the note under it.
    for hz in [300, 4000]:
        assert abs(tone_db(bright, hz) - tone_db(voice, hz)) < 0.1
    assert tone_db(bright, 8000) > tone_db(voice, 4000) - 30
    assert tone_db(bright, 600) < -100
    # Quieter, the harmonics are as far under the note.
    quiet, _ = run_chain(tmp_path / "quiet", [excite], voice * 0.01)
    assert abs((tone_db(quiet, 8000) - tone_db(quiet, 4000)) - (tone_db(bright, 8000) - tone_db(bright, 4000))) < 0.2
    # mix scales what is added: at 0 it is the input, 16 frames late and made up for.
    same, _ = run_chain(tmp_path / "same", [excite | {"mix_percent": 0}], voice)
    assert np.array_equal(same, voice.astype(np.float32))
    half, _ = run_chain(tmp_path / "half", [excite | {"mix_percent": 25}], voice)
    assert abs((tone_db(bright, 8000) - tone_db(half, 8000)) - 20 * np.log10(2)) < 0.2
    # Even harmonics alone add no 3rd.
    even, _ = run_chain(tmp_path / "even", [excite | {"harmonics": "even", "drive_db": 24}], voice)
    assert tone_db(even, 12000) < tone_db(even, 8000) - 40
    # An 808 at 50 Hz under band below: its 3rd and 4th are added over 100 Hz.
    sub = tone(50, 2, amp=0.5)
    heard, _ = run_chain(tmp_path / "sub", [{"type": "exciter", "band": "below", "frequency_hz": 100, "mix_percent": 100}], sub)
    assert abs(tone_db(heard, 50) - tone_db(sub, 50)) < 0.1
    assert tone_db(heard, 150) > tone_db(sub, 50) - 25 and tone_db(heard, 200) > tone_db(sub, 50) - 30
    # A lane on the mix: nothing added in the first half, all of it in the second.
    lane = {0: {"mix_percent": [(0, 0, "hold"), (2, 100)]}}
    moved, _ = run_chain(tmp_path / "moved", [excite], voice, automation=lane)
    assert tone_db(moved, 8000) > tone_db(voice, 4000) - 30
    assert np.allclose(moved[SR // 8 : SR // 2], voice[SR // 8 : SR // 2], atol=1e-6)
    # Past its ranges and choices it is refused.
    for bad, field in [({"drive_db": 25}, "drive_db"), ({"band": "middle"}, "band"), ({"harmonics": "all"}, "harmonics"), ({"frequency_hz": 10}, "frequency_hz")]:
        with pytest.raises(ValueError, match=field):
            run_chain(tmp_path / f"bad-{field}", [excite | bad], voice)


def pitch_hz(y, start, end, near):
    """The frequency of the sine in `y` between `start` and `end` seconds, to
    a hundredth of a hertz, searched within 6% of `near`."""
    part = y[int(start * SR) : int(end * SR), 0]
    t = np.arange(len(part)) / SR
    grid = np.arange(near * 0.94, near * 1.06, 0.01)
    power = [abs(np.sum(part * np.exp(-2j * np.pi * f * t))) for f in grid]
    return grid[int(np.argmax(power))]


def cents(a, b):
    return 1200 * np.log2(a / b)


def test_pitch_correction_moves_a_voice_onto_the_notes_of_its_scale(tmp_path):
    """A pitch correction moves a voice's pitch onto the nearest note of its
    scale and makes up for its latency; silence passes as it came; speed_ms
    is how fast, and a lane moves it; root and scale choose the notes."""
    sharp = tone(440 * 2 ** (30 / 1200), 3, amp=0.3)
    tune = {"type": "pitch_correction", "speed_ms": 0}
    tuned, report = run_chain(tmp_path / "tuned", [tune], sharp)
    assert report == [{"type": "pitch_correction", "latency_frames": 6260}]
    # On A, where it starts, and as long as it lasts.
    for start in [0.2, 1.0, 2.0]:
        assert abs(cents(pitch_hz(tuned, start, start + 0.5, 440), 440)) < 1
    # Its level is the voice's: nothing lost at the joins.
    assert abs(level_db(tuned[SR // 2 : 5 * SR // 2]) - level_db(sharp[SR // 2 : 5 * SR // 2])) < 0.05
    # Silence with a click in it is the input, the latency made up for.
    click = np.zeros((SR, 2))
    click[SR // 3] = [0.5, -0.25]
    same, _ = run_chain(tmp_path / "click", [tune], click)
    assert np.array_equal(same, click.astype(np.float32))
    # Bypassed, it stays in the chain as its input late by its latency, made up
    # for: the voice as it came, so that turned back on while playing it
    # carries on.
    passed, report = run_chain(tmp_path / "bypassed", [tune | {"bypass": True}], sharp)
    assert report == [{"type": "pitch_correction", "bypass": True}]
    assert np.array_equal(passed, sharp.astype(np.float32))
    # A slow speed is part way there after a quarter second.
    slow, _ = run_chain(tmp_path / "slow", [tune | {"speed_ms": 500}], sharp)
    part = cents(pitch_hz(slow, 0.2, 0.3, 440), 440)
    assert 5 < part < 25
    # A lane: at 1000 ms for the first second, then at once.
    lane = {0: {"speed_ms": [(0, 1000, "hold"), (2, 0)]}}
    moved, _ = run_chain(tmp_path / "moved", [tune], sharp, automation=lane)
    assert cents(pitch_hz(moved, 0.1, 0.3, 440), 440) > 20
    assert abs(cents(pitch_hz(moved, 1.5, 2.0, 440), 440)) < 1
    # In C major a C# 10 cents sharp is nearer D; in D major it is C#.
    c_sharp = tone(440 * 2 ** ((61.1 - 69) / 12), 2, amp=0.3)
    in_c, _ = run_chain(tmp_path / "c", [tune | {"scale": "major"}], c_sharp)
    assert abs(cents(pitch_hz(in_c, 1.0, 1.5, 294), 440 * 2 ** ((62 - 69) / 12))) < 1
    in_d, _ = run_chain(tmp_path / "d", [tune | {"scale": "major", "root": "D"}], c_sharp)
    assert abs(cents(pitch_hz(in_d, 1.0, 1.5, 277), 440 * 2 ** ((61 - 69) / 12))) < 1
    # Past its ranges and choices it is refused.
    for bad, field in [({"speed_ms": 1001}, "speed_ms"), ({"vibrato_percent": -1}, "vibrato_percent"), ({"scale": "raga"}, "scale"), ({"root": "H"}, "root")]:
        with pytest.raises(ValueError, match=field):
            run_chain(tmp_path / f"bad-{field}", [tune | bad], sharp)
