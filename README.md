# Rotating Quicksave

**F6 quicksave and optional timed autosave, with a rotating save history, for
GTA VI build 1.0.2.1 on VODKA.** Windows x64. No ScriptHook VI dependency.

[Download v0.1.7](https://github.com/JiggsNephron/rotating-quicksave/releases/tag/v0.1.7)
· [All releases](https://github.com/JiggsNephron/rotating-quicksave/releases)
· [Report a problem](https://github.com/JiggsNephron/rotating-quicksave/issues)

This is an experimental, unofficial derivative of **unb1nd-fixes**, by **unb1nd**,
under GPL-3.0-or-later. See [NOTICE.md](NOTICE.md) and [LICENSE](LICENSE).
It is not affiliated with Rockstar Games, VODKA, or the upstream mod's author.
No game files or saves are included.

## What it does

- **F6** requests a save using the game's own story-save routine.
- **Optional autosave** counts eligible active gameplay; default off, five-minute interval.
- **Five slots by default.** It reuses its existing pool, then prefers the highest
  unused manual slots. A fresh five-slot pool uses physical slots 11–15.
- **Highest empty slot first:** 15, 14, 13, 12, 11 for that fresh pool.
  Once full, the oldest owned save is replaced.
- **Numbered menu labels:** physical slot 15 is `1 - ...`, 14 is `2 - ...`, and so on.
  The original title remains after the prefix. Menu sorting still follows the game.
- **Manual exit saves stay in the rotation** when you overwrite a mod-owned save.
  Pre-existing manual saves stay protected unless you explicitly permit takeover.
- A short custom chime and `SUCCESS` log line follow a verified disk commit.
  The game's normal autosave remains controlled by its own setting.

The mod provides normal story-save contents, not exact-position snapshots or a
quickload key. Mission, pause, cutscene, death and loading checks gate requests.
The long filename/stack issue in the private 0.1.0 test build is fixed; this is
the first public release.

## Install

1. Exit the game. **Back up the active `data/7952987A` directory**, including both
   `saves` and `storage`.
2. Extract the release ZIP. Copy **`quicksave_ring.dll`**, **`quicksave_ring.ini`**
   and **`quicksave_ring.wav`** into `mods` next to your `vodka.exe`.
3. Keep unb1nd-fixes disabled: both use the same script-thread bridge hook.
   Other mods patching the same functions can also conflict.
4. Launch and reach ordinary free roam. Press F6 and check `quicksave_ring.log`.
   Confirm that the new save loads correctly before relying on the history.

Create a normal story save before first use: the save provider must already exist.
Automatic discovery checks `%APPDATA%/app.skuza.vodka/data/7952987A/saves`.
For a different active location, set `save_directory` explicitly.

**Updating:** replace only the DLL with the game closed. Keep your INI, WAV,
`.state` and `.pool` files. The DLL/INI filenames retain the original working name
for compatibility. Do not copy the default INI over settings you want to keep.

## Configuration

Edit `quicksave_ring.ini`, then restart the game. `on`/`off`, `true`/`false` and
`1`/`0` are accepted without case sensitivity.

```ini
[quicksave]
key = F6
slot_count = 5
protect_existing_saves = on
autosave = off
interval_seconds = 300
beep_on_success = on
save_directory = auto
recycle_manual_overwrites = on
name_saves = on
save_names =
```

| Setting | Meaning |
| --- | --- |
| `key` | F1–F24. Choose a key other mods do not use; the key is not swallowed. |
| `slot_count` | 1–15 manual slots. Five by default; ten gives a longer history. |
| `protect_existing_saves` | On by default. Off allows old saves to join the selected pool and be overwritten. |
| `autosave` | Enables timed saves. F6 works independently. |
| `interval_seconds` | 60–86400 seconds of eligible active gameplay. Missions, pauses and loading do not count. |
| `beep_on_success` | Plays the bundled WAV after a confirmed write. Replace the WAV with your own PCM WAV to change it. |
| `save_directory` | `auto`, your active `saves` folder, or the provider directly containing `SARC...` containers. Environment variables expand. |
| `recycle_manual_overwrites` | On retains owned slots after later writes. Off enables the older strict protection policy. |
| `name_saves` | Adds menu prefixes to owned saves. No save folders are renamed. |
| `save_names` | Blank gives automatic highest-slot-first numbers. Custom comma-separated labels use remembered pool order, one per slot, up to 48 UTF-8 bytes each. |

Unknown/invalid settings disable the mod with an explanation in the log.
For advanced fixed selection, omit `slot_count` and use `slots = 11-15` or
`slots = 6,8,11-15`. If both are present, `slot_count` takes precedence.

### Pool selection and existing saves

The pool is remembered across restarts. It is not reselected by age each launch.
Increasing the count adds slots; reducing it releases trailing pool slots without
deleting their saves. Automatic numbers rank the selected physical slots highest
to lowest. Changing membership can therefore change displayed numbers.

If there are not enough unused/already-owned slots, protection on refuses setup.
After backing up, `protect_existing_saves = off` allows the remaining places to
come from the oldest valid existing saves by disk commit time. A fully occupied
game whose five oldest saves are 5, 8, 9, 10 and 11 will select those five.
Slots outside the chosen pool and the game's own autosave slot are not targeted.
Corrupt, unreadable and half-written saves are not force-adopted.

Turning protection back on prevents new takeovers; already-adopted slots remain
recyclable. With protection off the whole chosen pool is reserved, including
manual writes, regardless of `recycle_manual_overwrites`.

Once owned, a slot is a rotating-history reservation. Later writes there,
including manual saves or externally replaced saves, can be replaced by rotation.
Use a slot outside the pool for a permanent manual save. Detected manual updates
become newest and restart the timed-save countdown.

Keep the `.state` and `.pool` files. They bind ownership and pool identity to
your save provider. Losing ownership metadata makes existing saves protected
unless takeover is explicitly enabled.

## Diagnostics and limitations

Read `mods/quicksave_ring.log`. It reports the selected pool, availability,
blocking reasons for pending requests, committed saves and one-minute heartbeats.
An unchanged active-play counter with advancing script ticks means the timer
is paused by an eligibility check, not necessarily that the worker is stuck.

Requests wait up to 15 seconds for eligibility. A declined queued request,
overlapping manual save or missing disk commit after 45 seconds disables saving
for that session; inspect the log and restart. A queued game operation may still
finish after a timeout. `SUCCESS` confirms a stable changed disk container, not
that every detail will restore as expected on load.

Only the exact supported game image and verified function bytes are patched.
The title's serialized save queue is used. Hooks are pinned for process lifetime:
close the game before replacing/removing the DLL. The mod never directly writes,
moves or deletes game containers; the game writes the selected save. It writes
its own log and metadata beside the DLL. It makes no network requests.

Local checks passed **24 tests**, including three optional read-only checks using
a supplied game image/provider. The portable suite runs 21 tests with those three
ignored. Native title-trampoline tests and both small-stack Windows loader tests
passed. Live logs confirmed F6/timed commits and resumption after a long story
section. Broader compatibility and save/load scenarios still need testing.

When reporting a problem, include mod/runtime versions and relevant log lines.
Remove private paths. Do not upload game files, keys, saves or crash dumps publicly.

## Build from source

Windows x64, Rust stable with edition 2024 support, Git, MSVC Build Tools and the
Windows SDK. There are **no external Cargo dependencies** and no game assets are
needed for the portable tests.

```powershell
cargo test --locked --offline
cargo build --release --locked --offline
```

To test, build and package a complete release from a clean Git checkout:

```powershell
.\scripts\build-release.ps1
```

This uses static CRT, runs portable tests, exercises the DLL in an isolated loader
host with 64 KiB stacks, and puts the runtime ZIP, source ZIP and SHA-256 checksums
in `dist`. The runtime ZIP also contains corresponding source. GitHub Actions
runs the same script on Windows.

Optional checks map the supplied PE as a resource without executing the game and
read an existing save provider:

```powershell
$env:UNB1ND_TEST_IMAGE = 'C:\Games\Game\game_scarlett_master.exe'
$env:QUICKSAVE_TEST_SAVE_ROOT = "$env:APPDATA\app.skuza.vodka\data\7952987A\saves"
.\scripts\build-release.ps1 -IncludeOptionalTests
```

The loader host source is `tools/loader_smoke.rs`. It uses a separate DLL copy
beside an intentionally invalid INI so no game hooks or save IO run. The original
synthesized chime can be rebuilt with `tools/make_chime.ps1`.

## Credits and license

Original **unb1nd-fixes** by **unb1nd**: script bridge, native scanner, build
identification, Win32/trampoline helpers and save-format research. Upstream:
[source at d42e391](https://git.gtahub.st/unb1nd/unb1nd-fixes/src/commit/d42e391).
This project adds standalone quicksave, pool management, optional timed saves,
ownership tracking, numbered labels and notification audio. See [NOTICE.md](NOTICE.md).

Source is **GPL-3.0-or-later**. Distribute the source and notices with derivatives.
Rust runtime notices are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
