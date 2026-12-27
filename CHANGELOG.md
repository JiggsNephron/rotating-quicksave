# Changelog

## v0.1.12

- Added support for Tequila Native 0.7.2.

## v0.1.11

- Added compatibility for LarpMoreBetter (LMB) Native, targeting 0.9.0 and later.
  Numbered labels and F6 rotation were tested in-game on 0.9.1. Other versions
  require a matching native executable layout.
- The log now shows when Quicksave is waiting for a supported game image.

## v0.1.10

- Wait up to 60 seconds for the launcher to create the save folder and load story saves.
- Carry an automatic rotation across save folders when exactly one copied history matches all its recorded slots. Preserve slot order, labels and save ages.

## v0.1.9

- Automatic save-directory selection for VODKA and LarpCity.
- LarpCity follows LARP_DATA_DIR, with its normal local data directory as the default.
- Explicit save paths remain supported; existing slot pools and labels are retained.

## v0.1.8

- Removed unused metadata, Windows bindings and script-bridge helpers.
- Save rotation, labels and configuration behave as before.

## v0.1.7 — first public release

- F6 quicksave and optional timed autosave using the game's own story-save routine.
- Count-based persistent pool; fresh five-slot pools prefer physical slots 11–15.
- Highest empty slot first, then oldest owned save.
- Automatic labels descend by physical slot: 15 is 1, 14 is 2, and so on.
- Manual overwrites of owned slots remain recyclable across restart.
- Pre-existing saves are protected by default; explicit takeover selects oldest valid saves.
- Configurable key, interval, pool size, custom labels and notification WAV.
- Missions/pause/loading checks and verified disk commits with diagnostic logging.
