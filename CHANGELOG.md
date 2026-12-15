# Changelog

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
