"""A picture of a stretch of a render or an audio file, for an agent to look at.

Numbers say how loud and how bright; a picture shows what nobody thought to
measure: a tail cut off, a click at an edit, a hit early against its note. This
draws the stretch asked for and nothing else, on the song's bars: for the mix
and each stem named, the clips and notes the song has there, the waveform, and a
spectrogram. Where things are comes from the render's own snapshot, so what is
drawn over the sound is what made it.

Nothing here judges or listens.
"""

from __future__ import annotations

import re
import tempfile
from dataclasses import dataclass, field
from fractions import Fraction
from pathlib import Path

import numpy as np
import soundfile as sf

from . import beats, hits, perception
from .analysis import note_name
from .joins import saved_map
from .model import TempoMap, digest, meter, sounded
from .timeline import audio_regions

MIX = "mix"
MAX_ROWS = 6  # more are too small to read
SHORTEST = 0.005  # seconds
COLUMNS = 1200  # of the spectrogram and the waveform
ROWS = 220  # of the spectrogram, evenly spaced in pitch
LOW_HZ, HIGH_HZ = 25.0, 20000.0
RANGE_DB = 80.0  # under the picture's loudest, where the spectrogram is black
# Nothing is drawn larger than it would be at these levels, so that the last bits
# of a tail do not look like sound.
QUIETEST_PEAK_DB, QUIETEST_CEILING_DB = -72.0, -60.0
# The spectrogram's window, by pitch: long where bass notes are close together,
# short where a click or a hat is. Each is a share of the stretch, between the
# two lengths in seconds, so a close look is sharper in time, and how many times
# finer than the window its bins are read, so a bass note is drawn at its pitch.
WINDOWS = ((8, 0.040, 0.170, 4), (30, 0.012, 0.043, 2), (100, 0.004, 0.011, 1))
CROSSINGS = ((150.0, 300.0), (1500.0, 3000.0))  # where one window gives way to the next
LANES = 6  # distinct pads or pitches named beside the notes
NOTE_LINES = 64  # notes starting at more places than this draw no lines on the waveform
METHOD = {
    "waveform": "each channel's lowest and highest sample a column, the channels laid over each other, scaled to the row's own peak, or to -72 dBFS under that",
    "spectrogram": f"the channels' mean power, {LOW_HZ:g} Hz to {HIGH_HZ / 1000:g} kHz, a full-scale sine at 0 dB; windows long in the bass and short in the treble; the loudest moment in a column, so a click in a long stretch still shows; one scale for every row",
    "notes": "what the song plays on the track: a pad, or a pitch as it sounds, at each of a Synth's oscillators",
    "clips": "from the render's snapshot; a clip's slopes are its fades",
}


# --- where bars and beats fall ---------------------------------------------------


class SongRuler:
    """A render's bars and beats, through its song's tempo and meter."""

    def __init__(self, project):
        self.tempo = TempoMap.of(project)
        bar, unit = meter(project["session"])
        self.bar, self.unit = float(bar), float(unit)

    def bar_at(self, bar: int) -> float:
        """The second bar `bar` starts on, counted from 1."""
        return self.tempo.seconds((bar - 1) * self.bar)

    def beat_at(self, beat: float) -> float:
        return self.tempo.seconds(beat)

    def lines(self, start, end):
        """Each beat in a stretch, as (seconds, bar, beat in the bar)."""
        per_bar = round(self.bar / self.unit)
        first = max(int(np.floor(self.tempo.beat(start) / self.unit)), 0)
        last = int(np.ceil(self.tempo.beat(end) / self.unit))
        for i in range(first, last + 1):
            yield self.tempo.seconds(i * self.unit), i // per_bar + 1, i % per_bar + 1

    def place(self, seconds):
        # A place from the audio is a whole frame, a hair before or after its beat.
        beat = round(self.tempo.beat(seconds), 3)
        bar = int(beat // self.bar)
        return {"bar": bar + 1, "beat": round((beat - bar * self.bar) / self.unit + 1, 3), "beats": beat}


class FileRuler:
    """An audio file's bars and beats, from the beat map kept beside it."""

    def __init__(self, report):
        self.grid = hits.Grid(report)

    def bar_at(self, bar: int) -> float:
        rows, per_bar = self.grid.rows, self.grid.per_bar
        for i, row in enumerate(rows):
            if row["bar"] == bar and row["beat"] == 1:
                return float(self.grid.seconds(i))
        edge, at = (rows[0], 0) if bar <= rows[0]["bar"] else (rows[-1], len(rows) - 1)
        return float(self.grid.seconds(at - (edge["beat"] - 1) + (bar - edge["bar"]) * per_bar))

    def beat_at(self, beat: float) -> float:
        raise ValueError("--beats counts a song's beats, in a render; give a file --bars or --seconds")

    def lines(self, start, end):
        first, last = int(np.floor(self.grid.index(start))), int(np.ceil(self.grid.index(end)))
        for i in range(first, last + 1):
            bar, beat = self.grid.bar_beat(i)
            yield float(self.grid.seconds(i)), int(bar), int(beat)

    def place(self, seconds):
        bar, beat = self.grid.bar_beat(round(self.grid.index(seconds), 3))
        return {"bar": int(bar), "beat": round(float(beat), 3)}


# --- the stretch asked for -------------------------------------------------------


def two(text, name, example):
    """A range written A-B, or one value alone."""
    first, dash, last = str(text).strip().partition("-")
    if not first or (dash and not last):
        raise ValueError(f"{name} is a range such as {example}, not {text}")
    return first.strip(), last.strip() if dash else None


def stretch(ruler, sections, start, end, bars=None, beats_=None, seconds=None, section=None):
    """The first and last second of what was asked for, within the audio's `start`
    and `end`: its whole when nothing was."""
    if bars is not None:
        if ruler is None:
            raise ValueError("--bars needs the file's beat map: run daw samples beats on it, or give --seconds")
        a, b = two(bars, "--bars", "19-21")
        try:
            a, b = int(a), int(b or a)
        except ValueError:
            raise ValueError(f"--bars is a bar or a range of them from 1, such as 19-21, not {bars}") from None
        if not 1 <= a <= b:
            raise ValueError(f"--bars goes from a bar, 1 or later, to the same bar or a later one, not {bars}")
        span = ruler.bar_at(a), ruler.bar_at(b + 1)
    elif beats_ is not None:
        if ruler is None:
            raise ValueError("--beats counts a song's beats, in a render; give a file --seconds")
        a, b = two(beats_, "--beats", "72-80")
        try:
            a, b = float(Fraction(a)), float(Fraction(b)) if b else None
        except (ValueError, ZeroDivisionError):
            b = None
        if b is None:
            raise ValueError(f"--beats is from one beat to another, such as 72-80, not {beats_}")
        span = ruler.beat_at(a), ruler.beat_at(b)
    elif seconds is not None:
        a, b = two(seconds, "--seconds", "1:20-1:24")
        if b is None:
            raise ValueError(f"--seconds is from one time to another, such as 1:20-1:24, not {seconds}")
        span = beats.seconds(a), beats.seconds(b)
    elif section is not None:
        found = next((s for s in sections if s["id"] == section), None)
        if found is None:
            known = ", ".join(s["id"] for s in sections) or "none"
            raise ValueError(f"No section named {section} in this audio; its sections are {known}")
        span = found["start"], found["end"]
    else:
        span = start, end
    if span[1] <= span[0]:
        raise ValueError("The range ends where it starts or before")
    inside = max(span[0], start), min(span[1], end)
    if inside[1] - inside[0] < SHORTEST:
        raise ValueError(
            f"The audio goes from {start:.3f} to {end:.3f} s, and the range from {span[0]:.3f} to {span[1]:.3f} s: "
            f"less than {SHORTEST * 1000:g} ms of it is there"
        )
    return inside


# --- what the song has there -----------------------------------------------------


@dataclass
class Clip:
    path: str
    label: str
    start: float
    end: float
    fade_in: float = 0.0
    fade_out: float = 0.0


@dataclass
class Row:
    """One sound to draw: the mix, a stem or a file."""

    name: str
    kind: str
    audio: Path
    title: str = ""
    clips: list[Clip] = field(default_factory=list)
    notes: list[tuple[float, float, str, float]] = field(default_factory=list)  # start, end, name, order
    no_clips: str | None = None


def clips_of(track, project, root, tempo: TempoMap, start, end):
    """A track's clips that sound in a stretch, and why its audio clips are not
    among them when their files cannot be read."""
    found, why = [], None
    for clip in track.get("clips", []):
        if not clip.get("active", True):
            continue
        at = float(Fraction(str(clip["at"])))
        a, b = tempo.seconds(at), tempo.seconds(at + float(Fraction(str(clip["length_beats"]))))
        found.append(Clip(f"tracks.{track['id']}.clips.{clip['id']}", clip["id"], a, b))
    if track.get("audio"):
        try:
            for number, r in audio_regions(track, project, root, tempo):
                path = f"tracks.{track['id']}.audio.{number}"
                found.append(Clip(path, f"audio.{number} {r.sample}", r.start, r.end, r.attack, r.release))
        except (OSError, RuntimeError) as error:
            why = f"Its audio clips are not drawn, since a file of theirs does not read: {error}"
    return [c for c in sorted(found, key=lambda c: c.start) if c.start < end and c.end > start], why


def notes_of(played, name, tempo: TempoMap, start, end):
    """What a track plays in a stretch: when, until when, and its pad or pitch."""
    found = set()
    for track, at, until, pitch, hit in played:
        a, b = tempo.seconds(at), tempo.seconds(until)
        if track != name or a >= end or b <= start:
            continue
        if pitch is None:
            pad, _, moved = hit.rpartition(" ")
            moved = float(moved)
            found.add((a, b, pad + (f" {moved:+g}" if moved else ""), 0.0))
        else:
            found.add((a, b, note_name(pitch), float(pitch)))
    return sorted(found)


# --- the sound -------------------------------------------------------------------


def excerpt(path: Path, start, end, margin):
    """A stretch of a file's frames with `margin` frames either side, silence where
    the file has none."""
    with sf.SoundFile(path) as file:
        first, last = start - margin, end + margin
        file.seek(min(max(first, 0), file.frames))
        x = file.read(max(min(last, file.frames) - max(first, 0), 0), always_2d=True, dtype="float64")
    before = max(-first, 0)
    out = np.zeros((last - first, x.shape[1]))
    out[before : before + len(x)] = x
    return out


def powers(x, margin, count, size, finer):
    """The spectrum in dB at each of COLUMNS columns over `count` frames that start
    at `margin`, through a window of `size` frames padded to `finer` times as many:
    bins by columns. Where the window is shorter than a column, the loudest of as
    many as fill it."""
    width = count / COLUMNS
    each = max(int(np.ceil(width / (size / 2))), 1)
    window = np.hanning(size + 1)[:-1]
    scale = 2 / window.sum()
    reach = np.arange(size) - size // 2
    within = (np.arange(each) + 0.5) / each
    padded = size * finer
    out = np.empty((padded // 2 + 1, COLUMNS))
    block = max((1 << 22) // (padded * each), 1)
    for c in range(0, COLUMNS, block):
        columns = np.arange(c, min(c + block, COLUMNS))
        centers = margin + np.round((columns[:, None] + within) * width).astype(int)
        frames = x[centers[..., None] + reach]  # columns, windows, frames, channels
        spectrum = np.abs(np.fft.rfft(frames * window[:, None], padded, axis=2)) * scale
        out[:, columns] = (spectrum**2).mean(axis=3).max(axis=1).T
    return 10 * np.log10(out + 1e-20)


def spectrogram(x, rate, margin, count):
    """Levels in dB, ROWS pitches from the lowest up by COLUMNS moments, with the
    edges of the rows in Hz."""
    edges = np.geomspace(LOW_HZ, min(HIGH_HZ, 0.98 * rate / 2), ROWS + 1)
    centers = np.sqrt(edges[1:] * edges[:-1])
    layers = []
    for share, shortest, longest, finer in WINDOWS:
        size = 2 * round(np.clip(count / rate / share, shortest, longest) * rate / 2)
        db = powers(x, margin, count, size, finer)
        step = rate / (size * finer)
        layer = np.empty((ROWS, COLUMNS))
        for i, (low, high, center) in enumerate(zip(edges, edges[1:], centers)):
            a, b = int(np.ceil(low / step)), int(np.ceil(high / step))
            if b > a:
                layer[i] = db[a:b].max(axis=0)
            else:
                # Rows closer than the window tells apart: between its two bins.
                at = center / step
                k = min(int(at), len(db) - 2)
                layer[i] = db[k] + (at - k) * (db[k + 1] - db[k])
        layers.append(layer)
    out = layers[0]
    for layer, (low, high) in zip(layers[1:], CROSSINGS):
        share = np.clip(np.log(centers / low) / np.log(high / low), 0, 1)[:, None]
        out = out * (1 - share) + layer * share
    return out, edges


def level(value):
    return None if value <= 1e-6 else round(float(20 * np.log10(value)), 1)


# --- the picture -----------------------------------------------------------------


def ruled(ruler, start, end):
    """The lines of a stretch as (seconds, bar, beat, label): bars, and beats
    where there are few enough, labelled no closer than their words."""
    if ruler is None:
        return []
    lines = [line for line in ruler.lines(start, end) if start - 1e-6 <= line[0] <= end + 1e-6]
    bars = sum(1 for line in lines if line[2] == 1)
    if len(lines) > 130:
        lines = [line for line in lines if line[2] == 1]
    every = max(int(np.ceil(bars / 32)), 1)
    beats_too = len(lines) <= 24
    return [
        (at, bar, beat, (f"{bar}" if (bar - 1) % every == 0 else "") if beat == 1 else f"{bar}.{beat}" if beats_too else "")
        for at, bar, beat in lines
    ]


def draw(rows, sounds, ruler, sections, start, end, output: Path, title):
    """The picture: a ruler, then for each row its clips and notes, its waveform
    and its spectrogram, all on one time axis in seconds."""
    from matplotlib.backends.backend_agg import FigureCanvasAgg
    from matplotlib.figure import Figure
    from matplotlib.patches import Polygon, Rectangle

    ink, quiet, wave, clip_color, note_color = "#222222", "#8a8a8a", "#2f6db3", "#cfe0f2", "#d9571e"
    each = min(3.1, 12.0 / len(rows))
    heights = [0.42]
    for row in rows:
        names = len({n[2] for n in row.notes})
        if row.clips or row.notes:
            heights.append(0.24 + (min(0.1 * names + 0.1, 0.6) if names else 0))
        heights += [each * 0.36, each * 0.64]
    fig = Figure(figsize=(14, sum(heights) + 0.9), layout="constrained")
    FigureCanvasAgg(fig)
    fig.get_layout_engine().set(hspace=0.01, h_pad=0.02)
    axes = list(fig.subplots(len(heights), 1, sharex=True, squeeze=False, height_ratios=heights)[:, 0])
    lines = ruled(ruler, start, end)
    span = end - start
    fig.suptitle(title, fontsize=10, color=ink)

    top = axes.pop(0)
    top.set(yticks=[], ylim=(0, 1))
    for at, _, beat, label in lines:
        if label and at < end - 0.004 * span:
            top.text(at, 0.04, f" {label}", fontsize=8, color=ink if beat == 1 else quiet, va="bottom", clip_on=True)
    for s in sections:
        a, b = max(s["start"], start), min(s["end"], end)
        if b > a:
            top.plot([a, a], [0.5, 1], color=ink, lw=1)
            top.text(a, 0.97, f" {s['id']}", fontsize=8, weight="bold", color=ink, va="top", clip_on=True)

    ceiling = max(QUIETEST_CEILING_DB, *(float(sound["db"].max()) for sound in sounds))
    mesh = None
    for row, sound in zip(rows, sounds):
        strip = axes.pop(0) if row.clips or row.notes else None
        if strip is not None:
            names = sorted({(n[3], n[2]) for n in row.notes})
            lane = {name: i for i, (_, name) in enumerate(names)}
            # Clips in the strip's top, notes under them, the lowest pitch lowest.
            floor = len(names)
            tall = max(floor * 0.45, 1.0) if floor else 1.0
            for clip in row.clips:
                a, b = clip.start, clip.end
                corners = [(a, floor), (min(a + clip.fade_in, b), floor + tall), (max(b - clip.fade_out, a), floor + tall), (b, floor)]
                strip.add_patch(Polygon(corners, closed=True, fc=clip_color, ec=wave, lw=0.7))
                shown = min(b, end) - max(a, start)
                if shown / span > 0.0062 * len(clip.label):
                    strip.text(max(a, start), floor + tall / 2, f" {clip.label}", fontsize=7, va="center", color=ink, clip_on=True)
            for a, b, name, _ in row.notes:
                strip.add_patch(Rectangle((a, lane[name] + 0.12), max(b - a, span / 600), 0.76, fc=note_color, ec="white", lw=0.3))
            if names and len(names) <= LANES:
                strip.set_yticks([i + 0.5 for i in range(floor)], [name for _, name in names], fontsize=7)
            elif names:
                strip.set_yticks([0.5, floor - 0.5], [names[0][1], names[-1][1]], fontsize=7)
            else:
                strip.set_yticks([])
            strip.set_ylim(0, floor + tall)

        ax = axes.pop(0)
        peak = max(sound["peak"], 10 ** (QUIETEST_PEAK_DB / 20))
        for low, high in sound["wave"]:
            if sound["samples"]:
                ax.plot(sound["wave_at"], high, color=wave, lw=0.8, alpha=0.8)
            else:
                ax.fill_between(sound["wave_at"], low, high, color=wave, lw=0.3, alpha=0.6)
        ax.axhline(0, color=quiet, lw=0.4)
        ax.set_ylim(-1.06 * peak, 1.06 * peak)
        ax.set_yticks([])
        said = "silent here" if sound["peak_dbfs"] is None else f"peak {sound['peak_dbfs']:g} dBFS"
        ax.set_ylabel(f"{row.title}\n{said}", fontsize=8, rotation=0, ha="right", va="center", color=ink)
        starts = sorted({n[0] for n in row.notes if start <= n[0] < end})
        if len(starts) <= NOTE_LINES:
            for at in starts:
                ax.axvline(at, color=note_color, lw=0.7, alpha=0.7)
        for clip in row.clips:
            for at in (clip.start, clip.end):
                if start < at < end:
                    ax.axvline(at, color="#1b7f3b", lw=1, ls=(0, (4, 2)))

        below = axes.pop(0)
        mesh = below.pcolormesh(
            np.linspace(start, end, COLUMNS + 1), sound["edges"], sound["db"],
            vmin=ceiling - RANGE_DB, vmax=ceiling, cmap="magma", rasterized=True,
        )
        below.set_yscale("log")
        below.set_ylim(sound["edges"][0], sound["edges"][-1])
        ticks = [50, 100, 200, 500, 1000, 2000, 5000, 10000]
        below.set_yticks(ticks, [f"{t // 1000}k" if t >= 1000 else str(t) for t in ticks], fontsize=7)
        below.minorticks_off()
        for at, _, beat, _ in lines:
            ax.axvline(at, color=ink if beat == 1 else quiet, lw=0.8 if beat == 1 else 0.4, alpha=0.6, zorder=0)
            below.axvline(at, color="white", lw=0.7 if beat == 1 else 0.4, alpha=0.5 if beat == 1 else 0.25)
        below.tick_params(axis="x", labelsize=8)
        bottom = below
    for ax in fig.axes:
        ax.set_xlim(start, end)
        if ax is not bottom:
            ax.tick_params(axis="x", length=0, labelbottom=False)
    bottom.set_xlabel("seconds", fontsize=8)
    bar = fig.colorbar(mesh, ax=fig.axes, fraction=0.012, pad=0.006, aspect=50)
    bar.set_label("dB, a full-scale sine at 0", fontsize=7)
    bar.ax.tick_params(labelsize=7)
    output.parent.mkdir(parents=True, exist_ok=True)
    fig.savefig(output, dpi=110)
    return str(output.resolve())


def heard(row: Row, rate, first, last, offset):
    """What a row's picture is drawn from: frames `first` to `last` of its file."""
    count = last - first
    margin = int(np.ceil(WINDOWS[0][2] * rate / 2)) + 2
    x = excerpt(row.audio, first, last, margin)
    db, edges = spectrogram(x, rate, margin, count)
    inside = x[margin : margin + count]
    samples = count <= 3 * COLUMNS
    if samples:
        at = (np.arange(count) + first) / rate + offset
        wave = [(c, c) for c in inside.T]
    else:
        cuts = np.linspace(0, count, COLUMNS + 1).astype(int)[:-1]
        at = (cuts + first) / rate + offset
        wave = [(np.minimum.reduceat(c, cuts), np.maximum.reduceat(c, cuts)) for c in inside.T]
    peak = float(np.abs(inside).max())
    return {
        "db": db, "edges": edges, "wave": wave, "wave_at": at, "samples": samples, "peak": peak,
        "peak_dbfs": level(peak), "rms_dbfs": level(float(np.sqrt(np.mean(inside**2)))),
    }


# --- the command -----------------------------------------------------------------


def named(text):
    return re.sub(r"[^A-Za-z0-9._]+", "-", str(text)).strip("-") or "x"


def look(source, tracks=(), bars=None, beats_=None, seconds=None, section=None, picture=None):
    """`daw look`: draws a stretch of a render or a file and says what is in it."""
    if picture is not None and Path(picture).suffix.lower() != ".png":
        raise ValueError("picture is a .png file")
    wanted = list(dict.fromkeys(t for text in tracks for t in str(text).split(",") if t))
    if len(wanted) > MAX_ROWS:
        raise ValueError(f"At most {MAX_ROWS} tracks in one picture; {len(wanted)} were named")
    audio, folder = perception.resolve(source)
    if not audio.is_file():
        raise ValueError(f"No file {audio}")
    notes = {}
    if folder is None:
        if wanted:
            raise ValueError("--track names a render's stems; this file has none")
        info = sf.info(audio)
        rate, frames, offset, project, manifest = info.samplerate, info.frames, 0.0, None, None
        report = saved_map(audio)
        ruler, sections = FileRuler(report) if report else None, []
        if report is None:
            notes["no_beat_map"] = "No bars are drawn: daw samples beats on the file finds them"
    else:
        x, rate = perception.read_audio(audio)
        project, manifest, first, found = perception.context(folder, x, rate)
        frames, offset = len(x), first / rate
        ruler = SongRuler(project)
        sections = [
            {"id": s["id"], "start": offset + s["start_frame"] / rate, "end": offset + s["end_frame"] / rate}
            for s in found
        ]
        known = [MIX, *manifest["tracks"]]
        for name in wanted:
            if name not in known:
                raise ValueError(f"No stem named {name} in this render; it has {', '.join(known)}")
    if frames == 0:
        raise ValueError(f"{audio} has no audio in it")
    start, end = stretch(ruler, sections, offset, offset + frames / rate, bars, beats_, seconds, section)
    first = min(max(round((start - offset) * rate), 0), frames - 1)
    last = min(max(round((end - offset) * rate), first + 1), frames)

    rows = []
    if folder is None:
        rows.append(Row(audio.name, "file", audio, title=audio.stem if len(audio.stem) < 18 else "file"))
    else:
        song = Path(manifest.get("project_file", ""))
        root = song.parent if song.is_file() else folder.parent.parent
        played = sounded(project)
        for name in wanted or [MIX]:
            if name == MIX:
                rows.append(Row(MIX, MIX, audio, title=MIX))
                continue
            path = folder / "stems" / f"{name}.wav"
            kept = manifest["tracks"][name].get("audio_sha256")
            if kept and digest(path) != kept:
                raise ValueError(f"Stem hash mismatch: {name}")
            row = Row(name, manifest["tracks"][name].get("kind", "track"), path, title=name)
            track = next((t for t in project["tracks"] if t["id"] == name), None)
            if track is not None:
                row.clips, row.no_clips = clips_of(track, project, root, ruler.tempo, start, end)
                row.notes = notes_of(played, name, ruler.tempo, start, end)
            rows.append(row)

    asked = next(
        (f"{flag}-{value}" for flag, value in (("bars", bars), ("beats", beats_), ("seconds", seconds), ("section", section)) if value is not None),
        "whole",
    )
    if picture is None:
        # A render keeps its pictures. A file may be in the person's library,
        # where nothing is written.
        home = folder / "analysis" / "look" if folder else Path(tempfile.gettempdir()) / "aaw-look" / f"{named(audio.stem)}-{digest(audio)[:8]}"
        picture = home / f"{named('-'.join(r.name for r in rows) if folder else audio.stem)}-{named(asked)}.png"
    sounds = [heard(row, rate, first, last, offset) for row in rows]
    where = f"{start:.3f}–{end:.3f} s"
    title = f"{' + '.join(r.name for r in rows)}, {asked.replace('-', ' ', 1)}, {where}"
    path = draw(rows, sounds, ruler, sections, start, end, Path(picture), title)

    def placed(at):
        return {"seconds": round(at, 4), **(ruler.place(at) if ruler else {})}

    return {
        "schema_version": 1,
        "kind": "look",
        "picture": path,
        "source": {"audio_path": str(audio), "render_id": manifest.get("render_id") if manifest else None},
        "from": placed(start),
        "to": placed(end),
        **notes,
        "sections": [s["id"] for s in sections if s["start"] < end - 1e-6 and s["end"] > start + 1e-6],
        "rows": [
            {
                "name": row.name,
                "kind": row.kind,
                "peak_dbfs": sound["peak_dbfs"],
                "rms_dbfs": sound["rms_dbfs"],
                **(
                    {
                        "clips": [{"path": c.path, "from": placed(c.start), "to": placed(c.end)} for c in row.clips],
                        "notes": len(row.notes),
                    }
                    if row.kind == "track"
                    else {}
                ),
                **({"no_clips": row.no_clips} if row.no_clips else {}),
            }
            for row, sound in zip(rows, sounds)
        ],
        "methods": METHOD,
    }
