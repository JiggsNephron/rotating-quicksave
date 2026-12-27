# Settings

Edit `quicksave_ring.ini` with the game closed, then restart.
Boolean values accept `on`/`off`, `true`/`false` and `1`/`0`, without case sensitivity.

| Setting | Default | Description |
| --- | --- | --- |
| `key` | `F6` | Quicksave key, F1–F24. Choose a key other mods do not use. |
| `slot_count` | `5` | Number of rotating manual slots, 1–15. |
| `protect_existing_saves` | `on` | Off permits taking over existing saves inside the chosen pool. |
| `autosave` | `off` | Enables timed saves. F6 works independently. |
| `interval_seconds` | `300` | 60–86400 seconds of eligible active gameplay. Missions, pauses and loading do not count. |
| `beep_on_success` | `on` | Plays `quicksave_ring.wav` after a confirmed write. Replace it with your own PCM WAV to change the sound. |
| `save_directory` | `auto` | Active saves folder, or the provider directly containing `SARC...` containers. Environment variables expand. |
| `recycle_manual_overwrites` | `on` | Retains mod-owned slots after manual overwrites. Off uses stricter protection. |
| `name_saves` | `on` | Adds menu prefixes to owned saves. Save folders are not renamed. |
| `save_names` | blank | Automatic numbering, highest physical slot first. Custom comma-separated names use remembered pool order, one per slot, up to 48 UTF-8 bytes each. |

## Save pool

The mod first reuses its remembered pool or previously owned slots, then prefers
the highest unused slots. A fresh five-slot pool uses 11–15 and fills
15 → 14 → 13 → 12 → 11. Once full, it replaces the oldest owned save.
Physical slot 15 has automatic label 1, 14 has label 2, and so on for that pool.

The `.pool` file remembers the selected IDs and order. The `.state` file tracks
ownership and recency. Keep both when updating. Increasing the count adds slots;
reducing it releases trailing pool slots without deleting their saves. Changing
pool membership can change automatic label numbers.

### Existing saves

Protection defaults on. If not enough unused/already-owned slots are available,
reduce the count or explicitly allow takeover after backing up:

```ini
slot_count = 5
protect_existing_saves = off
```

This can permanently overwrite existing manual saves in the chosen pool. It fills
remaining pool places from the oldest valid existing saves by disk commit time.
Slots outside the pool and the game's own autosave slot are not targeted.
Corrupt, unreadable and half-written saves are not force-adopted.

Turning protection back on prevents new takeovers; already-adopted slots remain
recyclable. With protection off the whole chosen pool is reserved, including
manual writes, regardless of `recycle_manual_overwrites`.

### Manual exit saves

With recycling on, manually overwriting one of the mod's saves keeps it in the
history and makes it newest when the write is detected. This also survives saving
and immediately exiting. Later writes to an owned slot, including externally
replaced saves, remain recyclable. Use a slot outside the pool for a permanent
manual save.

### Custom names

Leave `save_names` blank for automatic numbers. To use custom labels:

```ini
save_names = One,Two,Three,Four,Five
```

Provide one name per configured slot. Custom names use the remembered pool order;
automatic numbers rank physical slots highest to lowest. Normal menu sorting still
applies, so label 3 can appear above label 1 when it is newer.

## Save location

`save_directory = auto` selects the running executable's save location:

- `vodka.exe`: `%APPDATA%\app.skuza.vodka\data\7952987A\saves`.
- `tequila.exe` uses `%LARP_DATA_DIR%\7952987A\saves`. Classic also supports
  an existing `data` folder next to the executable, then the LarpCity default.
  If the executable is in `native` and no data directory is supplied, set
  `save_directory` explicitly.
- `larp.exe`: `%LARP_DATA_DIR%\7952987A\saves`, or
  `%LOCALAPPDATA%\larp\data\7952987A\saves` if `LARP_DATA_DIR` is unset or empty.

LarpMoreBetter Native uses the `larp.exe` rule. On LMB Native 0.9.1 the
launcher selected `data\7952987A\saves` under the installation folder.

The runtime's folder is selected even if multiple runtimes are installed. A missing
or ambiguous provider disables the mod rather than searching another runtime's
saves. The provider must already contain a normal story save.

Set `save_directory` explicitly to override discovery, including for a renamed
runtime executable. Environment variables such as `%LARP_DATA_DIR%` are supported.
See the [LarpCity setup instructions](README.md#larpcity).

For advanced fixed selection, omit `slot_count` and use `slots = 11-15` or
`slots = 6,8,11-15`. If both are present, `slot_count` takes precedence.

## Moving saves

Close the game and back up your saves. Copy the saves with their timestamps
intact. Bring the matching `.pool` and `.state` files into the new `mods`
folder alongside your INI. Keep their original names. Leave `protect_existing_saves`
on. The mod never copies the game saves itself.

In automatic slot mode, the mod waits up to 60 seconds for the save folder
and copied history. Migration runs only when the destination has neither
a pool nor an ownership file. Every recorded slot must match its saved
fingerprint (committed version, manifest, file names, sizes and modification
times). If an importer changed timestamps, v0.1.12 can also verify a copy
from the standard VODKA folder. The original saves must still match the
recorded fingerprints and all files in each recorded slot must match the
destination byte for byte. Existing destination rotations are left alone.
Two matching histories stop startup. An incomplete match grants no ownership.
Normal slot selection and your existing protection settings still apply.

The mod writes a new pair of files for the destination and leaves the old
pair untouched. Keep the same slot count and naming settings to retain your
labels. Check the log for `Migrated` and the selected slots before saving.

## Troubleshooting

Check `mods/quicksave_ring.log` for selected slots, protection reasons and
`SUCCESS` entries. Heartbeats show active gameplay time; a stationary timer with
advancing script ticks means eligibility is paused.

Pending requests wait up to 15 seconds. A declined queued request, overlapping
manual save, or missing disk commit after 45 seconds disables saving for that
session; inspect the log and restart. A queued game operation may still finish
after a timeout. Confirmation means a changed disk container was observed; normal
game save/load behavior applies.

Other mods patching the same game functions can conflict. Hook mismatches are
logged and refused. Always close the game before replacing or removing the DLL.
