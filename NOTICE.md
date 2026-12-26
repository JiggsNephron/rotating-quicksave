# Quicksave Ring 0.1.10

Experimental standalone derivative of **unb1nd-fixes**, by **unb1nd**,
under GNU GPL version 3 or later. This derivative is not an upstream release
and has not been endorsed by its original author. See LICENSE.

Upstream source: https://git.gtahub.st/unb1nd/unb1nd-fixes/src/commit/d42e391
Original author: https://github.com/unb1nd

The upstream script-thread bridge, native scanner, memory/build identification,
trampoline helpers, Win32 declarations, build generator and public build constants
are retained in src/scriptthread.rs, mem.rs, hook.rs, win32.rs, gd.rs, build.rs,
and data/1.0.2.1/public.tsv. The XGameSave inspection and engine save entry points
are based on upstream src/patches/autosave_rot.rs.

Changes in this derivative, 2026-12-15: standalone quicksave hotkey; configurable
manual slot pool; opt-in timed saves; ring replacement instead of container
shifting; root-bound ownership metadata; disk commit verification; foreground
input checks; detailed save refusal logs; no bundled gameplay fixes, overlays,
save-load restoration or vanilla autosave suppression. Starting with 0.1.4,
optional display-title prefixes identify owned slots.

Complete corresponding source and build instructions accompany the binary.
No original game executables, assets or saves are included.

0.1.1 startup correction: removed filename lookup and Rust thread creation from
DllMain, heap-allocated the filename buffer, started a dedicated 4 MiB Win32
worker, retained CRT thread notifications, and added a real loader regression host.

0.1.2 slot correction: replaced the incorrect inherited empty-byte check with
whole-record zero detection, retained independent filesystem/manual-write checks,
added precise protection reasons and empty/owned/manual slot regression tests.

0.1.3 sound change: replaced MessageBeep with asynchronous custom WAV playback,
with no fallback alert. The original synthesized chime and its generator are
included under the same GPL-3.0-or-later license. No third-party audio assets.

0.1.4 ownership/naming: already-owned slots remain reserved across manual writes
and restarts; changed commits update recency and fingerprints. Unknown slots
are not adopted. Added optional numbered/custom prefixes to the title formatter,
based on upstream's formatter entry point and expected output buffer. The new
trampoline copies only the first five complete push instructions and preserves
the following instructions in place. Added native trampoline and persistence tests.

0.1.5 pool management: count-based automatic selection prefers high unused slots,
then oldest valid existing saves only with explicit takeover enabled. A separate
root-bound pool file preserves IDs/order across restart and count changes. Legacy
fixed ranges remain supported. Existing-save protection defaults on. Explicit
takeover only adopts selected slots; adopted saves are ranked by commit time.

0.1.6 selection change: highest-numbered empty physical slot is used first,
without reordering the pool or labels. Oldest-owned replacement is unchanged.

0.1.7 labels: automatic numbers use descending physical slot order, so the
highest selected slot is label 1. Only a temporary copy is sorted; the pool,
save data and rotation order are unchanged. Custom labels keep old assignments.
