# Rotating Quicksave

**F6 quicksave and optional timed autosave for VODKA and LarpCity, with a rotating save history.**
Windows x64 · build 1.0.2.1.

[Download](https://github.com/JiggsNephron/rotating-quicksave/releases/latest)
· [Settings](CONFIGURATION.md)
· [Report a problem](https://github.com/JiggsNephron/rotating-quicksave/issues)

## Features

- **F6 quicksave** plus optional autosave every five minutes of active gameplay.
- **Five rotating slots by default**, with a configurable count from 1 to 15.
- Automatically chooses unused slots and remembers the pool between sessions.
- Fills the highest empty slot first, then replaces the oldest save in the pool.
- Numbered menu labels and optional custom names.
- Manual saves over an existing rotating save stay in the history.
- Existing manual saves protected by default. Optional takeover can use the
  oldest existing saves when there are not enough unused slots.
- Pauses the autosave countdown during missions, pause menus and loading.
- Custom save-confirmation sound and diagnostic log.

The game's normal autosave remains controlled by its own setting.
Uses the normal story-save system.

## Install — VODKA and LarpCity

1. Close the game and back up your active `data/7952987A` folder, including both
   `saves` and `storage`.
2. Download and extract the **win64 ZIP** from [Releases](https://github.com/JiggsNephron/rotating-quicksave/releases/latest).
3. Copy `quicksave_ring.dll`, `quicksave_ring.ini` and `quicksave_ring.wav` into
   the `mods` folder beside your runtime: `vodka.exe` for **VODKA**, or
   `larp.exe` for **LarpCity** (`Larp\mods`).
4. Load your story and press **F6** in free roam. Autosave is off until enabled
   in the INI. Create a normal story save first if this is a new playthrough.

The confirmation chime follows a completed save write. Details are recorded in
`mods/quicksave_ring.log`. Experimental mod for build **1.0.2.1** only.

**Updating:** close the game and replace only the DLL. Keep your INI, WAV,
`.state` and `.pool` files to preserve settings and history.

<a id="larpcity"></a>

## VODKA and LarpCity save folders

From **v0.1.9**, `save_directory = auto` selects the active runtime's save folder:

- **VODKA:** `%APPDATA%\app.skuza.vodka\data\7952987A\saves`.
- **LarpCity:** `%LARP_DATA_DIR%\7952987A\saves` when set; otherwise
  `%LOCALAPPDATA%\larp\data\7952987A\saves`.

Keep `save_directory = auto` and start either runtime through your usual launcher.

The log records the selected directory and provider. An explicit `save_directory`
still overrides automatic detection. Renamed runtime executables require an
explicit path. Existing pools and labels are retained for the same save provider.

Starting with **v0.1.10**, the mod waits up to 60 seconds for saves to appear
on startup. When moving to another launcher, copy your saves and keep the
matching `.state` and `.pool` files in `mods`. If all recorded saves match
one history, the mod restores the automatic rotation on first launch.
See [moving saves](CONFIGURATION.md#moving-saves) for the checks and limits.

LarpCity compatibility remains experimental and has **not yet been tested in a
live session**. Build **1.0.2.1** is required.

## Main settings

Edit `quicksave_ring.ini`, then restart the game:

```ini
[quicksave]
key = F6
slot_count = 5
protect_existing_saves = on
autosave = off
interval_seconds = 300
beep_on_success = on
name_saves = on
save_names =
```

`on` and `off` are case-insensitive. See [all settings](CONFIGURATION.md) for
save paths, custom labels and manual-overwrite behavior.

With a fresh five-slot pool, the highest physical slot is labelled **1**, then
**2**, through **5**. The menu may sort those saves by date. Numbers identify
slots, not how recent a save is.

## Build

Requires Rust stable, MSVC Build Tools and the Windows SDK. No external Cargo dependencies.

```powershell
cargo build --release --locked --offline
```

`scripts/build-release.ps1` builds the downloadable packages from a clean Git checkout.

## Credits and license

Uses low-level components from **unb1nd-fixes**, by **unb1nd**.
Distributed under **GPL-3.0-or-later**; source and notices accompany the download.
See [NOTICE.md](NOTICE.md), [LICENSE](LICENSE) and [third-party notices](THIRD_PARTY_NOTICES.md).
