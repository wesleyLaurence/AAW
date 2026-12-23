# Returns in groups (implemented 2026-12-22)

Status: built in the pull request that closed the backlog's "Returns inside
groups, or sends that follow a group's fader", a Tier 1 item of the person's
mix skill, after the de-esser. Before it a return always went to the master:
turning the vocals group down left their reverb where it was, and an `all`
group could not carry the reverbs and delays, so it was not the one thing
feeding the master that *Zen & the Art of Mixing* builds every mix around.

## What

A return can go into a group instead of the master, as a track and a group
can. The vocal reverb is then part of the vocals: the group's chain, fader,
pan and mute take it with the voices.

```yaml
tracks:
- id: lead
  group: vocals
  sends: [{to: vox-verb, gain_db: -12}]
groups:
- id: vocals
  gain_db: -2
returns:
- id: vox-verb
  group: vocals
  effects: [{type: reverb, decay_seconds: 1.8}]
```

| Field | What it is |
|---|---|
| `returns[].group` | The group the return's output goes into, after its own effects, gain and pan; left out for the master |

| Command | What it does |
|---|---|
| `daw set SONG returns.R.group G`, `daw remove SONG returns.R.group` | Puts a return's output into G; sends it to the master again |
| `daw return add SONG R --group G` | A new return already in G |
| `daw group rename SONG G NEW`, `daw group remove SONG G` | The returns in G follow, as its tracks and groups do: renamed with it, or left on G's own group or the master |
| `daw inspect SONG` | Each group's `returns` beside its `tracks` and `groups`, and each return's `group` |

In the app a return's header menu has Output ▸: Master, then the song's groups
set in as they are in the arrangement, the one it goes into checked. A group
that sends to the return, or is in one that does, is greyed out. The return's
row stays with the returns at the foot of the arrangement, as Ableton keeps a
return track whose output is a group.

## Why

The book routes every track through its family's bus and every bus into one
ALL bus, the only thing feeding the 2-bus. Trimming ALL VOX moves the vocals
with their reverbs and delays, and the ALL bus's glue compressor hears the
effects with the dry tracks. Sends that followed a group's fader, the other
way the backlog named, would have turned the reverb down with the group, but
the reverb would still have skipped the group's chain and the ALL bus. A
return in a group does both, and is what Ableton does when a return track's
output is set to a group.

## Design

- **A field, not a new kind.** `returns[].group` names a group as
  `tracks[].group` and `groups[].group` do. The return keeps its sends, its
  chain, its fader and its place in `returns[]`.
- **No loops.** A return cannot be in a group that sends to it, nor under one
  that does, directly or through other returns and groups: its sound would
  come back to it. The model refuses it with each step: "verb: its sound would
  come back to it: verb is in all, all sends to verb". Adding the send that
  would close a loop is refused the same way.
- **Order.** The engine runs the tracks, then the groups and the returns in
  groups in one order: each return after the groups that send to it, each
  group after the groups and returns in it (`Program.stages`). The returns to
  the master come last, as before. A song with no return in a group runs in
  the order it did.
- **Latency.** A group's input runs ahead of the timeline by its lead, so
  that what its chain delays lands on time. A return in a group runs ahead by
  its own chain's latency over the group's lead, so that its output lands at
  the group's input. Each channel's fader now runs ahead by its *reach*: its
  group's lead, or a grouped return's it sends to if that is later. Its output
  is delayed back to its group's input, and each send to the return's input,
  by a delay line of its own. Leads settle in as many rounds as there are
  groups and returns, since a loop is refused. With no latency anywhere, or
  no return in a group, every delay is zero and the mix is the same samples
  as before.
- **Mute and solo.** A muted group silences the returns in it, their stems
  too. Returns are never solo-muted, and a group with a return under it is not
  either: solo a track outside the vocals and the vocals' reverb still sounds
  through the group, the vocals' own tracks silent.
- **Stems.** A return in a group has its stem before the group, as a grouped
  track's is, and the group's stem holds it. So the stems of the ungrouped
  tracks, the outermost groups and the returns to the master sum to the mix,
  and `stems_sum_to_mix` is false. In the report a group lists its `returns`
  and a grouped return its `group`. `render --track G` renders the group with
  the returns in it and what sends to them, heard as the group.

## What it does not do

- A return does not send to a return.
- The return's row is not drawn under its group in the arrangement, and is
  not dragged into one: Output ▸ and `daw set` place it.

## Done when

- A return in a group at rest is the same mix as on the master, to rounding,
  and the group's stem holds it; the group's fader turns it down.
- Latency in the group, and a send from a group outside it, leave the mix
  and every stem as at rest, to 1e-9, and blocks of any size give the same
  samples.
- A muted group silences its returns; a soloed track outside keeps them.
- A loop is refused with its steps, from the model, a send and the app.
- Group rename and remove carry the returns; the report, `inspect` and the
  app's Output ▸ show where each goes.

## Open questions

- Whether a return's row should sit under its group in the arrangement.
- Whether a return should send to another return.
