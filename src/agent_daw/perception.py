"""Local render diagnostics. Measurements describe audio; they do not judge taste."""

from __future__ import annotations

import hashlib
import importlib.metadata
import json
import threading
import warnings
from concurrent.futures import ThreadPoolExecutor
from itertools import pairwise
from pathlib import Path

import numpy as np
import pyloudnorm as pyln
import soundfile as sf
from scipy.signal import resample_poly, spectrogram, welch

from . import dynamics, overlap, spectrum, translation
from .model import TempoMap, atomic_text, beat, digest, hash_matches, load_snapshot, schedule

VERSION = 1
BANDS = {
    "sub": (20, 60),
    "low": (60, 250),
    "low_mid": (250, 500),
    "mid": (500, 2000),
    "high_mid": (2000, 4000),
    "high": (4000, 8000),
    "air": (8000, 20000),
}


def db(power):
    return float(10 * np.log10(power)) if power > 0 else None


def delta(a, b):
    return float(b - a) if a is not None and b is not None else None


def tilt_delta(a, b):
    """The change in a tilt, to the two places a tilt has."""
    change = delta(a.get("tilt_db_per_octave"), b.get("tilt_db_per_octave"))
    return None if change is None else round(change, 2)


# Silencing warnings changes what every thread sees, so one loudness is worked
# out at a time.
QUIETLY = threading.Lock()


def integrated(x, rate):
    if len(x) < round(0.4 * rate):
        return None
    with QUIETLY, warnings.catch_warnings():
        warnings.simplefilter("ignore", RuntimeWarning)
        value = pyln.Meter(rate).integrated_loudness(x)
    return float(value) if np.isfinite(value) else None


# A measurement's spectrum, oversampled peak and stereo figures are worked out
# beside its loudness, which together are most of a long file's time.
BESIDE = ThreadPoolExecutor(6)


def oversampled_peak(channel):
    return float(np.max(np.abs(resample_poly(channel, 4, 1))))


def stereo(x):
    """Channel correlation and the side's share of the energy; None where undefined."""
    correlation = side_fraction = None
    if x.shape[1] == 2:
        centered = x - x.mean(axis=0)
        energy = np.sum(centered * centered, axis=0)
        if np.all(energy > 1e-24):
            correlation = float(
                np.clip(
                    np.sum(centered[:, 0] * centered[:, 1])
                    / np.sqrt(energy[0] * energy[1]),
                    -1,
                    1,
                )
            )
        mid = np.mean(x, axis=1)
        side = (x[:, 0] - x[:, 1]) / 2
        ms = float(np.mean(mid * mid))
        ss = float(np.mean(side * side))
        if ms + ss > 0:
            side_fraction = ss / (ms + ss)
    return correlation, side_fraction


def measure(x, rate, true_peak=True):
    """dBFS uses mean-square power across channels, with a unit peak reference.
    Without `true_peak` the oversampled peak, a third of the work, is left out."""
    n = min(len(x), 8192)
    coarse = BESIDE.submit(welch, x, rate, nperseg=n, axis=0)
    over = [
        BESIDE.submit(oversampled_peak, np.ascontiguousarray(x[:, c]))
        for c in range(x.shape[1] if true_peak else 0)
    ]
    field = BESIDE.submit(stereo, x)
    fine = BESIDE.submit(spectrum.third_octaves, x, rate)
    loudness = integrated(x, rate)
    peak = float(np.max(np.abs(x)))
    power = float(np.mean(x * x))
    freq, psd = coarse.result()
    bins = psd.mean(axis=1) * rate / n
    band_power = {
        name: float(bins[(freq >= lo) & (freq < hi)].sum())
        for name, (lo, hi) in BANDS.items()
    }
    total = sum(band_power.values())
    correlation, side_fraction = field.result()
    peak_db = db(peak * peak)
    rms_db = db(power)
    estimate = (
        {"estimated_true_peak_dbtp": db(max(o.result() for o in over) ** 2)}
        if true_peak
        else {}
    )
    return {
        "duration_seconds": len(x) / rate,
        "integrated_lufs": loudness,
        "peak_dbfs": peak_db,
        **estimate,
        "rms_dbfs": rms_db,
        "crest_db": delta(rms_db, peak_db),
        "band_dbfs": {k: db(v) for k, v in band_power.items()},
        "band_fraction": {
            k: v / total if total > 0 else None for k, v in band_power.items()
        },
        "spectrum_db": fine.result(),
        "tilt_db_per_octave": spectrum.tilt(fine.result()),
        "stereo_correlation": correlation,
        "side_energy_fraction": side_fraction,
        "silent": peak <= 1e-6,
        "over_range_samples": int(np.count_nonzero(np.abs(x) >= 1)),
    }


def measure_each(parts, rate, true_peak=True):
    """`measure` of each of several stretches of audio, several at a time."""
    with ThreadPoolExecutor(3) as pool:
        return list(pool.map(lambda x: measure(x, rate, true_peak), parts))


def read_audio(path):
    x, rate = sf.read(path, always_2d=True, dtype="float64")
    if not len(x) or x.shape[1] not in (1, 2) or not np.isfinite(x).all():
        raise ValueError(f"Expected nonempty finite mono/stereo audio: {path}")
    if rate not in (44100, 48000):
        raise ValueError("Perception supports 44100 or 48000 Hz audio")
    return x, rate


def resolve(source):
    source = Path(source).resolve()
    if source.is_file() and source.suffix.lower() == ".json":
        value = json.loads(source.read_text())
        if not isinstance(value, dict):
            raise ValueError("Expected a render report or render pointer JSON object")
        if "directory" in value:
            directory = Path(value["directory"])
            source = directory if directory.is_absolute() else source.parent / directory
        elif "audio_sha256" in value:
            # A render report. The earliest reports have no render_id.
            source = source.parent
        else:
            raise ValueError("Expected a render report or render pointer JSON")
    if source.is_dir():
        return source / "mix.wav", source
    if source.name == "mix.wav" and (source.parent / "report.json").is_file():
        return source, source.parent
    return source, None


def context(folder, x, rate):
    if folder is None:
        return None, None, 0, []
    manifest = json.loads((folder / "report.json").read_text())
    if digest(folder / "mix.wav") != manifest["audio_sha256"]:
        raise ValueError("Render mix hash mismatch")
    project = load_snapshot(folder / "song.snapshot.yaml")
    if not hash_matches(project, manifest["project_sha256"]):
        raise ValueError("Render snapshot hash mismatch")
    session = project["session"]
    if rate != session["sample_rate"] or len(x) != manifest["mix"]["frames"]:
        raise ValueError("Render audio dimensions do not match its manifest")
    # Reports from before previews have no target; they are full renders, which
    # the timeline check below confirms.
    region = manifest.get("target", {}).get("source_frames")
    offset = region[0] if region else 0
    tm = TempoMap.of(project)
    expected_end = (
        region[1]
        if region
        else tm.frame(session["length_beats"], rate)
    )
    if offset < 0 or expected_end - offset != len(x):
        raise ValueError("Render timeline does not match its manifest")
    sections = []
    for sec in project["sections"]:
        start = max(offset, tm.frame(sec["at"], rate))
        end = min(
            offset + len(x),
            tm.frame(beat(sec["at"]) + beat(sec["length_beats"]), rate),
        )
        if end > start:
            sections.append(
                {
                    "id": sec["id"],
                    "start_frame": start - offset,
                    "end_frame": end - offset,
                }
            )
    return project, manifest, offset, sections


def steps_of(project) -> dict:
    """A song's tempo steps for a report's source, when its tempo changes:
    each step's beat, seconds and bpm. Nothing for a song of one tempo, whose
    report is as it was."""
    if not project:
        return {}
    tm = TempoMap.of(project)
    if tm.tempo is not None:
        return {}
    return {"tempo_steps": [{"beat": float(b), "seconds": s, "bpm": bpm} for b, bpm, s in tm.steps]}


def to_beats(source):
    """Seconds of a report's song to its beats, for a plot's axis: through
    its tempo steps, at its one tempo, or seconds as they are without one.
    Takes arrays as numbers."""
    steps = source.get("tempo_steps")
    if steps:
        far = 1e7
        xs = [-far] + [s["seconds"] for s in steps] + [steps[-1]["seconds"] + far]
        ys = [-far * steps[0]["bpm"] / 60] + [s["beat"] for s in steps] + [steps[-1]["beat"] + far * steps[-1]["bpm"] / 60]
        return lambda t: np.interp(t, xs, ys)
    tempo = source.get("tempo")
    scale = tempo / 60 if tempo else 1
    return lambda t: t * scale


def timeline(x, rate, project, offset):
    # One beat per energy bin, or one second when musical timing is unknown.
    if project:
        tm = TempoMap.of(project)
        first = int(np.floor(tm.beat(offset / rate)))
        last = int(np.ceil(tm.beat((offset + len(x)) / rate)))
        boundaries = (
            [0]
            + [
                tm.frame(i, rate) - offset
                for i in range(first + 1, last)
                if 0 < tm.frame(i, rate) - offset < len(x)
            ]
            + [len(x)]
        )
    else:
        boundaries = list(range(0, len(x), rate)) + [len(x)]
    bins = []
    for start, end in pairwise(boundaries):
        bins.append(
            {
                "start_seconds": (offset + start) / rate,
                "end_seconds": (offset + end) / rate,
                "at_beat": tm.beat((offset + start) / rate) if project else None,
                "rms_dbfs": db(float(np.mean(x[start:end] ** 2))),
            }
        )
    # Ungated K-weighted 3-second windows, at 1-second hops. No padded short windows.
    weighted = x.copy()
    filters = [
        pyln.IIRfilter(4.0, 1 / np.sqrt(2), 1500.0, rate, "high_shelf"),
        pyln.IIRfilter(0.0, 0.5, 38.0, rate, "high_pass"),
    ]
    for filt in filters:
        for ch in range(weighted.shape[1]):
            weighted[:, ch] = filt.apply_filter(weighted[:, ch])
    short = []
    for start in range(0, len(x) - 3 * rate + 1, rate):
        power_db = db(
            float(np.sum(np.mean(weighted[start : start + 3 * rate] ** 2, axis=0)))
        )
        short.append(
            {
                "start_seconds": (offset + start) / rate,
                "end_seconds": (offset + start + 3 * rate) / rate,
                "lufs": power_db - 0.691 if power_db is not None else None,
            }
        )
    return {"energy": bins, "short_term_loudness": short}


def musical_context(project, manifest, offset, count, sections):
    if project is None:
        return None
    rate, tm = project["session"]["sample_rate"], TempoMap.of(project)
    triggers = schedule(project)
    any_solo = any(t["solo"] for t in project["tracks"])
    result = {}
    ranges = [{"id": "whole_render", "start_frame": 0, "end_frame": count}, *sections]
    for track in project["tracks"]:
        if track["id"] not in manifest["tracks"]:
            continue
        regions = []
        for region in ranges:
            start, end = offset + region["start_frame"], offset + region["end_frame"]
            hits = [
                tr
                for tr in triggers
                if tr.track == track["id"] and start <= tr.start < end
            ]
            regions.append(
                {
                    "id": region["id"],
                    "trigger_count": len(hits),
                    "triggers_per_beat": len(hits)
                    / (
                        (end - start) / rate * tm.tempo / 60
                        if tm.tempo is not None
                        else tm.beat(end / rate) - tm.beat(start / rate)
                    ),
                }
            )
        result[track["id"]] = {
            "audible_in_render": not track["mute"] and (not any_solo or track["solo"]),
            "regions": regions,
        }
    return {
        "source": "saved project schedule; triggers are not detected audio onsets",
        "tracks": result,
    }


def stems(folder, manifest, x, rate):
    """Each stem of a render, checked against the mix and the render's report:
    its name, audio, hash and whether the report had a hash to hold it to."""
    for track in manifest["tracks"]:
        path = folder / "stems" / f"{track}.wav"
        stem, stem_rate = read_audio(path)
        if stem.shape != x.shape or stem_rate != rate:
            raise ValueError(f"Stem is not aligned with mix: {track}")
        expected_hash = manifest["tracks"][track].get("audio_sha256")
        actual_hash = digest(path)
        if expected_hash and expected_hash != actual_hash:
            raise ValueError(f"Stem hash mismatch: {track}")
        yield track, stem, actual_hash, expected_hash is not None


def grid_of(folder, manifest, project, x, rate, offset, sections):
    """An empty overlap grid for a render of two stems or more, or None."""
    if folder is None or len(manifest["tracks"]) < 2:
        return None
    return overlap.Grid(len(x), rate, project, manifest, offset, sections)


def code_hash():
    """One hash of the code that measures: this file, the overlap's, the
    spectrum's, the translation checks' and the dynamics'."""
    both = hashlib.sha256()
    for path in (__file__, overlap.__file__, spectrum.__file__, translation.__file__, dynamics.__file__):
        both.update(digest(Path(path)).encode())
    return both.hexdigest()


def analyze(source):
    report, x, *_ = measured(source)
    return report, x


def measured(source):
    """A source's listen report and its audio, with its overlap grid and its
    stems' resonances, if it has stems, and its translation checks. The mix
    and its sections have their loudness range and maxima, a render's tracks
    their hits, and `effects` what its compressors, limiters, clippers, de-essers and gates took off."""
    audio_path, folder = resolve(source)
    x, rate = read_audio(audio_path)
    project, manifest, offset, sections = context(folder, x, rate)
    grid = grid_of(folder, manifest, project, x, rate, offset, sections)
    rings = (
        spectrum.Resonances(len(x), rate, project, manifest, offset, sections) if folder else None
    )
    checks = translation.Checks(x, rate, BANDS, integrated)
    hits = dynamics.Punch(x, rate, project, manifest, offset, sections) if folder else None
    spans = [(0, len(x)), *((sec["start_frame"], sec["end_frame"]) for sec in sections)]
    whole, *by_section = dynamics.loudness(x, rate, spans)
    report = {
        "schema_version": VERSION,
        "kind": "listen",
        "source": {
            "audio_path": str(audio_path),
            "audio_sha256": digest(audio_path),
            "render_id": manifest.get("render_id") if manifest else None,
            "project_sha256": manifest["project_sha256"] if manifest else None,
            "sample_rate": rate,
            "frames": len(x),
            "channels": x.shape[1],
            "start_seconds": offset / rate,
            "tempo": project["session"]["tempo"] if project else None,
            **steps_of(project),
        },
        "methods": {
            "loudness": "pyloudnorm BS.1770-4 K-weighting, 400 ms absolute/relative gating; null below gate or under 400 ms",
            "short_term": "ungated K-weighted 3-second windows, 1-second hops; omitted under 3 seconds",
            "bands": "Welch power spectrum, Hann window, up to 8192 frames, 50% overlap; mean channel power",
            "band_hz": BANDS,
            "stereo": "Pearson channel correlation; side/(mid+side) energy fraction; null if undefined",
            "silence": "all samples at or below -120 dBFS peak",
            "peak": "4x polyphase oversampling estimate, not certified true peak",
            "null": "undefined or insufficient signal/duration; never a zero measurement",
            "overlap": overlap.METHOD,
            **spectrum.METHOD,
            "translation": translation.METHOD,
            "dynamics": dynamics.METHOD,
            "interpretation": "diagnostics only; no musical quality score, and overlap is not a masking diagnosis",
        },
        "dependencies": {
            name: importlib.metadata.version(name)
            for name in ("numpy", "scipy", "soundfile", "pyloudnorm", "matplotlib")
        },
        "analysis_code_sha256": code_hash(),
        "mix": measure(x, rate) | whole,
        "timeline": timeline(x, rate, project, offset),
        "sections": {},
        "tracks": {},
        "musical_context": musical_context(project, manifest, offset, len(x), sections),
    }
    for sec, moves in zip(sections, by_section):
        a, b = sec["start_frame"], sec["end_frame"]
        report["sections"][sec["id"]] = {
            "start_seconds": (offset + a) / rate,
            "end_seconds": (offset + b) / rate,
            "audio": measure(x[a:b], rate) | moves,
        }
        checks.section(sec["id"], a, b, x[a:b], report["sections"][sec["id"]]["audio"]["integrated_lufs"])
    if folder:
        for track, stem, actual_hash, verified in stems(folder, manifest, x, rate):
            # What the stem loses in translation is read beside its measurements.
            losses = BESIDE.submit(checks.add, track, stem, manifest["tracks"][track])
            rings.add(track, stem)
            report["tracks"][track] = {
                "kind": manifest["tracks"][track].get("kind", "track"),
                "audio_sha256": actual_hash,
                "hash_verified_against_render": verified,
                "audio": measure(stem, rate) | rings.listed(track),
                "sections": {
                    s["id"]: measure(stem[s["start_frame"] : s["end_frame"]], rate)
                    | rings.listed(track, s["id"])
                    for s in sections
                },
            }
            if grid:
                grid.add(track, stem)
            hits.add(track, stem)
            losses.result()
        # A track's hits through its group are known once the group's stem is read.
        for track, entry in report["tracks"].items():
            entry["hits"] = hits.listed(track)
    report["effects"] = dynamics.effects(manifest, project) if folder else None
    report["overlap"] = grid.summary() if grid else None
    report["translation"] = checks.summary(report["mix"]["integrated_lufs"])
    return report, x, grid, rings, checks


def plot_listen(report, x, output):
    from matplotlib.backends.backend_agg import FigureCanvasAgg
    from matplotlib.figure import Figure

    rate = report["source"]["sample_rate"]
    offset = report["source"]["start_seconds"]
    tempo = report["source"]["tempo"]
    scale = to_beats(report["source"])
    fig = Figure(figsize=(12, 7), layout="constrained")
    FigureCanvasAgg(fig)
    top, bottom = fig.subplots(2, 1, sharex=True)
    bins = report["timeline"]["energy"]
    top.step(
        [float(scale(b["start_seconds"])) for b in bins] + [float(scale(bins[-1]["end_seconds"]))],
        [b["rms_dbfs"] if b["rms_dbfs"] is not None else -120 for b in bins]
        + [bins[-1]["rms_dbfs"] if bins[-1]["rms_dbfs"] is not None else -120],
        where="post",
    )
    top.set(
        ylabel="RMS dBFS",
        title="Rendered audio energy (silence displayed at −120 dBFS)",
    )
    # Average channel powers: antiphase stereo must not disappear through mono cancellation.
    n = min(len(x), 4096)
    f, t, power = spectrogram(x, rate, nperseg=n, noverlap=n // 2, axis=0)
    power = power.mean(axis=1)
    keep = f >= 20
    db_power = 10 * np.log10(np.maximum(power[keep], 1e-12))
    # pcolormesh needs at least two time centers for useful geometry on tiny inputs.
    if len(t) < 2:
        t = np.array([0, len(x) / rate])
        db_power = np.repeat(db_power, 2, axis=1)
    if np.count_nonzero(keep) >= 2:
        mesh = bottom.pcolormesh(
            scale(t + offset),
            f[keep],
            db_power,
            shading="nearest",
            vmin=-100,
            vmax=-20,
            cmap="magma",
        )
        fig.colorbar(mesh, ax=bottom, label="Power spectral density (dB/Hz)")
    else:
        bottom.text(
            0.5,
            0.5,
            "Audio too short for a spectrogram",
            transform=bottom.transAxes,
            ha="center",
        )
    bottom.set(
        yscale="log",
        ylim=(20, rate / 2),
        ylabel="Frequency (Hz)",
        xlabel="Quarter-note beat (zero-based)" if tempo else "Seconds",
    )
    for sec_id, sec in report["sections"].items():
        pos = float(scale(sec["start_seconds"]))
        top.axvline(pos, color="gray", alpha=0.5)
        top.text(
            pos, 0.98, sec_id, transform=top.get_xaxis_transform(), va="top", fontsize=8
        )
    for ax in (top, bottom):
        ax.set_xlim(float(scale(offset)), float(scale(offset + len(x) / rate)))
        ax.grid(alpha=0.15)
        if tempo:
            start = int(np.ceil(scale(offset)))
            stop = int(np.ceil(scale(offset + len(x) / rate)))
            # Beat grid on short views; bar grid on long views, bounded for full songs.
            step = (
                1
                if stop - start <= 32
                else max(4, 4 * int(np.ceil((stop - start) / 128)))
            )
            for pos in range(start, stop, step):
                ax.axvline(pos, color="gray", alpha=0.15, linewidth=0.5)
    path = output / "overview.png"
    fig.savefig(path, dpi=140)
    return str(path.resolve())


def listen(source, images=True, write_translation=False):
    return heard(source, images, write_translation)[0]


# What a section's measurements hold in the written report and not in the
# printed one: thirty-one numbers for every stem in every section is most of a
# report nobody asked for.
BY_SECTION = ("spectrum_db", "resonances", "resonances_omitted")


def printed(report):
    """A listen report as `daw listen` prints it: the whole of it but each
    section's third octaves and resonances, which `--section ID` prints."""
    for section in report["sections"].values():
        for key in BY_SECTION:
            section["audio"].pop(key, None)
    for track in report["tracks"].values():
        for section in track["sections"].values():
            for key in BY_SECTION:
                section.pop(key, None)
    return report


def section_of(source, section, images=True):
    """`daw listen RENDER --section ID`: one section of the mix and of each stem,
    with its third octaves, the stem's resonances and hits there, and what
    each compressor, limiter, clipper, de-esser and gate took off in it."""
    report = listen(source, images)
    if section not in report["sections"]:
        known = ", ".join(report["sections"]) or "none"
        raise ValueError(f"No section named {section} in this render; its sections are {known}")
    return {
        "schema_version": VERSION,
        "kind": "section",
        "source": report["source"],
        "section": section,
        **{k: report["sections"][section][k] for k in ("start_seconds", "end_seconds")},
        "third_octave_hz": spectrum.CENTERS,
        "mix": report["sections"][section]["audio"],
        "translation": {
            "mono": report["translation"]["mono"] and report["translation"]["mono"]["sections"][section],
            "small_speaker": report["translation"]["small_speaker"]["sections"][section],
        },
        "effects": report["effects"] and dynamics.section_effects(report["effects"], section),
        "tracks": {
            name: {
                "kind": track["kind"],
                "audio": track["sections"][section],
                "hits": track["hits"] and track["hits"]["sections"].get(section),
            }
            for name, track in report["tracks"].items()
        },
        "report_path": report["report_path"],
    }


def heard(source, images=True, write_translation=False):
    """`daw listen`: the report, written beside the audio, with the overlap
    grid and the stems' resonances. `write_translation` writes the mix in mono
    and through the small speaker beside it, for a person to hear."""
    report, audio, grid, rings, checks = measured(source)
    audio_path, folder = resolve(source)
    root = folder or audio_path.parent
    identity = hashlib.sha256(json.dumps(report, sort_keys=True).encode()).hexdigest()[
        :16
    ]
    output = root / "analysis" / identity
    output.mkdir(parents=True, exist_ok=True)
    report["images"] = (
        [plot_listen(report, audio, output), spectrum.plot(report, output / "spectrum.png")]
        if images
        else []
    )
    report["translation_audio"] = (
        checks.write(audio, output, sf.info(audio_path).subtype) if write_translation else {}
    )
    report["report_path"] = str((output / "listen.json").resolve())
    atomic_text(
        output / "listen.json", json.dumps(report, indent=2, allow_nan=False) + "\n"
    )
    return report, grid, rings


def overlap_of(source, a, b, images=True):
    """`daw listen RENDER --overlap A B`: one pair of stems by band and by
    section, with a picture of who is louder in each cell and where the two
    contest it."""
    audio_path, folder = resolve(source)
    if folder is None:
        raise ValueError("--overlap reads a render's stems; this file has none")
    x, rate = read_audio(audio_path)
    project, manifest, offset, sections = context(folder, x, rate)
    known = list(manifest["tracks"])
    for name in (a, b):
        if name not in known:
            raise ValueError(
                f"No stem named {name} in this render; its stems are {', '.join(known)}"
            )
    grid = overlap.Grid(len(x), rate, project, manifest, offset, sections)
    for track, stem, _, _ in stems(folder, manifest, x, rate):
        grid.add(track, stem)
    report = {
        "schema_version": VERSION,
        "kind": "overlap",
        "source": {
            "audio_path": str(audio_path),
            "audio_sha256": manifest["audio_sha256"],
            "render_id": manifest.get("render_id"),
            "start_seconds": offset / rate,
            "tempo": project["session"]["tempo"],
            **steps_of(project),
        },
        "method": overlap.METHOD,
        **grid.detail(a, b),
    }
    identity = hashlib.sha256(json.dumps(report, sort_keys=True).encode()).hexdigest()[
        :16
    ]
    output = folder / "analysis" / identity
    output.mkdir(parents=True, exist_ok=True)
    name = f"overlap-{a}-{b}"
    report["images"] = [overlap.plot(grid, a, b, output / f"{name}.png")] if images else []
    report["report_path"] = str((output / f"{name}.json").resolve())
    atomic_text(
        output / f"{name}.json", json.dumps(report, indent=2, allow_nan=False) + "\n"
    )
    return report


DB_FIELDS = ("integrated_lufs", "peak_dbfs", "estimated_true_peak_dbtp", "rms_dbfs")


def each(a, b, gain=0.0):
    """After minus before for each third octave, moved by a gain; None where
    either is, and for measurements made before third octaves were."""
    if a is None or b is None or gain is None:
        return None
    return [
        None if before is None or after is None else round(after - before + gain, 2)
        for before, after in zip(a, b)
    ]


def metric_diff(a, b, gain, fine=True):
    """What changed between two measurements. Without `fine`, of a section, the
    third octaves are left out and the tilt kept."""
    raw = {
        key: delta(a[key], b[key])
        for key in (
            *DB_FIELDS,
            "crest_db",
            "stereo_correlation",
            "side_energy_fraction",
        )
    }
    raw["tilt_db_per_octave"] = tilt_delta(a, b)
    raw["band_dbfs"] = {k: delta(a["band_dbfs"][k], b["band_dbfs"][k]) for k in BANDS}
    raw["band_fraction"] = {
        k: delta(a["band_fraction"][k], b["band_fraction"][k]) for k in BANDS
    }
    # Gated LUFS is not strictly gain-invariant near the absolute gate. Only
    # publish analytical offsets for ungated power/peak metrics.
    matched = {
        key: raw[key] + gain if raw[key] is not None and gain is not None else None
        for key in DB_FIELDS
        if key != "integrated_lufs"
    }
    matched["band_dbfs"] = {
        k: v + gain if v is not None and gain is not None else None
        for k, v in raw["band_dbfs"].items()
    }
    if fine:
        raw["spectrum_db"] = each(a["spectrum_db"], b["spectrum_db"])
        matched["spectrum_db"] = each(a["spectrum_db"], b["spectrum_db"], gain)
    # The loudness range and maxima, of a mix and its sections.
    moved, moved_matched = dynamics.figures_between(a, b, gain)
    raw |= moved
    matched |= moved_matched
    return {
        "actual_delta": raw,
        "loudness_matched_delta": matched,
        "silent_before": a["silent"],
        "silent_after": b["silent"],
    }


def compare(before, after, images=True):
    a, grid_a, rings_a = heard(before, images=images)
    b, grid_b, rings_b = heard(after, images=images)
    gain = delta(b["mix"]["integrated_lufs"], a["mix"]["integrated_lufs"])
    report = {
        "schema_version": VERSION,
        "kind": "compare",
        "before": a["report_path"],
        "after": b["report_path"],
        "direction": "after minus before",
        "matching": {
            "after_gain_db": gain,
            "method": "one global mix-integrated LUFS offset applied analytically to after mix, tracks and sections; no audio rewritten; null if either loudness is undefined; matched gated LUFS omitted because absolute gating may change",
        },
        "mix": metric_diff(a["mix"], b["mix"], gain),
        "sections": {},
        "tracks": {},
        "timeline": [],
        "musical_context": {
            "before": a["musical_context"],
            "after": b["musical_context"],
        },
    }
    same_timeline = all(
        a["source"][k] == b["source"][k]
        for k in ("sample_rate", "frames", "start_seconds", "tempo")
    )
    report["timeline_aligned"] = same_timeline
    report["whole_render_comparison"] = (
        "descriptive whole-file aggregates; only aligned timelines support location-by-location comparison"
    )
    report["section_alignment"] = (
        "same ID and same absolute start/end seconds; other sections are listed as unmatched"
    )
    common = set(a["sections"]) & set(b["sections"])
    aligned = {
        k
        for k in common
        if all(
            a["sections"][k][v] == b["sections"][k][v]
            for v in ("start_seconds", "end_seconds")
        )
    }
    report["unmatched_sections"] = {
        "before": sorted(set(a["sections"]) - aligned),
        "after": sorted(set(b["sections"]) - aligned),
    }
    for name in sorted(aligned):
        sa, sb = a["sections"][name], b["sections"][name]
        report["sections"][name] = {
            "start_seconds": sa["start_seconds"],
            "end_seconds": sa["end_seconds"],
            **metric_diff(sa["audio"], sb["audio"], gain, fine=False),
        }
    report["unmatched_tracks"] = {
        "before": sorted(set(a["tracks"]) - set(b["tracks"])),
        "after": sorted(set(b["tracks"]) - set(a["tracks"])),
    }
    resonances = spectrum.between(rings_a, rings_b, a, b)
    for name in sorted(set(a["tracks"]) & set(b["tracks"])):
        ta, tb = a["tracks"][name], b["tracks"][name]
        report["tracks"][name] = {
            **metric_diff(ta["audio"], tb["audio"], gain),
            "resonances": resonances.get(name),
            "hits": dynamics.hits_between(ta["hits"], tb["hits"], sorted(aligned)),
            "sections": {
                s: metric_diff(ta["sections"][s], tb["sections"][s], gain, fine=False)
                for s in sorted(aligned)
            },
        }
    report["overlap"] = overlap.between(
        grid_a, grid_b, a, b, sorted(aligned) if same_timeline else []
    )
    report["translation"] = translation.between(a["translation"], b["translation"], sorted(aligned))
    report["effects"] = dynamics.effects_between(a["effects"], b["effects"], sorted(aligned))
    report["musical_context_delta"] = {}
    if a["musical_context"] and b["musical_context"]:
        # Returns have stems but schedule no triggers, so they have no context.
        common = set(a["musical_context"]["tracks"]) & set(b["musical_context"]["tracks"])
        for name in sorted(common):
            ra = a["musical_context"]["tracks"][name]["regions"]
            rb = b["musical_context"]["tracks"][name]["regions"]
            changes = []
            for index, left in enumerate(ra):
                # First entry is the aggregate; named sections follow. Avoid
                # confusing an actual section named whole_render with it.
                candidates = (
                    rb[:1]
                    if index == 0 and same_timeline
                    else rb[1:]
                    if index > 0 and left["id"] in aligned
                    else []
                )
                for right in candidates:
                    if left["id"] == right["id"]:
                        changes.append(
                            {
                                "id": left["id"],
                                "trigger_count_delta": right["trigger_count"]
                                - left["trigger_count"],
                                "triggers_per_beat_delta": right["triggers_per_beat"]
                                - left["triggers_per_beat"],
                            }
                        )
            report["musical_context_delta"][name] = changes
    if same_timeline:
        for ta, tb in zip(a["timeline"]["energy"], b["timeline"]["energy"]):
            change = delta(ta["rms_dbfs"], tb["rms_dbfs"])
            report["timeline"].append(
                {
                    "start_seconds": ta["start_seconds"],
                    "end_seconds": ta["end_seconds"],
                    "at_beat": ta["at_beat"],
                    "rms_delta_db": change,
                    "matched_rms_delta_db": change + gain
                    if change is not None and gain is not None
                    else None,
                }
            )
    output = Path(b["report_path"]).parent / (
        "compare-"
        + hashlib.sha256(Path(a["report_path"]).read_bytes()).hexdigest()[:16]
    )
    output.mkdir(parents=True, exist_ok=True)
    report["images"] = []
    if images and same_timeline:
        report["images"] = [plot_compare(a, b, gain, output)]
    report["report_path"] = str((output / "compare.json").resolve())
    atomic_text(
        output / "compare.json", json.dumps(report, indent=2, allow_nan=False) + "\n"
    )
    return report


def plot_compare(a, b, gain, output):
    from matplotlib.backends.backend_agg import FigureCanvasAgg
    from matplotlib.figure import Figure

    fig = Figure(figsize=(12, 6), layout="constrained")
    FigureCanvasAgg(fig)
    axes = fig.subplots(2, 1, sharex=True)
    tempo = a["source"]["tempo"]
    scale = to_beats(a["source"])
    for ax, matched in zip(axes, (False, True)):
        for report, label, adjustment in (
            (a, "Before", 0),
            (b, "After", gain if matched else 0),
        ):
            if adjustment is None:
                continue
            bins = report["timeline"]["energy"]
            times = [float(scale(v["start_seconds"])) for v in bins] + [
                float(scale(bins[-1]["end_seconds"]))
            ]
            values = [
                v["rms_dbfs"] + adjustment if v["rms_dbfs"] is not None else np.nan
                for v in bins
            ]
            ax.step(times, values + [values[-1]], where="post", label=label)
        ax.set(
            ylabel="RMS dBFS", title="Loudness-matched" if matched else "Actual levels"
        )
        if matched and gain is None:
            ax.set_title("Loudness matching unavailable: undefined integrated loudness")
        for name, sec in a["sections"].items():
            pos = float(scale(sec["start_seconds"]))
            ax.axvline(pos, color="gray", alpha=0.3)
            ax.text(
                pos,
                0.95,
                name,
                transform=ax.get_xaxis_transform(),
                fontsize=8,
                va="top",
            )
        ax.grid(alpha=0.2)
        ax.set_xlim(
            float(scale(a["source"]["start_seconds"])),
            float(scale(a["source"]["start_seconds"] + a["mix"]["duration_seconds"])),
        )
        ax.legend(loc="lower right")
    axes[-1].set_xlabel("Quarter-note beat (zero-based)" if tempo else "Seconds")
    path = output / "comparison.png"
    fig.savefig(path, dpi=140)
    return str(path.resolve())
